//! `import` 與 `convert_mesh`：匯入外部檔案成為物件，並把網格轉成可編輯的實體。
//!
//! 照桌面程式 `main.rs` 的 `import_stl`、`import_step`、`import_123dx` 與 `import2d_ctrl.rs` 的做法。
//! 差別是沒有檔案對話框，也不寫 123dx 的網格快取（桌面程式用來顯示，headless 不需要）。

use crate::{ApiError, Code, Kernel, Paths};
use drawing123d_engine::mesh_convert::{convert_mesh as convert_one, NATIVE_MODE, SMART_MODE};
use geom::{encode_mesh_b64, hash_bytes, hash_text, Geom, LengthUnit, StepAssembly};
use kernel_api::GeometryKernel;
use serde::Deserialize;
use session::{Command, Session};

const IMPORT_EXTS: &[&str] = &["stl", "step", "stp", "123dx", "svg", "dxf", "glb", "skp"];

pub fn import(session: &mut Session, kernel: &mut Kernel, paths: &Paths, path: &str, unit: Option<&str>) -> Result<String, ApiError> {
    // unit 只對無單位宣告的 STL 有意義（假設單位，預設 mm）；
    // STEP/SVG/DXF 讀檔案自己的單位宣告，指定 unit 直接報錯避免誤解。
    let assumed = match unit {
        Some(s) => Some(LengthUnit::from_code(s).ok_or_else(|| {
            ApiError::new(Code::Usage, format!("不認得的單位「{s}」，可用：mm、cm、m、km、in、ft、mi"))
        })?),
        None => None,
    };
    let full = paths.input(path, IMPORT_EXTS)?;
    let bytes = std::fs::read(&full).map_err(|e| ApiError::new(Code::Io, format!("讀取檔案失敗：{e}")))?;
    let file = full.file_name().and_then(|s| s.to_str()).unwrap_or("import").to_owned();
    let name = full.file_stem().and_then(|s| s.to_str()).unwrap_or("import").to_owned();
    let ext = full.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if assumed.is_some() && ext != "stl" {
        return Err(ApiError::new(Code::Usage, "unit 只適用於 STL 匯入（假設單位）；STEP/SVG/DXF/GLB/SKP 依檔案宣告的單位換算"));
    }
    match ext.as_str() {
        "stl" => import_stl(session, &bytes, name, assumed.unwrap_or(LengthUnit::Mm)),
        "step" | "stp" => import_step(session, kernel, &bytes, name),
        "123dx" => import_123dx(session, kernel, &bytes, &file, &name),
        "svg" | "dxf" => import_2d(session, &bytes, &file, name),
        "glb" => import_glb(session, &bytes, name),
        "skp" => import_skp(session, &bytes, name),
        _ => Err(ApiError::new(Code::Usage, "不支援的匯入格式")),
    }
}

/// 讀 STEP 檔並解析組裝結構，給 `import_assembly`／`reimport_assembly`／
/// `reimport_part` 共用。只收 `.step`／`.stp`（其他副檔名回 `Usage`，同
/// `import` 的副檔名檢查）；路徑經 `paths.input` 限制在工作資料夾內。
/// 回傳（STEP 原文、雜湊、檔名去副檔名、組裝結構）。
pub fn read_step_assembly(
    paths: &Paths,
    kernel: &mut Kernel,
    path: &str,
) -> Result<(String, String, String, StepAssembly), ApiError> {
    let full = paths.input(path, &["step", "stp"])?;
    let bytes = std::fs::read(&full).map_err(|e| ApiError::new(Code::Io, format!("讀取檔案失敗：{e}")))?;
    let name = full.file_stem().and_then(|s| s.to_str()).unwrap_or("import").to_owned();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let hash = hash_text(&text);
    let asm = kernel.step_assembly(text.as_bytes(), &hash).map_err(|e| ApiError::new(Code::Kernel, e))?;
    Ok((text, hash, name, asm))
}

fn import_stl(session: &mut Session, bytes: &[u8], name: String, assumed: LengthUnit) -> Result<String, ApiError> {
    let mut tris = geom::stl::parse_stl_any(bytes).map_err(|e| ApiError::new(Code::Format, e))?;
    // 假設單位換算成 mm 後再焊接（焊接容差維持 mm 語義）
    geom::stl::scale_tris_to_mm(&mut tris, assumed);
    // 與桌面程式相同的焊接容差，讓共用的頂點合併成同一個
    let welded = geom::stl::weld_mesh(&tris, 1e-4);
    let data = encode_mesh_b64(&welded);
    let hash = hash_bytes(bytes);
    session
        .execute(Command::AddMesh { data, hash, name })
        .map_err(|e| ApiError::new(Code::Op, e))
}

