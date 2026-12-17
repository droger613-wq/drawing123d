//! STEP 組裝、零件庫與爆炸圖操作：`import_assembly`、`reimport_assembly`、
//! `set_instance_hidden`、`add_part_to_library`、`add_solid_to_library`、`rename_part`、
//! `set_part_color`、`delete_part`、`add_instance`、`reimport_part`、
//! `set_explode`、`set_explode_override`。
//!
//! 執行路徑：幾何會變的操作（重新匯入、加 Instance）走 `run_checked`，
//! 先在副本上執行並用幾何核心驗算新幾何，失敗不留殘留；純狀態操作
//! （隱藏、改名、顏色、爆炸、零件庫連結）直接 `execute`，不為了驗算
//! 複製整份文件（組裝文件含 STEP blob，複製成本高且幾何沒變）。
//! `import_assembly` 比照既有 `import` 直接 `execute`：STEP 已由核心
//! 解析成組裝結構，session 也會驗證原型／實例。
//!
//! 前置檢查只做 automation 層該擋的：id 存在性（`NotFound`＋hint）、
//! 名稱／顏色／數值範圍（`Schema`）；其餘（已在零件庫、被引用不能刪等）
//! 透傳 session 的中文訊息（`Op`）。

use super::import::read_step_assembly;
use super::{check_name, is_hex_color, require_assembly, require_instance_target, require_part, run_checked};
use crate::{ApiError, Code, Kernel, Paths};
use doc::{euler_deg_to_quat, SceneNode};
use geom::{hash_text, Transform};
use kernel_api::GeometryKernel;
use session::{Command, Session};

