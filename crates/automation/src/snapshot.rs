//! `snapshot`：不需要顯示卡，把文件的目前視角畫成 PNG。

use crate::args::SnapshotArgs;
use crate::render_engine::{EngineChoice, Quality, RealEngine, engine_arg, render_real_api};
use crate::raster::{render, Scene, TriMat};
use crate::views::view;
use crate::{project, smooth, Api, ApiError, Code};
use geom::sketch::sample_entity;
use kernel_api::GeometryKernel;
use serde_json::{json, Value};
use doc::{Doc, FlatSketch, FlatSolid};
use geom::{DisplayMesh, MaterialSpec};

const MIN_SIDE: u32 = 64;
const MAX_SIDE: u32 = 4096;
const SKETCH_COLOR: [u8; 3] = [20, 90, 200];
const EDGE_COLOR: [u8; 3] = [40, 40, 40];
const FALLBACK_COLOR: [u8; 3] = [160, 160, 160];

impl Api {
    /// 回傳 (結果 JSON, PNG 位元組)。給了 `out` 才寫檔。
    pub fn snapshot(&mut self, a: &SnapshotArgs) -> Result<(Value, Vec<u8>), ApiError> {
        let width = a.width.unwrap_or(800);
        let height = a.height.unwrap_or(600);
        let side_ok = |s: u32| (MIN_SIDE..=MAX_SIDE).contains(&s);
        if !side_ok(width) || !side_ok(height) {
            return Err(ApiError::new(Code::Usage, format!("圖片尺寸每邊必須在 {MIN_SIDE} 到 {MAX_SIDE} 之間")));
        }
        let name = a.view.as_deref().unwrap_or("iso");
        let (dir, up) = view(name).ok_or_else(|| {
            ApiError::new(Code::Usage, format!("不認得的視圖「{name}」"))
        })?;
        let out_path = match &a.out {
            Some(o) => Some(self.paths.output(o, &["png"], a.force)?),
            None => None,
        };
        let loaded = project::load(&self.paths, &a.file)?;
        let session = &loaded.session;

        let picked = |top: &str, id: &str| a.ids.is_empty() || a.ids.iter().any(|s| s.as_str() == top || s.as_str() == id);
        let flat = session.doc.flatten_display(false);
        let sketches = session.doc.sketches(false);
        // 指定 id 查無（或已隱藏，不在可見集合內）直接報錯，不要靜默畫出全白圖
        for id in &a.ids {
            let known = flat.iter().any(|f| f.top_id == id.as_str() || f.id == id.as_str())
                || sketches.iter().any(|s| s.top_id == id.as_str() || s.node.id.as_str() == id.as_str());
            if !known {
                return Err(ApiError::new(Code::NotFound, format!("找不到物件：{id}")));
            }
        }
        let (engine, choice) = engine_arg(a.engine.as_deref(), "raster")?;
        let real = match choice { EngineChoice::Real(e) => Some(e), EngineChoice::Raster => None };
        let cpu = real.is_some();
        let quality = Quality::new(a.spp, a.denoise);
        let mut scene = Scene { triangles: Vec::new(), lines: Vec::new(), render: a.render || cpu };
        let mut objects = 0usize;

        // 顯示用攤平：套爆炸位移（set_explode 的百分比）；query／export 維持模型座標
        for f in flat.iter().filter(|f| picked(f.top_id, f.id)) {
            objects += 1;
            let out = self.kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
            push_solid(&mut scene, &out.mesh, f, &session.doc);
        }

        for s in sketches.iter().filter(|s| picked(s.top_id, s.node.id.as_str())) {
            objects += 1;
            push_sketch(&mut scene, s);
        }

        let (rgba, used, fallback) = match real {
            Some(e) => {
                let r = render_real_api(&scene, dir, up, width, height, None, quality, e)?;
                (r.rgba, r.used, r.fallback)
            }
            None => (render(&scene, dir, up, width, height), "raster", None),
        };
        let png = encode_png(&rgba, width, height)?;
        if let Some(path) = &out_path {
            project::write_atomic(path, &png)?;
        }
        let result = json!({
            "out": out_path.as_ref().map(|p| p.display().to_string()),
            "width": width,
            "height": height,
            "view": name,
            "objects": objects,
            "explode_percent": session.doc.explode_percent,
            "render": a.render || cpu,
            "engine": engine,
            "engine_used": used,
            "gpu_fallback": fallback,
            "spp": cpu.then_some(quality.spp),
            "denoise": cpu.then_some(quality.denoise),
        });
        Ok((result, png))
    }
}