fn import_glb(session: &mut Session, bytes: &[u8], name: String) -> Result<String, ApiError> {
    // GLB 固定公尺 Y-up（glTF 規格），解析時烘成 mm Z-up 網格；
    // 材質/貼圖/UV 保留進文件級自訂材質（0.29.0）
    let import = geom::glb::parse_glb(bytes, &name).map_err(|e| ApiError::new(Code::Format, e))?;
    session.execute(Command::ImportGlb { import }).map_err(|e| ApiError::new(Code::Op, e))
}

fn import_skp(session: &mut Session, bytes: &[u8], name: String) -> Result<String, ApiError> {
    // SketchUp .skp：OpenSKP 在記憶體轉成 GLB 再走 GLB 匯入（英吋 → mm Z-up），
    // 每個群組／元件擺放一個網格物件，材質/貼圖/UV 保留為自訂材質
    let import = geom::skp::parse_skp(bytes, &name).map_err(|e| ApiError::new(Code::Format, e))?;
    session.execute(Command::ImportGlb { import }).map_err(|e| ApiError::new(Code::Op, e))
}

fn import_step(session: &mut Session, kernel: &mut Kernel, bytes: &[u8], name: String) -> Result<String, ApiError> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let hash = hash_text(&text);
    let asm = kernel.step_assembly(text.as_bytes(), &hash).map_err(|e| ApiError::new(Code::Kernel, e))?;
    // 多個實例才需要保留組裝結構；單一零件就用它的顏色
    let cmd = if asm.instances.len() > 1 {
        Command::ImportStepAssembly { data: text, hash, name, asm }
    } else {
        let color = asm.instances.first().and_then(|i| i.color.clone());
        Command::ImportStepSingle { data: text, hash, name, color }
    };
    session.execute(cmd).map_err(|e| ApiError::new(Code::Op, e))
}

fn import_123dx(session: &mut Session, kernel: &mut Kernel, bytes: &[u8], file: &str, base: &str) -> Result<String, ApiError> {
    let imp = kernel.import_123dx(bytes, base).map_err(|e| ApiError::new(Code::Kernel, e))?;
    let mut warn = String::new();
    if imp.bad_faces > 0 {
        warn.push_str(&format!("；有 {} 個面的網格破損", imp.bad_faces));
    }
    if !imp.skipped.is_empty() {
        warn.push_str(&format!("；略過 {} 個零件：{}", imp.skipped.len(), imp.skipped.join("、")));
    }
    let msg = session
        .execute(Command::Import123dx { file: file.to_owned(), parts: imp.parts })
        .map_err(|e| ApiError::new(Code::Op, e))?;
    Ok(format!("{msg}{warn}"))
}

fn import_2d(session: &mut Session, bytes: &[u8], file: &str, name: String) -> Result<String, ApiError> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    // SVG 依來源（例如 Inkscape、Illustrator）決定單位與座標處理；DXF 不需要
    let source = geom::import2d::is_svg(file, &text).then(|| geom::import2d::detect_svg_source(&text));
    let r = geom::import2d::parse_2d(&text, file, source).map_err(|e| ApiError::new(Code::Format, e))?;
    let contours = r.face.then_some(r.contours);
    session
        .execute(Command::Import2d { name, entities: r.entities, contours })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 網格轉實體的模式，對應 `drawing123d_engine::mesh_convert` 的模式值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConvertMode {
    /// 先試智慧特徵辨識，失敗再用原生轉換
    #[default]
    Smart,
    /// 直接還原平面與曲面
    Native,
    /// 只還原平面
    Planar,
    /// 保留原始三角形網格的面數
    Raw,
}

impl ConvertMode {
    fn value(self) -> u32 {
        match self {
            Self::Smart => SMART_MODE,
            Self::Native => NATIVE_MODE,
            Self::Planar => 1,
            Self::Raw => 0,
        }
    }
}