/// 匯入 STEP 成 Assembly 節點（單一零件也一樣，不走舊 `import` 的
/// 單實例 Solid 路徑）。名稱取檔名去副檔名，來源路徑存使用者給的路徑。
pub fn import_assembly(
    session: &mut Session,
    kernel: &mut Kernel,
    paths: &Paths,
    path: &str,
) -> Result<String, ApiError> {
    let (data, hash, name, asm) = read_step_assembly(paths, kernel, path)?;
    session
        .execute(Command::ImportAssembly { data, hash, name, path: Some(path.to_owned()), asm })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 以新 STEP 內容重新匯入既有組裝節點；同 index＋proto 的實例保留
/// hidden／color／name／零件庫連結／孔／爆炸覆寫（session／doc 語義）。
pub fn reimport_assembly(
    session: &mut Session,
    kernel: &mut Kernel,
    paths: &Paths,
    id: &str,
    path: &str,
) -> Result<String, ApiError> {
    require_assembly(&session.doc, id)?;
    let (data, hash, name, asm) = read_step_assembly(paths, kernel, path)?;
    run_checked(
        session,
        kernel,
        Command::ReimportAssembly {
            id: id.to_owned(),
            data,
            hash,
            name,
            path: Some(path.to_owned()),
            asm,
        },
    )
}

pub fn set_instance_hidden(
    session: &mut Session,
    assembly_id: &str,
    instance_id: &str,
    hidden: bool,
) -> Result<String, ApiError> {
    require_instance_target(&session.doc, Some(assembly_id), instance_id)?;
    session
        .execute(Command::SetInstanceHidden {
            assembly_id: assembly_id.to_owned(),
            instance_id: instance_id.to_owned(),
            hidden,
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 把組裝的一個原型納入零件庫；同來源同原型的實例全部連結，
/// 新 `part_id` 出現在 created（可用 `as` 綁定）。
pub fn add_part_to_library(
    session: &mut Session,
    assembly_id: &str,
    proto_id: u32,
    name: &str,
) -> Result<String, ApiError> {
    let name = check_name(name, "零件")?;
    let asm = require_assembly(&session.doc, assembly_id)?;
    if !asm.protos.iter().any(|p| p.proto_id == proto_id) {
        return Err(ApiError::new(
            Code::NotFound,
            format!("組裝 {assembly_id} 裡找不到原型 proto_id {proto_id}"),
        )
        .with_hint("先用 info 查組裝節點的 protos"));
    }
    session
        .execute(Command::AddPartToLibrary {
            assembly_id: assembly_id.to_owned(),
            proto_id,
            name,
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 把自己畫的一般實體納入零件庫：幾何以局部座標匯出 STEP 並解析驗證
/// （單一實體才行），原 Solid 節點就地轉成 Instance（id／擺放／隱藏
/// 保留），新 `part_id` 出現在 created（可用 `as` 綁定）。參數化定義
/// 與材質不保留，改幾何走 `reimport_part`。走 `run_checked` 先驗算
/// 轉換後的幾何，失敗不留殘留。
pub fn add_solid_to_library(
    session: &mut Session,
    kernel: &mut Kernel,
    id: &str,
    name: &str,
) -> Result<String, ApiError> {
    let name = check_name(name, "零件")?;
    let geom = match session.doc.find(id) {
        Some(SceneNode::Solid(s)) => s.geom.clone(),
        Some(SceneNode::Group(_)) => {
            return Err(ApiError::new(
                Code::Op,
                "只能把單一實體納入零件庫，群組請先解除群組或選取群組內的實體",
            )
            .with_hint("用 info 查群組 children 裡的實體 id"));
        }
        Some(_) => {
            return Err(ApiError::new(Code::Op, "只能把單一實體納入零件庫")
                .with_hint("id 必須是一般實體（Solid）節點"));
        }
        None => {
            return Err(ApiError::new(Code::NotFound, format!("找不到實體：{id}"))
                .with_hint("先用 info 查節點 id"));
        }
    };
    const ID: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let bytes = kernel.export_step(&[(ID, geom)]).map_err(|e| ApiError::new(Code::Kernel, e))?;
    let data = String::from_utf8(bytes)
        .map_err(|_| ApiError::new(Code::Kernel, "STEP 文字編碼無效"))?;
    let hash = hash_text(&data);
    let asm = kernel.step_assembly(data.as_bytes(), &hash).map_err(|e| ApiError::new(Code::Kernel, e))?;
    run_checked(
        session,
        kernel,
        Command::AddSolidToLibrary {
            solid_id: id.to_owned(),
            name: name.clone(),
            data,
            hash,
            source_name: format!("{name}.step"),
            asm,
        },
    )
}

pub fn rename_part(session: &mut Session, part_id: &str, name: &str) -> Result<String, ApiError> {
    let name = check_name(name, "零件")?;
    require_part(&session.doc, part_id)?;
    session
        .execute(Command::RenamePart { part_id: part_id.to_owned(), name })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 設定零件預設顏色；`color` 省略（None）清除，沿用原型色。
pub fn set_part_color(
    session: &mut Session,
    part_id: &str,
    color: Option<&str>,
) -> Result<String, ApiError> {
    require_part(&session.doc, part_id)?;
    if let Some(c) = color
        && !is_hex_color(c)
    {
        return Err(ApiError::new(Code::Schema, format!("顏色格式不正確：{c}"))
            .with_hint("請用 #rrggbb；省略 color 表示清除預設顏色"));
    }
    session
        .execute(Command::SetPartColor {
            part_id: part_id.to_owned(),
            color: color.map(str::to_owned),
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 刪除零件庫零件；仍被 Instance 引用時 session 擋下並回報引用數。
pub fn delete_part(session: &mut Session, part_id: &str) -> Result<String, ApiError> {
    require_part(&session.doc, part_id)?;
    session
        .execute(Command::DeletePart { part_id: part_id.to_owned() })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 從零件庫加入 Instance 節點。`pos`／`rot_deg`／`scale` 省略時用
/// 原點／不旋轉／等比 1（比照 `add_prim` 的 pos／rot_deg 慣例）。
pub fn add_instance(
    session: &mut Session,
    kernel: &mut Kernel,
    part_id: &str,
    pos: Option<[f64; 3]>,
    rot_deg: Option<[f64; 3]>,
    scale: Option<[f64; 3]>,
) -> Result<String, ApiError> {
    require_part(&session.doc, part_id)?;
    let pos = pos.unwrap_or([0.0; 3]);
    let rot_deg = rot_deg.unwrap_or([0.0; 3]);
    let scale = scale.unwrap_or([1.0; 3]);
    if pos.iter().chain(&rot_deg).any(|v| !v.is_finite()) {
        return Err(ApiError::new(Code::Schema, "pos 與 rot_deg 必須是有限數值"));
    }
    if scale.iter().any(|v| !v.is_finite() || *v == 0.0) {
        return Err(ApiError::new(Code::Schema, "scale 每軸必須是非零的有限數值"));
    }
    let t = Transform { p: pos, q: euler_deg_to_quat(rot_deg), s: scale };
    run_checked(
        session,
        kernel,
        Command::AddInstance { part_id: part_id.to_owned(), t },
    )
}

/// 以新 STEP 重新匯入零件庫零件的幾何（`proto_id` 是新檔中要用的原型）；
/// 全部連結的 Instance 一起更新。來源名稱存含副檔名的檔名（同桌面程式），
/// 來源路徑存使用者給的路徑。
pub fn reimport_part(
    session: &mut Session,
    kernel: &mut Kernel,
    paths: &Paths,
    part_id: &str,
    path: &str,
    proto_id: u32,
) -> Result<String, ApiError> {
    require_part(&session.doc, part_id)?;
    let (data, hash, _stem, asm) = read_step_assembly(paths, kernel, path)?;
    if proto_id >= asm.proto_count {
        return Err(ApiError::new(
            Code::NotFound,
            format!("STEP 檔裡找不到原型 proto_id {proto_id}，共 {} 個原型", asm.proto_count),
        )
        .with_hint("proto_id 從 0 起算；先用 import_assembly 匯入該檔再用 info 查 protos"));
    }
    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_owned();
    run_checked(
        session,
        kernel,
        Command::ReimportPart {
            part_id: part_id.to_owned(),
            data,
            hash,
            name,
            path: Some(path.to_owned()),
            proto_id,
            asm,
        },
    )
}

/// 設定爆炸百分比。超出 0..=100 由 session clamp；同值不記歷程。
/// 只影響 snapshot 顯示，不改模型座標（query／export 維持未爆炸）。
pub fn set_explode(session: &mut Session, percent: f64) -> Result<String, ApiError> {
    if !percent.is_finite() {
        return Err(ApiError::new(Code::Schema, "爆炸百分比必須為有限數值"));
    }
    session
        .execute(Command::SetExplode { percent })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 設定單一實例的爆炸方向／距離覆寫；`dir` 與 `dist` 都省略＝恢復預設。
/// `assembly_id` 省略時 `instance_id` 指 Instance 節點。
pub fn set_explode_override(
    session: &mut Session,
    assembly_id: Option<&str>,
    instance_id: &str,
    dir: Option<[f64; 3]>,
    dist: Option<f64>,
) -> Result<String, ApiError> {
    require_instance_target(&session.doc, assembly_id, instance_id)?;
    if let Some(d) = dir
        && (d.iter().any(|v| !v.is_finite()) || d == [0.0; 3])
    {
        return Err(ApiError::new(Code::Schema, "爆炸方向 dir 必須是非零的有限向量"));
    }
    if let Some(d) = dist
        && (!d.is_finite() || d < 0.0)
    {
        return Err(ApiError::new(Code::Schema, "爆炸距離 dist 必須是大於等於 0 的有限數值（mm）"));
    }
    session
        .execute(Command::SetExplodeOverride {
            assembly_id: assembly_id.map(str::to_owned),
            instance_id: instance_id.to_owned(),
            dir,
            dist,
        })
        .map_err(|e| ApiError::new(Code::Op, e))
}

#[cfg(test)]
mod tests {
    use crate::args::{InfoArgs, QueryArgs, RunArgs, SnapshotArgs};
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

    fn info_of(dir: &Path, file: &str) -> Value {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.info(&InfoArgs { file: file.into() }).unwrap()
    }

    fn volume_of(dir: &Path, file: &str, id: &str) -> f64 {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let v = api
            .query(&QueryArgs { file: file.into(), ids: vec![id.to_owned()], ..Default::default() })
            .unwrap();
        v["objects"][0]["volume"].as_f64().expect("應有體積")
    }

    /// 現場產生 STEP 測試檔：每個 (w, d, h, pos) 是一個方塊實體。
    /// 獨立 solid 匯出再匯入時原型不去重，測試不假設 proto 共用，
    /// 只用第一個實例與它的 proto_id。
    fn write_step(dir: &Path, file: &str, boxes: &[(f64, f64, f64, [f64; 3])]) {
        let stem = file.trim_end_matches(".step");
        let ops: Vec<Value> = boxes
            .iter()
            .map(|(w, d, h, pos)| {
                json!({"op": "add_prim", "kind": "box",
                       "params": {"w": w, "d": d, "h": h}, "pos": pos})
            })
            .collect();
        let src = format!("{stem}-src.d123");
        run_on(dir, "p.d123", ops, &src).unwrap();
        let loaded = project::load(&Paths::rooted(dir).unwrap(), &src).unwrap();
        let items: Vec<([f64; 16], geom::Geom)> = loaded
            .session
            .doc
            .flatten(true)
            .into_iter()
            .map(|f| (f.world.to_cols_array(), f.geom.clone().into_owned()))
            .collect();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let bytes = api.kernel.export_step(&items).unwrap();
        std::fs::write(dir.join(file), bytes).unwrap();
    }

    /// 匯入兩顆方塊的組裝，回傳 (組裝 id, 第一個實例 id, 其 proto_id)。
    /// 結果檔是 out.d123。
    fn import_two_boxes(dir: &Path) -> (String, String, u64) {
        write_step(dir, "asm.step", &[(10.0, 10.0, 10.0, [0.0, 0.0, 0.0]), (20.0, 10.0, 10.0, [30.0, 0.0, 0.0])]);
        let v = run_on(
            dir,
            "p.d123",
            vec![json!({"op": "import_assembly", "path": "asm.step", "as": "asm"})],
            "out.d123",
        )
        .unwrap();
        let asm_id = v["aliases"]["asm"][0].as_str().unwrap().to_owned();
        let info = info_of(dir, "out.d123");
        let node = &info["objects"][0];
        assert_eq!(node["type"], "assembly");
        assert_eq!(node["source_name"], "asm");
        assert_eq!(node["source_path"], "asm.step");
        let inst = &node["instances"][0];
        (asm_id, inst["id"].as_str().unwrap().to_owned(), inst["proto_id"].as_u64().unwrap())
    }

    #[test]
    fn 組裝零件庫全流程_納入_加實例_改名_顏色_隱藏_刪除被引用擋下() {
        let dir = test_dir("assembly-library-flow");
        new_project(&dir);
        let (asm_id, inst_id, proto_id) = import_two_boxes(&dir);

        let ops = vec![
            json!({"op": "add_part_to_library", "assembly_id": asm_id, "proto_id": proto_id,
                   "name": "方塊零件", "as": "part"}),
            json!({"op": "add_instance", "part_id": "$part", "pos": [60, 0, 0], "as": "inst"}),
            json!({"op": "rename_part", "part_id": "$part", "name": "改名零件"}),
            json!({"op": "set_part_color", "part_id": "$part", "color": "#00ff00"}),
            json!({"op": "set_instance_hidden", "assembly_id": asm_id, "instance_id": inst_id,
                   "hidden": true}),
        ];
        let v = run_on(&dir, "out.d123", ops, "out2.d123").unwrap();
        let part_id = v["aliases"]["part"][0].as_str().unwrap().to_owned();
        assert_eq!(v["results"][0]["created"], json!([part_id]), "part_id 進 created");
        let node_id = v["aliases"]["inst"][0].as_str().unwrap().to_owned();

        let info = info_of(&dir, "out2.d123");
        assert_eq!(info["explode_percent"], 0.0);
        let parts = info["part_library"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["part_id"], part_id.as_str());
        assert_eq!(parts[0]["name"], "改名零件");
        assert_eq!(parts[0]["color"], "#00ff00");
        assert!(parts[0]["ref_count"].as_u64().unwrap() >= 2, "組裝實例＋Instance 節點都引用：{parts:?}");
        assert!(info["hole_specs"].as_array().unwrap().is_empty());

        let asm = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == asm_id.as_str()).unwrap();
        let inst = asm["instances"].as_array().unwrap().iter().find(|i| i["id"] == inst_id.as_str()).unwrap();
        assert_eq!(inst["hidden"], true);
        assert_eq!(inst["part_id"], part_id.as_str(), "納入零件庫後組裝實例連結 part_id");
        assert_eq!(inst["holes"], json!([]));

        let node = info["objects"].as_array().unwrap().iter().find(|o| o["id"] == node_id.as_str()).unwrap();
        assert_eq!(node["type"], "instance");
        assert_eq!(node["part_id"], part_id.as_str());
        assert_eq!(node["kind"], part_id.as_str(), "kind 借用保留相容");
        assert_eq!(node["pos"], json!([60.0, 0.0, 0.0]));
        assert_eq!(node["holes"], json!([]));
        assert_eq!(node["explode_dir"], Value::Null);

        // 清除預設顏色（省略 color）
        run_on(&dir, "out2.d123", vec![json!({"op": "set_part_color", "part_id": part_id})], "out3.d123")
            .unwrap();
        assert_eq!(info_of(&dir, "out3.d123")["part_library"][0]["color"], Value::Null);

        // 被引用時 delete_part 被擋下（Op），整批不寫檔
        let err = run_on(&dir, "out3.d123", vec![json!({"op": "delete_part", "part_id": part_id})], "out4.d123")
            .unwrap_err();
        assert_eq!(err.code, Code::Op);
        assert!(err.message.contains("無法刪除"), "{}", err.message);
        assert!(!dir.join("out4.d123").exists());
    }

    #[test]
    fn 一般實體納入零件庫_轉_instance_共用幾何() {
        let dir = test_dir("solid-to-library");
        new_project(&dir);
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10},
                   "pos": [5, 0, 0], "as": "base"}),
            json!({"op": "add_solid_to_library", "id": "$base", "name": "底座零件", "as": "part"}),
            json!({"op": "add_instance", "part_id": "$part", "pos": [60, 0, 0], "as": "inst"}),
        ];
        let v = run_on(&dir, "p.d123", ops, "out.d123").unwrap();
        let base_id = v["aliases"]["base"][0].as_str().unwrap().to_owned();
        let part_id = v["aliases"]["part"][0].as_str().unwrap().to_owned();
        let inst_id = v["aliases"]["inst"][0].as_str().unwrap().to_owned();
        assert_eq!(v["results"][1]["created"], json!([part_id]), "part_id 進 created");
        assert_eq!(v["results"][1]["modified"], json!([base_id]), "原節點就地轉 Instance");

        let info = info_of(&dir, "out.d123");
        let parts = info["part_library"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["name"], "底座零件");
        assert_eq!(parts[0]["source_name"], "底座零件.step");
        assert_eq!(parts[0]["proto_id"], 0);
        assert_eq!(parts[0]["ref_count"], 2);
        let objects = info["objects"].as_array().unwrap();
        let base = objects.iter().find(|o| o["id"] == base_id.as_str()).unwrap();
        assert_eq!(base["type"], "instance", "原實體轉成 Instance");
        assert_eq!(base["part_id"], part_id.as_str());
        assert_eq!(base["pos"], json!([5.0, 0.0, 0.0]), "擺放保留");
        // 兩顆 Instance 體積相同（共用同一幾何）
        assert!((volume_of(&dir, "out.d123", &base_id) - 1000.0).abs() < 1.0);
        assert!((volume_of(&dir, "out.d123", &inst_id) - 1000.0).abs() < 1.0);

        // 改零件預設色後兩顆一起變（info 查 part_library）
        run_on(
            &dir,
            "out.d123",
            vec![json!({"op": "set_part_color", "part_id": part_id, "color": "#00ff00"})],
            "out2.d123",
        )
        .unwrap();
        assert_eq!(info_of(&dir, "out2.d123")["part_library"][0]["color"], "#00ff00");

        // 找不到實體／已轉成 Instance 再納入都失敗且不寫檔
        let err = run_on(
            &dir,
            "out2.d123",
            vec![json!({"op": "add_solid_to_library", "id": "s_nope", "name": "x"})],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert!(!dir.join("bad.d123").exists());
        let err = run_on(
            &dir,
            "out2.d123",
            vec![json!({"op": "add_solid_to_library", "id": base_id, "name": "x"})],
            "bad2.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Op);
        assert!(!dir.join("bad2.d123").exists());
    }

    #[test]
    fn reimport_assembly_保留_hidden_與實例_id() {
        let dir = test_dir("assembly-reimport");
        new_project(&dir);
        let (asm_id, inst_id, _) = import_two_boxes(&dir);
        run_on(
            &dir,
            "out.d123",
            vec![json!({"op": "set_instance_hidden", "assembly_id": asm_id,
                        "instance_id": inst_id, "hidden": true})],
            "hidden.d123",
        )
        .unwrap();
        write_step(&dir, "asm2.step", &[(12.0, 12.0, 12.0, [0.0, 0.0, 0.0])]);
        run_on(
            &dir,
            "hidden.d123",
            vec![json!({"op": "reimport_assembly", "id": asm_id, "path": "asm2.step"})],
            "out2.d123",
        )
        .unwrap();
        let info = info_of(&dir, "out2.d123");
        let node = &info["objects"][0];
        assert_eq!(node["source_name"], "asm2");
        assert_eq!(node["source_path"], "asm2.step");
        assert_eq!(node["instances"][0]["id"], inst_id.as_str(), "同 index+proto 沿用實例 id");
        assert_eq!(node["instances"][0]["hidden"], true, "hidden 保留");
    }

    #[test]
    fn 爆炸百分比_覆寫_恢復預設_snapshot_顯示() {
        let dir = test_dir("assembly-explode");
        new_project(&dir);
        let (asm_id, inst_id, _) = import_two_boxes(&dir);
        let ops = vec![
            json!({"op": "set_explode", "percent": 50}),
            json!({"op": "set_explode_override", "assembly_id": asm_id, "instance_id": inst_id,
                   "dir": [1, 0, 0], "dist": 25}),
        ];
        run_on(&dir, "out.d123", ops, "boom.d123").unwrap();
        let info = info_of(&dir, "boom.d123");
        assert_eq!(info["explode_percent"], 50.0);
        let inst = &info["objects"][0]["instances"][0];
        assert_eq!(inst["explode_dir"], json!([1.0, 0.0, 0.0]));
        assert_eq!(inst["explode_dist"], 25.0);

        // snapshot 用 flatten_display，回傳帶 explode_percent
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let (v, _png) = api.snapshot(&SnapshotArgs { file: "boom.d123".into(), ..Default::default() }).unwrap();
        assert_eq!(v["explode_percent"], 50.0);

        // 恢復預設（dir/dist 都省略）＋百分比可超過 100
        let ops = vec![
            json!({"op": "set_explode_override", "assembly_id": asm_id, "instance_id": inst_id}),
            json!({"op": "set_explode", "percent": 150}),
        ];
        run_on(&dir, "boom.d123", ops, "boom2.d123").unwrap();
        let info = info_of(&dir, "boom2.d123");
        assert_eq!(info["explode_percent"], 150.0, "0.33.5 起可超過 100%");
        assert_eq!(info["objects"][0]["instances"][0]["explode_dir"], Value::Null);
        assert_eq!(info["objects"][0]["instances"][0]["explode_dist"], Value::Null);

        // 失敗路徑：實例不存在 NotFound、零方向 Schema，都不寫檔
        let err = run_on(
            &dir,
            "boom2.d123",
            vec![json!({"op": "set_explode_override", "assembly_id": asm_id,
                        "instance_id": "i_nope", "dist": 10})],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        let err = run_on(
            &dir,
            "boom2.d123",
            vec![json!({"op": "set_explode_override", "assembly_id": asm_id,
                        "instance_id": inst_id, "dir": [0, 0, 0]})],
            "bad2.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Schema);
        assert!(!dir.join("bad.d123").exists() && !dir.join("bad2.d123").exists());
    }

    #[test]
    fn reimport_part_更新全部連結實例幾何() {
        let dir = test_dir("assembly-reimport-part");
        new_project(&dir);
        let (asm_id, _, proto_id) = import_two_boxes(&dir);
        let v = run_on(
            &dir,
            "out.d123",
            vec![
                json!({"op": "add_part_to_library", "assembly_id": asm_id, "proto_id": proto_id,
                       "name": "零件", "as": "part"}),
                json!({"op": "add_instance", "part_id": "$part", "pos": [60, 0, 0], "as": "inst"}),
            ],
            "lib.d123",
        )
        .unwrap();
        let part_id = v["aliases"]["part"][0].as_str().unwrap().to_owned();
        let node_id = v["aliases"]["inst"][0].as_str().unwrap().to_owned();
        let before = volume_of(&dir, "lib.d123", &node_id);

        write_step(&dir, "big.step", &[(20.0, 20.0, 20.0, [0.0, 0.0, 0.0])]);
        run_on(
            &dir,
            "lib.d123",
            vec![json!({"op": "reimport_part", "part_id": part_id, "path": "big.step", "proto_id": 0})],
            "lib2.d123",
        )
        .unwrap();
        let after = volume_of(&dir, "lib2.d123", &node_id);
        assert!(after > before * 1.5, "重新匯入後體積應變大：{before} -> {after}");
        assert_eq!(info_of(&dir, "lib2.d123")["part_library"][0]["source_name"], "big.step");

        // proto_id 超出範圍 NotFound，不寫檔
        let err = run_on(
            &dir,
            "lib2.d123",
            vec![json!({"op": "reimport_part", "part_id": part_id, "path": "big.step", "proto_id": 99})],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert!(!dir.join("bad.d123").exists());
    }

    #[test]
    fn 匯入與存在性失敗不留殘留() {
        let dir = test_dir("assembly-errors");
        new_project(&dir);
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        // import_assembly 只收 STEP，其他副檔名 Usage；整批不寫檔
        let err = run_on(
            &dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box"}),
                json!({"op": "import_assembly", "path": "a.txt"}),
            ],
            "out.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Usage);
        assert_eq!(err.op_index, Some(1));
        assert!(!dir.join("out.d123").exists());

        let (asm_id, _, _) = import_two_boxes(&dir);
        // 組裝不存在 / proto 不存在 / 零件不存在 / 實例不存在：NotFound
        for (i, op) in [
            json!({"op": "add_part_to_library", "assembly_id": "asm_nope", "proto_id": 0, "name": "x"}),
            json!({"op": "add_part_to_library", "assembly_id": asm_id, "proto_id": 99, "name": "x"}),
            json!({"op": "rename_part", "part_id": "part_nope", "name": "x"}),
            json!({"op": "add_instance", "part_id": "part_nope"}),
            json!({"op": "set_instance_hidden", "assembly_id": asm_id, "instance_id": "i_nope",
                   "hidden": true}),
            json!({"op": "reimport_assembly", "id": "asm_nope", "path": "asm.step"}),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("bad{i}.d123");
            let err = run_on(&dir, "out.d123", vec![op], &out).unwrap_err();
            assert_eq!(err.code, Code::NotFound, "第 {i} 個應為 NotFound：{}", err.message);
            assert!(!dir.join(&out).exists());
        }
        // 名稱空白 / 顏色格式：Schema
        let err = run_on(
            &dir,
            "out.d123",
            vec![json!({"op": "add_part_to_library", "assembly_id": asm_id, "proto_id": 0, "name": "  "})],
            "bad-name.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }
}