/// GUI「單張圖 CPU 擬真渲染」的參數（0.36.0）：文件副本、目前鏡頭方向。
pub struct StillOptions {
    pub width: u32,
    pub height: u32,
    pub spp: u32,
    pub denoise: bool,
    pub dir: [f64; 3],
    pub up: [f64; 3],
}

/// 把目前文件姿態用路徑追蹤算繪成單張 PNG（有 GPU 用 GPU，否則 CPU），不需要先存檔。
pub fn render_png_doc<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &StillOptions,
) -> Result<Vec<u8>, ApiError> {
    let side_ok = |s: u32| (MIN_SIDE..=MAX_SIDE).contains(&s);
    if !side_ok(opts.width) || !side_ok(opts.height) {
        return Err(ApiError::new(
            Code::Usage,
            format!("圖片尺寸每邊必須在 {MIN_SIDE} 到 {MAX_SIDE} 之間"),
        ));
    }
    let mut scene = Scene { triangles: Vec::new(), lines: Vec::new(), render: true };
    for f in doc.flatten_display(false).iter() {
        let out = kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
        push_solid(&mut scene, &out.mesh, f, doc);
    }
    if scene.triangles.is_empty() {
        return Err(ApiError::new(Code::Usage, "沒有可見的物件可以畫"));
    }
    let r = render_real_api(
        &scene,
        opts.dir,
        opts.up,
        opts.width,
        opts.height,
        None,
        Quality { spp: opts.spp, denoise: opts.denoise },
        RealEngine::Auto,
    )?;
    encode_png(&r.rgba, opts.width, opts.height)
}

/// 實體的三角形（與邊線，渲染模式不畫）加進場景，位置套 `f.world`。
pub(crate) fn push_solid(scene: &mut Scene, m: &DisplayMesh, f: &FlatSolid<'_>, doc: &Doc) {
    let world = f.world.to_cols_array();
    let (color, mat) = look(f.mat, &f.color, doc);
    // 塗過的面用自己的材質
    let painted: Vec<_> = f.paints.iter().map(|p| look(p.mat.as_ref(), &p.color, doc)).collect();
    let own = owners(m, f.paints);
    let pos = |i: u32| {
        let i = i as usize * 3;
        xform(&world, [m.positions[i] as f64, m.positions[i + 1] as f64, m.positions[i + 2] as f64])
    };
    let turn = f.world.inverse().transpose();
    for (k, t) in m.indices.chunks_exact(3).enumerate() {
        let (color, mat) = own.get(k).copied().flatten().map_or((color, mat), |i| painted[i]);
        // 鏡射過的物件三角形繞向會反，玻璃要靠繞向分裡外
        let (b, c) = if f.world.determinant() < 0.0 { (t[2], t[1]) } else { (t[1], t[2]) };
        let v = [t[0], b, c].map(pos);
        // 只有渲染模式用得到
        let normals = if scene.render { given(&turn, m, [t[0], b, c]) } else { None };
        let normals = normals.and_then(|n| smooth::normals(&v, n));
        scene.triangles.push((v, color, TriMat { normals, ..mat }));
    }
    if scene.render { return; }
    for seg in m.edges.chunks_exact(6) {
        let p = |k: usize| xform(&world, [seg[k] as f64, seg[k + 1] as f64, seg[k + 2] as f64]);
        scene.lines.push(([p(0), p(3)], EDGE_COLOR));
    }
}

/// 三個頂點的法線轉到世界座標；`turn` 是位置矩陣的反轉置，鏡射後仍然朝外。
fn given(turn: &glam::DMat4, m: &DisplayMesh, corners: [u32; 3]) -> Option<[[f64; 3]; 3]> {
    let mut out = [[0.0; 3]; 3];
    for (n, i) in out.iter_mut().zip(corners) {
        let from = m.normals.get(i as usize * 3..i as usize * 3 + 3)?;
        *n = turn.transform_vector3(glam::DVec3::from_array(std::array::from_fn(|k| f64::from(from[k])))).to_array();
    }
    Some(out)
}