/// 把網格轉成 STEP 實體。`ids` 為空時轉換文件裡所有網格；任何一個失敗就整批失敗，不寫入。
pub fn convert_mesh(session: &mut Session, kernel: &mut Kernel, ids: &[String], mode: ConvertMode) -> Result<String, ApiError> {
    let targets: Vec<(String, Geom)> = {
        let leaves = session.doc.flatten(true);
        if ids.is_empty() {
            leaves
                .iter()
                .filter(|f| matches!(&*f.geom, Geom::Mesh { .. }))
                .map(|f| (f.id.to_owned(), f.geom.clone().into_owned()))
                .collect()
        } else {
            let mut v = Vec::with_capacity(ids.len());
            for id in ids {
                let hit = leaves
                    .iter()
                    .find(|f| f.id == id.as_str())
                    .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到實體：{id}")))?;
                if !matches!(&*hit.geom, Geom::Mesh { .. }) {
                    return Err(ApiError::new(Code::Op, format!("物件 {id} 不是網格，不能轉換")));
                }
                v.push((id.clone(), hit.geom.clone().into_owned()));
            }
            v
        }
    };
    if targets.is_empty() {
        return Err(ApiError::new(Code::Op, "沒有可以轉換的網格物件"));
    }

    let mut items = Vec::with_capacity(targets.len());
    let mut lines = Vec::with_capacity(targets.len());
    for (id, geom) in targets {
        let conv = convert_one(kernel, &geom, mode.value()).map_err(|e| ApiError::new(Code::Kernel, e))?;
        lines.push(format!("{id}：{} 個面，體積誤差 {:.2}%", conv.faces, conv.volume_error() * 100.0));
        items.push((id, conv.geom));
    }
    let n = items.len();
    session
        .execute(Command::ConvertMeshes { items })
        .map_err(|e| ApiError::new(Code::Op, e))?;
    Ok(format!("已轉換 {n} 個網格：{}", lines.join("；")))
}

#[cfg(test)]
mod tests {
    use crate::args::{InfoArgs, QueryArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use kernel_api::GeometryKernel;
    use serde_json::{json, Value};
    use std::path::Path;

    fn new_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
    }

