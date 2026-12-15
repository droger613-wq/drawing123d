//! `export`：把文件裡的實體輸出成 STEP、STL、3MF、GLB，或把目前視角投影成 2D 的 SVG、DXF。

use crate::args::ExportArgs;
use crate::views::{view, VIEW_NAMES};
use crate::{project, Api, ApiError, ApiResult, Code};
use geom::sketch::sample_entity;
use geom::view2d::{format_view_dxf, format_view_svg, project_view_2d, ProjectOpts, ViewSketch, ViewSolid};
use geom::{export_pairs, referenced_textures, DisplayMesh, ExportItem, LengthUnit};
use kernel_api::GeometryKernel;
use serde_json::{json, Map};

const EXTS: &[&str] = &["step", "stp", "stl", "3mf", "glb", "svg", "dxf"];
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
            if !flat.iter().any(|f| f.top_id == id.as_str() || f.id == id.as_str()) {
                return Err(ApiError::new(Code::NotFound, format!("找不到物件：{id}")));
            }
        }
        let picked = |top: &str, id: &str| a.ids.is_empty() || a.ids.iter().any(|s| s.as_str() == top || s.as_str() == id);
        let items: Vec<ExportItem> = flat
            .iter()
            .filter(|f| picked(f.top_id, f.id))
            .map(|f| {
                let custom = session.doc.resolve_custom(f.mat).cloned();
                let textures = referenced_textures(&session.doc.textures, custom.as_ref());
                ExportItem {
                    name: f.name.clone().into_owned(),
                    world: f.world.to_cols_array(),
                    geom: f.geom.clone().into_owned(),
                    color: f.color.clone().into_owned(),
                    mat: f.mat.cloned(),
                    custom,
                    textures,
                }
            })
            .collect();
        let pairs = export_pairs(&items);

        // 匯出單位：未指定時 STL/3MF 用 mm（切片軟體預期）、SVG/DXF 跟隨文件顯示單位
        let unit_arg = match &a.unit {
            Some(s) => Some(LengthUnit::from_code(s).ok_or_else(|| {
                ApiError::new(Code::Usage, format!("不認得的單位「{s}」，可用：mm、cm、m、km、in、ft、mi"))
            })?),
            None => None,
        };
        let mut extra = Map::new();
        let bytes: Vec<u8> = match ext.as_str() {
            "step" | "stp" => {
                // STEP 維持 mm 宣告（檔案內有單位宣告，讀取端自行換算）
                if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
                    return Err(ApiError::new(
                        Code::Usage,
                        format!("STEP 匯出維持 mm 宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
                    ));
                }
                extra.insert("unit".into(), json!("mm"));
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                self.kernel.export_step(&pairs).map_err(|e| ApiError::new(Code::Kernel, e))?
            }
            "stl" => {
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                let linear = a.linear.unwrap_or(0.1);
                if !(linear > 0.0) {
                    return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
                }
                let tris = self.kernel.export_stl(&pairs, linear).map_err(|e| ApiError::new(Code::Kernel, e))?;
                let unit = unit_arg.unwrap_or(LengthUnit::Mm);
                extra.insert("unit".into(), json!(unit.code()));
                geom::stl::write_binary_stl_unit(&tris, unit)
            }
            "3mf" => {
                // 3MF 維持 mm 宣告（model unit="millimeter"，讀取端自行換算），比照 STEP
                if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
                    return Err(ApiError::new(
                        Code::Usage,
                        format!("3MF 匯出維持 mm 宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
                    ));
                }
                extra.insert("unit".into(), json!("mm"));
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                let linear = a.linear.unwrap_or(0.1);
                if !(linear > 0.0) {
                    return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
                }
                // 逐物件網格＋名稱＋實際顯示色（多物件 3MF，切片軟體可分辨）
                let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
                for item in &items {
                    let tris = self
                        .kernel
                        .export_stl(&export_pairs(std::slice::from_ref(item)), linear)
                        .map_err(|e| ApiError::new(Code::Kernel, e))?;
                    tris_list.push(tris);
                }
                let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
                let mf_items: Vec<geom::mesh3mf::ThreeMfItem<'_>> = items
                    .iter()
                    .zip(&tris_list)
                    .zip(&colors)
                    .map(|((item, tris), color)| geom::mesh3mf::ThreeMfItem {
                        tris,
                        name: &item.name,
                        color: Some(color.as_str()),
                    })
                    .collect();
                geom::mesh3mf::write_3mf_items(&mf_items).map_err(|e| ApiError::new(Code::Op, e))?
            }
            "glb" => {
                // GLB 固定公尺 Y-up（glTF 規格），比照 STEP/3MF：非 mm --unit 報錯
                if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
                    return Err(ApiError::new(
                        Code::Usage,
                        format!("GLB 匯出固定公尺宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
                    ));
                }
                extra.insert("unit".into(), json!("m"));
                if items.is_empty() {
                    return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
                }
                let linear = a.linear.unwrap_or(0.1);
                if !(linear > 0.0) {
                    return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
                }
                // 逐物件網格＋名稱＋PBR 材質（顏色/金屬度/粗糙度/透明度/清漆）
                let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
                let mut uv_list: Vec<Option<Vec<f32>>> = Vec::with_capacity(items.len());
                for item in &items {
                    // 含 UV 的網格走 soup＋UV 路徑保留 TEXCOORD_0，其餘走 kernel
                    if let Some((tris, uv)) = geom::glb::mesh_uv_soup(item) {
                        tris_list.push(tris);
                        uv_list.push(Some(uv));
                    } else {
                        let tris = self
                            .kernel
                            .export_stl(&export_pairs(std::slice::from_ref(item)), linear)
                            .map_err(|e| ApiError::new(Code::Kernel, e))?;
                        tris_list.push(tris);
                        uv_list.push(None);
                    }
                }
                let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
                let glb_items: Vec<geom::glb::GlbItem<'_>> = items
                    .iter()
                    .zip(&tris_list)
                    .zip(&uv_list)
                    .zip(&colors)
                    .map(|(((item, tris), uv), color)| geom::glb::GlbItem {
                        tris,
                        name: &item.name,
                        color: color.as_str(),
                        mat: item.mat.as_ref(),
                        custom: item.custom.as_ref(),
                        double_sided: matches!(&item.geom, geom::Geom::Nurbs { capped: false, .. }),
                        uv: uv.as_deref(),
                        textures: &item.textures,
                    })
                    .collect();
                geom::glb::write_glb(&glb_items).map_err(|e| ApiError::new(Code::Op, e))?
            }
            "svg" | "dxf" => {
                let name = a.view.as_deref().unwrap_or("front");
                let (dir, up) = view(name).ok_or_else(|| {
                    ApiError::new(Code::Usage, format!("不認得的視圖「{name}」，可用：{}", VIEW_NAMES.join("、")))
                })?;
                let mut meshes: Vec<(DisplayMesh, [f64; 16])> = Vec::with_capacity(items.len());
                for item in &items {
                    let out = self.kernel.mesh(&item.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
                    meshes.push((out.mesh, item.world));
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
                let unit = unit_arg.unwrap_or(session.doc.display_unit);
                // SVG 後綴只支援 mm/cm/in，不支援時退回 mm 並在結果標明
                let effective = if ext == "svg" && !unit.svg_supported() { LengthUnit::Mm } else { unit };
                extra.insert("unit".into(), json!(effective.code()));
                let text = if ext == "svg" { format_view_svg(&p, SVG_MARGIN_MM, unit) } else { format_view_dxf(&p, unit) };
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
        // STEP 維持 mm 宣告（SI milli metre），不跟隨顯示/匯出單位
        assert!(text.contains("MILLI"), "STEP 應宣告 mm 單位");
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
    fn 匯出單位_stl_縮放_step_非_mm_報錯_svg_退回() {
        let dir = test_dir("export-unit");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let run = |api: &mut Api, out: &str, unit: &str| {
            api.export(&ExportArgs { file: "box.d123".into(), out: out.into(), unit: Some(unit.into()), ..Default::default() })
        };
        // STL 以 m 匯出：10mm 邊跨度應為 0.01（box XY 置中，x 為 -5..5mm）
        let v = run(&mut api, "m.stl", "m").unwrap();
        assert_eq!(v["unit"], "m");
        let tris = geom::stl::parse_stl_any(&std::fs::read(dir.join("m.stl")).unwrap()).unwrap();
        let max_x = tris.iter().step_by(3).fold(f32::MIN, |a, &b| a.max(b));
        let min_x = tris.iter().step_by(3).fold(f32::MAX, |a, &b| a.min(b));
        assert!((max_x - min_x - 0.01).abs() < 1e-6, "span_x={}", max_x - min_x);
        // STEP 指定非 mm 報錯、mm 可
        assert_eq!(run(&mut api, "a.step", "in").unwrap_err().code, Code::Usage);
        run(&mut api, "b.step", "mm").unwrap();
        // SVG 指定 m 退回 mm 並標明；DXF 指定 in 宣告 INSUNITS=1
        let v = run(&mut api, "a.svg", "m").unwrap();
        assert_eq!(v["unit"], "mm");
        assert!(std::fs::read_to_string(dir.join("a.svg")).unwrap().contains("mm\""));
        let v = run(&mut api, "a.dxf", "in").unwrap();
        assert_eq!(v["unit"], "in");
        assert!(std::fs::read_to_string(dir.join("a.dxf")).unwrap().contains("$INSUNITS"));
        // 不認得的單位
        assert_eq!(run(&mut api, "x.stl", "yd").unwrap_err().code, Code::Usage);
    }

    #[test]
    fn 匯出_3mf_是_zip_且非_mm_單位報錯() {
        let dir = test_dir("export-3mf");
        box_project(&dir);
        let v = export(&dir, "a.3mf", None).unwrap();
        assert_eq!(v["format"], "3mf");
        assert_eq!(v["unit"], "mm");
        let bytes = std::fs::read(dir.join("a.3mf")).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert!(bytes.windows(15).any(|w| w == b"3D/3dmodel.mode"));
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .export(&ExportArgs { file: "box.d123".into(), out: "b.3mf".into(), unit: Some("in".into()), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn 匯出_glb_是_gltf_且非_mm_單位報錯() {
        let dir = test_dir("export-glb");
        box_project(&dir);
        let v = export(&dir, "a.glb", None).unwrap();
        assert_eq!(v["format"], "glb");
        assert_eq!(v["unit"], "m");
        let bytes = std::fs::read(dir.join("a.glb")).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let root: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
        // 10×20×30mm 方塊 → 公尺 Y-up：y（原 z）0..0.03
        let max = &root["accessors"][0]["max"];
        assert!((max[1].as_f64().unwrap() - 0.03).abs() < 1e-6, "{max}");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .export(&ExportArgs { file: "box.d123".into(), out: "b.glb".into(), unit: Some("in".into()), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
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
