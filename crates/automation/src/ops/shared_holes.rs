//! 共用孔（草圖外型）操作：`capture_shared_hole`、`rename_shared_hole`、
//! `delete_shared_hole`、`apply_shared_hole`、`delete_shared_hole_use`、
//! `update_shared_hole`。
//!
//! 共用孔定義存在零件庫（`info` 的 `shared_holes`），存的是平面草圖
//! 外型（圖元＋約束），不是圓孔參數：先在實體上以草圖擠出差集挖好孔，
//! `capture_shared_hole` 擷取最近一次差集擠出的 profile 進零件庫，
//! 原孔改記為連結的已挖洞；也可以對一張草圖擷取（不產生已挖洞）。
//! `apply_shared_hole` 用外型在別的實體／Instance 面上挖洞，深度每次
//! 選貫穿（省略 `depth`）或盲孔。`update_shared_hole` 換外型後全部
//! 已挖洞一起重挖（CLI 換圖元會清除約束，約束編輯走 GUI 草圖編輯器）。
//!
//! 宿主指定：`solid_id`（一般實體）或 `instance_id`（Instance 節點，
//! 組裝實例再加 `assembly_id`）二選一。位置／方向／面內基準都是宿主
//! 局部座標（Instance 是原型座標），草圖原點對到 `position`、
//! `direction` 是打孔面外法線、`x_dir` 是草圖 +X 的面內方向（省略
//! 時自動取垂直於法線的基準軸）。切削在 flatten 時現組擠出刀具，
//! 所以擷取／應用／編輯／刪洞走 `run_checked` 先驗算幾何，失敗不留殘留。

use super::{check_name, require_any, run_checked, to_entities, EntitySpec};
use crate::{ApiError, Code, Kernel};
use doc::{Doc, SceneNode, SharedHoleTarget};
use session::{Command, Session};

/// 共用孔定義必須存在。
pub fn require_shared_hole<'a>(doc: &'a Doc, shared_id: &str) -> Result<&'a doc::SharedHole, ApiError> {
    doc.shared_hole(shared_id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到共用孔：{shared_id}"))
            .with_hint("先用 info 查 shared_holes 的 id")
    })
}

/// 解析宿主：`solid_id` 與 `instance_id` 恰好給一個。
fn resolve_target(
    doc: &Doc,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
) -> Result<SharedHoleTarget, ApiError> {
    match (solid_id, instance_id) {
        (Some(id), None) => match doc.find(id) {
            Some(SceneNode::Solid(_)) => Ok(SharedHoleTarget::Solid(id.to_owned())),
            Some(_) => Err(ApiError::new(
                Code::NotFound,
                format!("物件 {id} 不是一般實體，無法挖共用孔"),
            )
            .with_hint("Instance 請改給 instance_id（組裝實例再加 assembly_id）")),
            None => Err(ApiError::new(Code::NotFound, format!("找不到物件：{id}"))
                .with_hint("先用 info 查目前的 id")),
        },
        (None, Some(id)) => {
            let target = SharedHoleTarget::Instance {
                assembly_id: assembly_id.map(str::to_owned),
                instance_id: id.to_owned(),
            };
            if doc.shared_holes_for(&target).is_some() {
                Ok(target)
            } else {
                Err(ApiError::new(Code::NotFound, format!("找不到 Instance：{id}"))
                    .with_hint("組裝內的實例要同時給 assembly_id；Instance 節點的 id 用 info 查"))
            }
        }
        _ => Err(ApiError::new(
            Code::Schema,
            "宿主必須恰好給 solid_id（一般實體）或 instance_id（Instance）其中一個",
        )),
    }
}

/// 擷取共用孔：`node_id` 是已挖孔的一般實體或一張草圖；
/// 新共用孔 id（與原孔已挖洞 id）出現在 created，可用 `as` 綁定。
pub fn capture_shared_hole(
    session: &mut Session,
    kernel: &mut Kernel,
    node_id: &str,
    name: &str,
) -> Result<String, ApiError> {
    require_any(&session.doc, node_id)?;
    let name = check_name(name, "共用孔")?;
    run_checked(
        session,
        kernel,
        Command::CaptureSharedHole { node_id: node_id.to_owned(), name },
    )
}