    fn run_on(dir: &Path, file: &str, ops: Vec<Value>, out: &str) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.run(&RunArgs { file: file.into(), ops, out: Some(out.into()), ..Default::default() })
    }

    fn query(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.query(&QueryArgs { file: file.into(), faces: true, ..Default::default() }).unwrap()
    }

    fn solid_volume(dir: &Path, file: &str) -> Option<f64> {
        let v = query(dir, file);
        v["objects"].as_array()?.iter().find(|o| o["type"] == "solid")?["volume"].as_f64()
    }

    /// 邊長 10 的立方體三角形（每三角形 9 個 f32）。
    fn cube_tris() -> Vec<f32> {
        let p = [[0.0f32, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0], [10.0, 0.0, 10.0], [10.0, 10.0, 10.0], [0.0, 10.0, 10.0]];
        let quads = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [2, 3, 7, 6], [1, 2, 6, 5], [0, 4, 7, 3]];
        let mut tris = Vec::new();
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in t {
                    tris.extend_from_slice(&p[i]);
                }
            }
        }
        tris
    }

    #[test]
    fn stl_匯入後轉成_step_實體() {
        let dir = test_dir("import-stl");
        new_project(&dir);
        std::fs::write(dir.join("cube.stl"), geom::stl::write_binary_stl(&cube_tris())).unwrap();
        let ops = vec![
            json!({"op": "import", "path": "cube.stl", "as": "m"}),
            json!({"op": "convert_mesh", "ids": ["$m"]}),
        ];
        let v = run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let id = v["aliases"]["m"][0].as_str().unwrap().to_owned();

        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let info = api.info(&InfoArgs { file: "out.d123".into() }).unwrap();
        let node = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == id.as_str()).unwrap();
        assert_eq!(node["kind"], "imported:step");
    }

    #[test]
    fn stl_匯入假設單位換算() {
        let dir = test_dir("import-stl-unit");
        new_project(&dir);
        std::fs::write(dir.join("cube.stl"), geom::stl::write_binary_stl(&cube_tris())).unwrap();
        // 邊長 10 的座標假設為 cm → 100mm 立方體，體積 1,000,000 mm³
        let ops = vec![
            json!({"op": "import", "path": "cube.stl", "unit": "cm", "as": "m"}),
            json!({"op": "convert_mesh", "ids": ["$m"]}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").expect("應有實體");
        assert!((vol - 1_000_000.0).abs() / 1_000_000.0 < 0.01, "體積應約 1000000，實際 {vol}");
        // 非 STL 指定 unit 報錯；不認得的單位報錯
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "cube.stl", "unit": "yd"})], "x.d123").unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn step_匯入後體積正確() {
        let dir = test_dir("import-step");
        new_project(&dir);
        run_on(&dir, "p.d123", vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}})], "src.d123").unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "src.d123").unwrap();
        let items: Vec<([f64; 16], geom::Geom)> = loaded
            .session
            .doc
            .flatten(true)
            .into_iter()
            .map(|f| (f.world.to_cols_array(), f.geom.clone().into_owned()))
            .collect();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let bytes = api.kernel.export_step(&items).unwrap();
        std::fs::write(dir.join("box.step"), bytes).unwrap();

        run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "box.step"})], "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").expect("應有實體");
        assert!((vol - 1000.0).abs() / 1000.0 < 0.01, "體積應約 1000，實際 {vol}");
    }

    #[test]
    fn svg_矩形匯入後拉伸成體積約_2000() {
        let dir = test_dir("import-svg");
        new_project(&dir);
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><rect x="0" y="0" width="20" height="20"/></svg>"#;
        std::fs::write(dir.join("r.svg"), svg).unwrap();
        let ops = vec![
            json!({"op": "import", "path": "r.svg"}),
            json!({"op": "extrude", "sketch": "$last", "dist": 5}),
        ];
        run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let vol = solid_volume(&dir, "out.d123").expect("應有實體");
        assert!((vol - 2000.0).abs() / 2000.0 < 0.01, "體積應約 2000，實際 {vol}");
    }

    #[test]
    fn 不存在的檔案回傳_io_不支援的副檔名回傳_usage() {
        let dir = test_dir("import-errors");
        new_project(&dir);
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "nope.stl"})], "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Io);

        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "a.txt"})], "out2.d123").unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn glb_匯入材質保留且可再匯出() {
        let dir = test_dir("import-glb");
        new_project(&dir);
        // 先建方塊匯出 GLB，再匯入回來
        run_on(&dir, "p.d123", vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 20, "h": 30}, "as": "b"})], "src.d123").unwrap();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.export(&crate::args::ExportArgs { file: "src.d123".into(), out: "box.glb".into(), ..Default::default() }).unwrap();
        let v = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "box.glb", "as": "m"})], "out.d123").unwrap();
        assert!(v["aliases"]["m"].as_array().is_some_and(|a| !a.is_empty()));
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        assert_eq!(loaded.session.doc.custom_materials.len(), 1, "PBR 材質保留為自訂材質");
        // unit 對 GLB 報錯
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "box.glb", "unit": "cm"})], "x.d123").unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    /// 一個紅色方塊面元件，擺兩個（SketchUp 2017 格式，座標英吋）。
    fn write_skp(path: &std::path::Path) {
        use openskp::create::{DefinitionOptions, FaceOptions, InstanceOptions, create};
        let mut b = create();
        let red = b.add_material("Red", [255, 0, 0], None).unwrap();
        let mut def = b.add_component_definition("Box", &DefinitionOptions::default()).unwrap();
        let face = FaceOptions { material: Some(red), ..Default::default() };
        def.add_face(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]], &face).unwrap();
        let boxed = def.close().unwrap();
        for (i, x) in [0.0, 20.0].into_iter().enumerate() {
            let opts = InstanceOptions { name: Some(format!("Box{i}")), translation: [x, 0.0, 0.0], ..Default::default() };
            b.add_instance(boxed, &opts).unwrap();
        }
        std::fs::write(path, b.to_bytes().unwrap()).unwrap();
    }

    #[test]
    fn skp_匯入每個元件一物件且材質保留() {
        let dir = test_dir("import-skp");
        new_project(&dir);
        write_skp(&dir.join("house.skp"));
        let v = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "house.skp", "as": "h"})], "out.d123").unwrap();
        assert_eq!(v["aliases"]["h"].as_array().map(|a| a.len()), Some(2), "{v}");
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        assert_eq!(loaded.session.doc.custom_materials.len(), 1, "SketchUp 材質保留為自訂材質");
        // unit 對 SKP 報錯；壞檔回 Format
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "house.skp", "unit": "cm"})], "x.d123").unwrap_err();
        assert_eq!(err.code, Code::Usage);
        std::fs::write(dir.join("bad.skp"), b"not a sketchup file").unwrap();
        let err = run_on(&dir, "p.d123", vec![json!({"op": "import", "path": "bad.skp"})], "y.d123").unwrap_err();
        assert_eq!(err.code, Code::Format);
    }

    #[test]
    fn 對實體方塊執行_convert_mesh_回傳_op() {
        let dir = test_dir("import-convert-solid");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "convert_mesh", "ids": ["$b"]}),
        ];
        let err = run_on(&dir, "p.d123", ops, "out.d123").unwrap_err();
        assert_eq!(err.code, Code::Op);
    }
}