/// 每個三角形用第幾個塗色；沒塗過任何一面是空的。
fn owners(m: &DisplayMesh, paints: &[geom::FacePaint]) -> Vec<Option<usize>> {
    let mut own = Vec::new();
    if !paints.is_empty() {
        own.resize(m.indices.len() / 3, None);
        for (r, which) in m.faces.iter().zip(geom::face_paint::painted_faces(m, paints)) {
            own[r.start as usize..(r.start + r.count) as usize].fill(which);
        }
    }
    own
}

/// 顯示的顏色與材質數值；預設材質沒勾「疊加物件顏色」就用材質的顏色，和畫面上一樣。
fn look(mat: Option<&MaterialSpec>, color: &str, doc: &Doc) -> ([u8; 3], TriMat) {
    let shown = match mat {
        Some(m) if doc.resolve_custom(mat).is_none() => {
            parse_color(&geom::material::effective_color(Some(&m.preset), m.overlay, color))
        }
        _ => parse_color(color),
    };
    (shown, tri_mat(mat, doc))
}

/// 材質數值（渲染模式用）：自訂材質優先，否則 preset，否則預設。
fn tri_mat(mat: Option<&MaterialSpec>, doc: &Doc) -> TriMat {
    if let Some(c) = doc.resolve_custom(mat) {
        // 鏤空（Mask）只有全有全無，這裡當不透明
        let opacity = if matches!(c.alpha_mode, geom::AlphaMode::Blend) { c.opacity() } else { 1.0 };
        return TriMat {
            metalness: c.metallic,
            roughness: c.roughness,
            emissive: c.emissive,
            opacity,
            clearcoat: c.clearcoat,
            coat_roughness: c.clearcoat_roughness,
            normals: None,
        };
    }
    let Some(m) = mat else { return TriMat::default() };
    let p = geom::material::material_preset(&m.preset);
    TriMat {
        metalness: p.metalness,
        roughness: p.roughness,
        opacity: p.opacity,
        clearcoat: p.clearcoat,
        ..Default::default()
    }
}

/// 草圖的取樣折線（草圖平面座標）：2D 面取輪廓，一般草圖取樣每個實體（與 export 相同）。
pub(crate) fn sketch_polylines(s: &FlatSketch<'_>) -> Vec<Vec<[f64; 2]>> {
    match &s.node.face_contours {
        Some(cs) => cs
            .iter()
            .filter(|c| c.len() >= 2)
            .map(|c| c.iter().copied().chain(std::iter::once(c[0])).collect())
            .collect(),
        None => s.node.entities.iter().map(|e| sample_entity(e, 64)).filter(|p| p.len() >= 2).collect(),
    }
}

/// 草圖線段加進場景，位置套 `s.world`。
pub(crate) fn push_sketch(scene: &mut Scene, s: &FlatSketch<'_>) {
    let world = s.world.to_cols_array();
    for pl in sketch_polylines(s) {
        for pair in pl.windows(2) {
            let a = xform(&world, [pair[0][0], pair[0][1], 0.0]);
            let b = xform(&world, [pair[1][0], pair[1][1], 0.0]);
            scene.lines.push(([a, b], SKETCH_COLOR));
        }
    }
}

pub(crate) fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ApiError> {
    let mut data = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut data, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(rgba))
            .map_err(|e| ApiError::new(Code::Internal, format!("PNG 編碼失敗：{e}")))?;
    }
    Ok(data)
}

/// 解析 `#rrggbb`；格式不對時用灰色，不讓單一實體的顏色擋住整張圖。
fn parse_color(s: &str) -> [u8; 3] {
    let hex = s.trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return FALLBACK_COLOR;
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match (part(0), part(2), part(4)) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => FALLBACK_COLOR,
    }
}

