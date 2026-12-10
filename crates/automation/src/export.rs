//! `export`：把文件裡的實體輸出成 STEP、STL，或把目前視角投影成 2D 的 SVG、DXF。

use crate::args::ExportArgs;
use crate::views::{view, VIEW_NAMES};
use crate::{project, Api, ApiError, ApiResult, Code};
use geom::sketch::sample_entity;
use geom::view2d::{format_view_dxf, format_view_svg, project_view_2d, ProjectOpts, ViewSketch, ViewSolid};
use geom::{DisplayMesh, Geom};
use kernel_api::GeometryKernel;
use serde_json::{json, Map};

const EXTS: &[&str] = &["step", "stp", "stl", "svg", "dxf"];
/// 平行投影下相機距離不影響結果，取大一點避免近裁切。
const CAMERA_DISTANCE: f64 = 10_000.0;
/// 與 engine 的 `export_view_2d` 相同的 SVG 邊界（mm）。
const SVG_MARGIN_MM: f64 = 2.0;

impl Api {
    pub fn export(&mut self, a: &ExportArgs) -> ApiResult {
        let path = self.paths.output(&a.out, EXTS, a.force)?;
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let loaded = project::load(&self.paths, &a.file)?;
        let session = &loaded.session;

        let flat = session.doc.flatten(false);
        for id in &a.ids {
            if !flat.iter().any(|f| f.top_id == id.as_str() || f.node.id.as_str() == id.as_str()) {
                return Err(ApiError::new(Code::NotFound, format!("找不到物件：{id}")));
            }
        }
        let picked = |top: &str, id: &str| a.ids.is_empty() || a.ids.iter().any(|s| s.as_str() == top || s.as_str() == id);
        let items: Vec<([f64; 16], Geom)> = flat
            .iter()
            .filter(|f| picked(f.top_id, f.node.id.as_str()))
            .map(|f| (f.world.to_cols_array(), f.node.geom.clone()))
            .collect();

        let mut extra = Map::new();
        let bytes: Vec<u8> = match ext.as_str() {
            "step" | "stp" => {
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                self.kernel.export_step(&items).map_err(|e| ApiError::new(Code::Kernel, e))?
            }
            "stl" => {
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                let linear = a.linear.unwrap_or(0.1);
                if !(linear > 0.0) {
                    return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
                }
                let tris = self.kernel.export_stl(&items, linear).map_err(|e| ApiError::new(Code::Kernel, e))?;
                geom::stl::write_binary_stl(&tris)
            }
            "svg" | "dxf" => {
                let name = a.view.as_deref().unwrap_or("front");
                let (dir, up) = view(name).ok_or_else(|| {
                    ApiError::new(Code::Usage, format!("不認得的視圖「{name}」，可用：{}", VIEW_NAMES.join("、")))
                })?;
                let mut meshes: Vec<(DisplayMesh, [f64; 16])> = Vec::with_capacity(items.len());
                for (world, geom) in &items {
                    let out = self.kernel.mesh(geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
                    meshes.push((out.mesh, *world));
                }
                let solids: Vec<ViewSolid> = meshes.iter().map(|(mesh, world)| ViewSolid { mesh, world: *world }).collect();
                let sketches: Vec<ViewSketch> = session
                    .doc
                    .sketches(false)
                    .into_iter()
                    .filter(|s| picked(s.top_id, s.node.id.as_str()))
                    .filter_map(|s| {
                        // 2D 面用輪廓並把第一點接回結尾；一般草圖取樣每個實體
                        let polylines: Vec<Vec<geom::Vec2>> = match &s.node.face_contours {
                            Some(cs) => cs
                                .iter()
                                .filter(|c| c.len() >= 2)
                                .map(|c| c.iter().copied().chain(std::iter::once(c[0])).collect())
                                .collect(),
                            None => s.node.entities.iter().map(|e| sample_entity(e, 64)).filter(|p| p.len() >= 2).collect(),
                        };
                        (!polylines.is_empty()).then(|| ViewSketch { polylines, world: s.world.to_cols_array() })
                    })
                    .collect();
                if solids.is_empty() && sketches.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體或草圖"));
                }
                let cam_pos = [dir[0] * CAMERA_DISTANCE, dir[1] * CAMERA_DISTANCE, dir[2] * CAMERA_DISTANCE];
                let p = project_view_2d(
                    &solids,
                    &sketches,
                    cam_pos,
                    [0.0, 0.0, 0.0],
                    up,
                    ProjectOpts { perspective: Some(false), ..Default::default() },
                );
                if p.is_empty() {
                    return Err(ApiError::new(Code::Op, "目前視角沒有可投影的線段"));
                }
                extra.insert("size_mm".into(), json!(p.size));
                let text = if ext == "svg" { format_view_svg(&p, SVG_MARGIN_MM) } else { format_view_dxf(&p) };
                text.into_bytes()
            }
            _ => return Err(ApiError::new(Code::Usage, "不支援的匯出格式")),
        };

        project::write_atomic(&path, &bytes)?;
        let mut out = json!({
            "out": path.display().to_string(),
            "format": ext,
            "bytes": bytes.len(),
            "objects": items.len(),
        });
        if let Some(obj) = out.as_object_mut() {
            obj.extend(extra);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::args::{ExportArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::json;
    use std::path::Path;

    /// 10 × 20 × 30 的方塊專案（X、Y、Z 方向的寬、深、高）。
    fn box_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let ops = vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 20, "h": 30}})];
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("box.d123".into()), ..Default::default() }).unwrap();
    }

    fn export(dir: &Path, out: &str, view: Option<&str>) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.export(&ExportArgs { file: "box.d123".into(), out: out.into(), view: view.map(str::to_owned), ..Default::default() })
    }

    #[test]
    fn 匯出_step_開頭是_iso_標頭() {
        let dir = test_dir("export-step");
        box_project(&dir);
        export(&dir, "a.step", None).unwrap();
        let text = std::fs::read_to_string(dir.join("a.step")).unwrap();
        assert!(text.starts_with("ISO-10303-21"), "開頭：{}", &text[..text.len().min(20)]);
    }

    #[test]
    fn 匯出_stl_讀回_12_個三角形() {
        let dir = test_dir("export-stl");
        box_project(&dir);
        export(&dir, "a.stl", None).unwrap();
        let bytes = std::fs::read(dir.join("a.stl")).unwrap();
        let tris = geom::stl::parse_stl_any(&bytes).unwrap();
        assert_eq!(tris.len(), 12 * 9);
    }

    #[test]
    fn svg_三個視圖的尺寸正確() {
        let dir = test_dir("export-svg-views");
        box_project(&dir);
        for (view, expect) in [("front", [10.0, 30.0]), ("top", [10.0, 20.0]), ("right", [20.0, 30.0])] {
            let v = export(&dir, &format!("{view}.svg"), Some(view)).unwrap();
            let size = v["size_mm"].as_array().unwrap();
            for i in 0..2 {
                let got = size[i].as_f64().unwrap();
                assert!((got - expect[i]).abs() < 0.5, "{view} 第 {i} 軸應約 {}，實際 {got}", expect[i]);
            }
        }
    }

    #[test]
    fn dxf_含有線段實體() {
        let dir = test_dir("export-dxf");
        box_project(&dir);
        export(&dir, "a.dxf", None).unwrap();
        let text = std::fs::read_to_string(dir.join("a.dxf")).unwrap();
        assert!(text.contains("LINE") || text.contains("POLYLINE"));
    }

    #[test]
    fn 已存在的檔案不加_force_回傳_exists() {
        let dir = test_dir("export-exists");
        box_project(&dir);
        export(&dir, "a.step", None).unwrap();
        let err = export(&dir, "a.step", None).unwrap_err();
        assert_eq!(err.code, Code::Exists);
    }

    #[test]
    fn 空專案匯出_step_回傳_op() {
        let dir = test_dir("export-empty");
        project::save(&session::Session::default(), &dir.join("box.d123")).unwrap();
        let err = export(&dir, "a.step", None).unwrap_err();
        assert_eq!(err.code, Code::Op);
    }
}
