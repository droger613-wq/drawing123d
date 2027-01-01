//! 操作共用的檢查：目標存在性、參數鍵名、顏色與名稱格式，
//! 以及經幾何核心驗算後才提交的 `run_checked`。

use crate::{ApiError, Code};
use doc::{AssemblyNode, Doc, HoleSpec, HoleTarget, PartLibraryEntry, SceneNode};
use geom::PrimKind;
use kernel_api::GeometryKernel;
use session::{Command, Session};
use std::collections::BTreeMap;

// 邊界：所有操作共用的前置檢查集中在這裡，錯誤訊息與 hint
// 保持一致；領域專屬規則（孔規格細節等）留在各子模組。
// `run_checked` 先預演幾何再提交，是「失敗不留殘留」與
// 單步 Undo 的保證，新增操作不要繞過它直接 execute。

/// 參數鍵名必須在允許的清單內（給 2D 面用）。
pub fn check_keys(allowed: &[&str], params: &BTreeMap<String, f64>, what: &str) -> Result<(), ApiError> {
    for k in params.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(ApiError::new(Code::Schema, format!("參數 {k} 不屬於 {what}"))
                .with_hint(format!("可用的參數：{}", allowed.join("、"))));
        }
    }
    Ok(())
}

/// 實體的網格與世界矩陣（群組累積變換含在內）：選擇器以世界座標
/// 解析，編號對應實體自身幾何的拓撲（與特徵指令套用的編號一致）。
pub fn solid_mesh_world<K: GeometryKernel>(
    session: &Session,
    kernel: &mut K,
    id: &str,
) -> Result<(geom::DisplayMesh, glam::DMat4), ApiError> {
    require_node(&session.doc, id)?;
    let geom = match session.doc.find(id) {
        Some(SceneNode::Solid(s)) => s.geom.clone(),
        _ => return Err(ApiError::new(Code::Op, format!("物件 {id} 不是實體"))),
    };
    let mesh = kernel.mesh(&geom).map_err(|e| ApiError::new(Code::Kernel, e))?.mesh;
    let world = session.doc.world_of(id).unwrap_or(glam::DMat4::IDENTITY);
    Ok((mesh, world))
}

/// 物件存在即可（任何深度）。
pub fn require_node<'a>(doc: &'a doc::Doc, id: &str) -> Result<&'a SceneNode, ApiError> {
    doc.find(id).ok_or_else(|| not_found(id))
}

pub fn not_found_pub(id: &str) -> ApiError {
    not_found(id)
}

/// 物件必須是最上層物件（`Doc::get` 找得到）。找得到但在群組內，給專門的訊息。
pub fn require_top(doc: &Doc, ids: &[String]) -> Result<(), ApiError> {
    if ids.is_empty() {
        return Err(ApiError::new(Code::Schema, "ids 不能是空的"));
    }
    for id in ids {
        if doc.get(id).is_some() {
            continue;
        }
        if doc.find(id).is_some() {
            return Err(ApiError::new(
                Code::NotFound,
                format!("物件 {id} 在群組內，這個操作只能用在最上層物件"),
            ));
        }
        return Err(not_found(id));
    }
    Ok(())
}

/// 任何深度的物件都可以，找不到就是 `NotFound`。
pub fn require_any(doc: &Doc, id: &str) -> Result<(), ApiError> {
    if doc.find(id).is_some() { Ok(()) } else { Err(not_found(id)) }
}

fn not_found(id: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到物件：{id}")).with_hint("先用 info 查目前的 id")
}

/// 參數名稱必須是該基本形體認得的；打錯的名字直接報錯，不要默默忽略。
pub fn check_param_keys(kind: PrimKind, params: &BTreeMap<String, f64>) -> Result<(), ApiError> {
    let names = kind.param_names();
    for k in params.keys() {
        if !names.contains(&k.as_str()) {
            return Err(ApiError::new(Code::Schema, format!("參數 {k} 不屬於 {kind:?}"))
                .with_hint(format!("可用的參數：{}", names.join("、"))));
        }
    }
    Ok(())
}

/// 經幾何核心驗算後才提交；核心做不出來時文件完全不變。
/// 預演失敗歸為 `Op`，核心失敗歸為 `Kernel`。
pub fn run_checked<K: GeometryKernel>(session: &mut Session, kernel: &mut K, cmd: Command) -> Result<String, ApiError> {
    let geoms = session.preview_geoms_for(&cmd).map_err(|e| ApiError::new(Code::Op, e))?;
    for g in &geoms {
        kernel_api::verified_mesh(kernel, g).map_err(|e| ApiError::new(Code::Kernel, e))?;
    }
    let msg = session.execute(cmd).map_err(|e| ApiError::new(Code::Op, e))?;
    let lost = session.refresh_faces(kernel);
    Ok(if lost.is_empty() { msg } else { format!("{msg}（草圖「{}」對不上實體的面，不再跟著更新）", lost.join("」、「")) })
}