/// 世界矩陣（列主序的 glam 欄向量格式）套用到一點。
pub(crate) fn xform(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

#[cfg(test)]
mod tests {
    use crate::args::{RunArgs, SnapshotArgs};
    use super::{parse_color, push_solid, Doc, Scene};
    use crate::{project, test_dir, Api, Code, Paths};
    use kernel_api::GeometryKernel;
    use serde_json::json;
    use std::path::Path;

    fn box_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let ops = vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 20, "h": 30}})];
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("box.d123".into()), ..Default::default() }).unwrap();
    }

    #[test]
    fn snapshot_png_標頭與尺寸正確() {
        let dir = test_dir("snapshot-png");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let (v, data) = api.snapshot(&SnapshotArgs { file: "box.d123".into(), ..Default::default() }).unwrap();
        assert_eq!(&data[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let reader = png::Decoder::new(std::io::Cursor::new(&data)).read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (800, 600));
        assert_eq!(v["width"], 800);
        assert_eq!(v["explode_percent"], 0.0);
    }

    #[test]
    fn 指定不存在的_id_回傳_not_found_不畫全白圖() {
        let dir = test_dir("snapshot-bad-id");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .snapshot(&SnapshotArgs { file: "box.d123".into(), ids: vec!["nope".into()], ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn 尺寸超出範圍回傳_usage() {
        let dir = test_dir("snapshot-size");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .snapshot(&SnapshotArgs { file: "box.d123".into(), width: Some(10), height: Some(10), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn 套了預設材質就用材質的顏色() {
        let dir = test_dir("snapshot-preset-color");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let mut loaded = project::load(&api.paths, "box.d123").unwrap();
        let color_with = |overlay: bool, api: &mut Api, doc: &mut Doc| {
            let id = doc.flatten_display(false)[0].id.to_owned();
            let red = geom::MaterialSpec { preset: "painted-red".into(), overlay, custom: None };
            doc.set_material(&[id], red, None);
            let flat = doc.flatten_display(false);
            let mesh = api.kernel.mesh(&flat[0].geom).unwrap().mesh;
            let mut scene = Scene { triangles: vec![], lines: vec![], render: true };
            push_solid(&mut scene, &mesh, &flat[0], doc);
            (scene.triangles[0].1, scene.triangles[0].2.clearcoat, parse_color(&flat[0].color))
        };
        let doc = &mut loaded.session.doc;
        let (color, coat, _) = color_with(false, &mut api, doc);
        assert_eq!((color, coat), ([0xb7, 0x33, 0x2b], 0.6));
        let (color, _, own) = color_with(true, &mut api, doc);
        assert_eq!(color, own, "疊加物件顏色時用物件的");
    }

    #[test]
    fn 顏色格式錯誤時用灰色() {
        assert_eq!(super::parse_color("#ff0000"), [255, 0, 0]);
        assert_eq!(super::parse_color("zz"), super::FALLBACK_COLOR);
    }

    #[test]
    fn snapshot_cpu_單張擬真() {
        let dir = test_dir("snapshot-cpu");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let (v, data) = api
            .snapshot(&SnapshotArgs {
                file: "box.d123".into(),
                width: Some(64),
                height: Some(64),
                engine: Some("cpu".into()),
                spp: Some(2),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(v["engine"], "cpu");
        assert_eq!(v["engine_used"], "cpu");
        assert_eq!(v["spp"], 2);
        assert_eq!(v["denoise"], true, "預設降噪");
        // auto：automation 測試沒有掛 GPU，退回 CPU 並說明原因
        let (v, _) = api
            .snapshot(&SnapshotArgs {
                file: "box.d123".into(),
                width: Some(64),
                height: Some(64),
                engine: Some("auto".into()),
                spp: Some(1),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(v["engine_used"], "cpu");
        assert!(v["gpu_fallback"].is_string());
        let err = api
            .snapshot(&SnapshotArgs {
                file: "box.d123".into(),
                engine: Some("vulkan".into()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
        // 指定 gpu 但沒有 GPU 後端：報錯，不偷偷改用 CPU
        assert_eq!(&data[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let err = api
            .snapshot(&SnapshotArgs {
                file: "box.d123".into(),
                engine: Some("gpu".into()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn snapshot_render_模式() {
        let dir = test_dir("snapshot-render");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let (v, data) = api.snapshot(&SnapshotArgs { file: "box.d123".into(), render: true, ..Default::default() }).unwrap();
        assert_eq!(v["render"], true);
        assert_eq!(&data[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