pub fn rename_shared_hole(session: &mut Session, shared_id: &str, name: &str) -> Result<String, ApiError> {
    require_shared_hole(&session.doc, shared_id)?;
    let name = check_name(name, "共用孔")?;
    session
        .execute(Command::RenameSharedHole { shared_id: shared_id.to_owned(), name })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 刪除共用孔定義；仍被已挖洞引用時 session 擋下並回報引用數。
pub fn delete_shared_hole(session: &mut Session, shared_id: &str) -> Result<String, ApiError> {
    require_shared_hole(&session.doc, shared_id)?;
    session
        .execute(Command::DeleteSharedHole { shared_id: shared_id.to_owned() })
        .map_err(|e| ApiError::new(Code::Op, e))
}

/// 用共用孔外型挖洞；新已挖洞 id 出現在 created，可用 `as` 綁定。
/// 不驗證位置是否打在實體上（同 session 語義），但切削幾何會先驗算。
#[allow(clippy::too_many_arguments)]
pub fn apply_shared_hole(
    session: &mut Session,
    kernel: &mut Kernel,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    shared_id: &str,
    position: [f64; 3],
    direction: [f64; 3],
    x_dir: Option<[f64; 3]>,
    depth: Option<f64>,
) -> Result<String, ApiError> {
    require_shared_hole(&session.doc, shared_id)?;
    let target = resolve_target(&session.doc, solid_id, assembly_id, instance_id)?;
    if position.iter().any(|v| !v.is_finite()) {
        return Err(ApiError::new(Code::Schema, "孔位置 position 必須是有限數值（宿主局部座標，mm）"));
    }
    if direction.iter().any(|v| !v.is_finite()) || direction == [0.0; 3] {
        return Err(ApiError::new(
            Code::Schema,
            "孔方向 direction 必須是非零的有限向量（打孔面外法線，宿主局部座標）",
        ));
    }
    if x_dir.is_some_and(|x| x.iter().any(|v| !v.is_finite()) || x == [0.0; 3]) {
        return Err(ApiError::new(
            Code::Schema,
            "面內基準 x_dir 必須是非零的有限向量（草圖 +X 方向）；省略表示自動取基準軸",
        ));
    }
    if depth.is_some_and(|d| !d.is_finite() || d <= 0.0) {
        return Err(ApiError::new(Code::Schema, "孔深 depth 必須是大於 0 的有限數值（mm）；省略表示貫穿"));
    }
    run_checked(
        session,
        kernel,
        Command::ApplySharedHole {
            target,
            shared_id: shared_id.to_owned(),
            position,
            direction,
            // 省略時給零向量，doc 會自動取垂直於法線的基準軸
            x_dir: x_dir.unwrap_or([0.0; 3]),
            depth,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn delete_shared_hole_use(
    session: &mut Session,
    kernel: &mut Kernel,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    hole_id: &str,
) -> Result<String, ApiError> {
    let target = resolve_target(&session.doc, solid_id, assembly_id, instance_id)?;
    let holes = session.doc.shared_holes_for(&target).unwrap_or_default();
    if !holes.iter().any(|h| h.id == hole_id) {
        return Err(ApiError::new(Code::NotFound, format!("找不到這個共用孔已挖洞：{hole_id}"))
            .with_hint("先用 info 查該宿主的 shared_holes id"));
    }
    run_checked(
        session,
        kernel,
        Command::DeleteSharedHoleUse { target, hole_id: hole_id.to_owned() },
    )
}

/// 換共用孔草圖外型（整份圖元取代、約束清除）；全部已挖洞一起重挖。
/// 圖元座標以共用孔原點為基準（擷取時區域選取點已正規化為原點）。
pub fn update_shared_hole(
    session: &mut Session,
    kernel: &mut Kernel,
    shared_id: &str,
    entities: &[EntitySpec],
) -> Result<String, ApiError> {
    require_shared_hole(&session.doc, shared_id)?;
    if entities.is_empty() {
        return Err(ApiError::new(Code::Schema, "共用孔草圖 entities 不可空"));
    }
    run_checked(
        session,
        kernel,
        Command::UpdateSharedHole {
            shared_id: shared_id.to_owned(),
            entities: to_entities(entities),
            constraints: Vec::new(),
        },
    )
}

#[cfg(test)]
mod tests {
    use crate::args::{InfoArgs, QueryArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::{json, Value};
    use std::path::Path;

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
        let v = api.query(&QueryArgs { file: file.into(), ..Default::default() }).unwrap();
        v["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .and_then(|o| o["volume"].as_f64())
            .expect("應有該實體的體積")
    }

    #[test]
    fn 共用孔全流程_擷取_應用_改外型重挖_刪除擋下() {
        let dir = test_dir("shared-holes-flow");
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        // 兩顆方塊；第一顆以矩形草圖擠出差集挖盲孔（深 6）
        let rect = json!([
            {"type": "line", "a": [-4, -2], "b": [4, -2]},
            {"type": "line", "a": [4, -2], "b": [4, 2]},
            {"type": "line", "a": [4, 2], "b": [-4, 2]},
            {"type": "line", "a": [-4, 2], "b": [-4, -2]}
        ]);
        let v = run_on(
            &dir,
            "p.d123",
            vec![
                json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 10}, "as": "a"}),
                json!({"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 10},
                       "pos": [30, 0, 0], "as": "b"}),
                json!({"op": "add_sketch", "entities": rect, "pos": [0, 0, 10], "host": "$a", "as": "sk"}),
                json!({"op": "extrude", "sketch": "$sk", "dist": -6, "mode": "cut", "point": [0, 0], "as": "cut"}),
            ],
            "cut.d123",
        )
        .unwrap();
        let cut_id = v["aliases"]["cut"][0].as_str().unwrap().to_owned();
        let b_id = v["aliases"]["b"][0].as_str().unwrap().to_owned();
        let vol_cut = volume_of(&dir, "cut.d123", &cut_id);
        assert!((vol_cut - (4000.0 - 8.0 * 4.0 * 6.0)).abs() < 1.0, "矩形盲孔體積 {vol_cut}");

        // 擷取共用孔：原孔連結（created 含共用孔 id 與已挖洞 id），體積不變
        let v = run_on(
            &dir,
            "cut.d123",
            vec![json!({"op": "capture_shared_hole", "node_id": cut_id, "name": "矩形孔", "as": "shared"})],
            "captured.d123",
        )
        .unwrap();
        assert_eq!(v["results"][0]["created"].as_array().unwrap().len(), 2);
        let shared_id = info_of(&dir, "captured.d123")["shared_holes"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let info = info_of(&dir, "captured.d123");
        assert_eq!(info["shared_holes"][0]["name"], "矩形孔");
        assert_eq!(info["shared_holes"][0]["ref_count"], 1);
        assert_eq!(info["shared_holes"][0]["entities"].as_array().unwrap().len(), 4);
        assert!((volume_of(&dir, "captured.d123", &cut_id) - vol_cut).abs() < 1.0);

        // 應用到第二顆方塊（盲孔深 5，宿主局部座標頂面 z=10）
        let v = run_on(
            &dir,
            "captured.d123",
            vec![json!({"op": "apply_shared_hole", "solid_id": b_id, "shared_id": shared_id,
                        "position": [0, 0, 10], "direction": [0, 0, 1], "depth": 5, "as": "hole"})],
            "applied.d123",
        )
        .unwrap();
        let hole_id = v["aliases"]["hole"][0].as_str().unwrap().to_owned();
        let vol_b = volume_of(&dir, "applied.d123", &b_id);
        assert!((vol_b - (4000.0 - 8.0 * 4.0 * 5.0)).abs() < 1.0, "應用盲孔體積 {vol_b}");
        assert_eq!(info_of(&dir, "applied.d123")["shared_holes"][0]["ref_count"], 2);

        // 改外型為圓 r=3：兩顆已挖洞一起重挖
        run_on(
            &dir,
            "applied.d123",
            vec![json!({"op": "update_shared_hole", "shared_id": shared_id,
                        "entities": [{"type": "circle", "c": [0, 0], "r": 3}]})],
            "edited.d123",
        )
        .unwrap();
        let vol_a2 = volume_of(&dir, "edited.d123", &cut_id);
        let expect_a = 4000.0 - std::f64::consts::PI * 9.0 * 6.0;
        assert!((vol_a2 - expect_a).abs() < 2.0, "重挖後原孔體積 {vol_a2} vs {expect_a}");
        let vol_b2 = volume_of(&dir, "edited.d123", &b_id);
        let expect_b = 4000.0 - std::f64::consts::PI * 9.0 * 5.0;
        assert!((vol_b2 - expect_b).abs() < 2.0, "重挖後應用孔體積 {vol_b2} vs {expect_b}");

        // 被引用時刪除被擋（Op），不寫檔
        let err = run_on(
            &dir,
            "edited.d123",
            vec![json!({"op": "delete_shared_hole", "shared_id": shared_id})],
            "bad.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Op);
        assert!(err.message.contains("無法刪除"), "{}", err.message);
        assert!(!dir.join("bad.d123").exists());

        // 刪掉應用洞 + 改名；宿主二選一錯誤是 Schema
        run_on(
            &dir,
            "edited.d123",
            vec![
                json!({"op": "delete_shared_hole_use", "solid_id": b_id, "hole_id": hole_id}),
                json!({"op": "rename_shared_hole", "shared_id": shared_id, "name": "圓孔"}),
            ],
            "renamed.d123",
        )
        .unwrap();
        assert_eq!(info_of(&dir, "renamed.d123")["shared_holes"][0]["name"], "圓孔");
        assert_eq!(info_of(&dir, "renamed.d123")["shared_holes"][0]["ref_count"], 1);
        let err = run_on(
            &dir,
            "renamed.d123",
            vec![json!({"op": "apply_shared_hole", "shared_id": shared_id,
                        "position": [0, 0, 10], "direction": [0, 0, 1]})],
            "bad2.d123",
        )
        .unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }
}