/// 顏色格式 `#rrggbb`（與 `set_color` 相同）。
pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// 名稱不可空白；回傳去除頭尾空白的名稱。
pub fn check_name(name: &str, what: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::new(Code::Schema, format!("{what}名稱不能是空的")));
    }
    Ok(name.to_owned())
}

/// 組裝節點必須存在（任何深度，含群組內）。
pub fn require_assembly<'a>(doc: &'a Doc, id: &str) -> Result<&'a AssemblyNode, ApiError> {
    doc.assembly(id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到組裝：{id}"))
            .with_hint("先用 info 查組裝節點的 id（type 為 assembly）")
    })
}

/// 零件庫零件必須存在。
pub fn require_part<'a>(doc: &'a Doc, part_id: &str) -> Result<&'a PartLibraryEntry, ApiError> {
    doc.part(part_id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到零件庫零件：{part_id}"))
            .with_hint("先用 info 查 part_library 的 part_id")
    })
}

/// 孔規格必須存在。
pub fn require_spec<'a>(doc: &'a Doc, spec_id: &str) -> Result<&'a HoleSpec, ApiError> {
    doc.hole_spec(spec_id).ok_or_else(|| {
        ApiError::new(Code::NotFound, format!("找不到孔規格：{spec_id}"))
            .with_hint("先用 info 查 hole_specs 的 id")
    })
}

/// 孔／爆炸覆寫的目標 Instance 必須存在：`assembly_id` 有值時指該組裝內的
/// 實例，沒給時 `instance_id` 是 Instance 節點（任何深度）。
pub fn require_instance_target(
    doc: &Doc,
    assembly_id: Option<&str>,
    instance_id: &str,
) -> Result<(), ApiError> {
    match assembly_id {
        Some(aid) => {
            let asm = require_assembly(doc, aid)?;
            if asm.instances.iter().any(|i| i.id == instance_id) {
                Ok(())
            } else {
                Err(ApiError::new(
                    Code::NotFound,
                    format!("組裝 {aid} 裡找不到實例：{instance_id}"),
                )
                .with_hint("先用 info 查組裝節點的 instances id"))
            }
        }
        None => match doc.find(instance_id) {
            Some(SceneNode::Instance(_)) => Ok(()),
            Some(_) => Err(ApiError::new(
                Code::NotFound,
                format!("物件 {instance_id} 不是 Instance 節點"),
            )
            .with_hint("組裝內的實例要同時給 assembly_id；Instance 節點的 id 用 info 查")),
            None => Err(not_found(instance_id)),
        },
    }
}

/// 解析螺孔宿主：`solid_id`（一般實體）與 `instance_id`（Instance
/// 節點，組裝實例再加 `assembly_id`）恰好給一個（比照共用孔）。
pub fn require_hole_target(
    doc: &Doc,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
) -> Result<HoleTarget, ApiError> {
    match (solid_id, instance_id) {
        (Some(id), None) => match doc.find(id) {
            Some(SceneNode::Solid(_)) => Ok(HoleTarget::Solid(id.to_owned())),
            Some(_) => Err(ApiError::new(
                Code::NotFound,
                format!("物件 {id} 不是一般實體，無法打螺孔"),
            )
            .with_hint("Instance 請改給 instance_id（組裝實例再加 assembly_id）")),
            None => Err(not_found(id)),
        },
        (None, Some(id)) => {
            require_instance_target(doc, assembly_id, id)?;
            Ok(HoleTarget::Instance {
                assembly_id: assembly_id.map(str::to_owned),
                instance_id: id.to_owned(),
            })
        }
        _ => Err(ApiError::new(
            Code::Schema,
            "宿主必須恰好給 solid_id（一般實體）或 instance_id（Instance）其中一個",
        )),
    }
}

/// 目標宿主上的這顆孔必須存在（先驗目標，再驗孔）。
pub fn require_hole(
    doc: &Doc,
    solid_id: Option<&str>,
    assembly_id: Option<&str>,
    instance_id: Option<&str>,
    hole_id: &str,
) -> Result<HoleTarget, ApiError> {
    let target = require_hole_target(doc, solid_id, assembly_id, instance_id)?;
    let holes = doc.holes_for_target(&target).unwrap_or_default();
    if holes.iter().any(|h| h.id == hole_id) {
        Ok(target)
    } else {
        Err(ApiError::new(Code::NotFound, format!("找不到這顆孔：{hole_id}"))
            .with_hint("先用 info 查該宿主的 holes id"))
    }
}
