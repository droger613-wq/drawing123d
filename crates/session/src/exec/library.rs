//! 零件庫與零件編輯指令執行。
use doc::{Doc, History, SceneNode};
use geom::material::normalize_hex;
use geom::{Geom, Transform};
use glam::DMat4;
use crate::command::*;
use crate::Session;
use crate::edit_state::{PartEditState};

impl Session {
    // 零件編輯完成的交易邊界在 finish_edit 的 arm 內：孔先收集
    // 驗證、失敗留在編輯場景，全部通過才還原原文件並記一筆 Undo。
    pub(crate) fn exec_library(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::AddPartToLibrary { .. }
        ) {
            return self.exec_library_add_part(cmd);
        }
        if matches!(
            cmd,
            Command::AddSolidToLibrary { .. }
        ) {
            return self.exec_library_add_solid(cmd);
        }
        if matches!(
            cmd,
            Command::RenamePart { .. } |
            Command::SetPartColor { .. } |
            Command::DeletePart { .. }
        ) {
            return self.exec_library_part_meta(cmd);
        }
        if matches!(
            cmd,
            Command::AddInstance { .. } |
            Command::ReimportPart { .. }
        ) {
            return self.exec_library_instance(cmd);
        }
        if matches!(
            cmd,
            Command::BeginPartEdit { .. }
        ) {
            return self.exec_library_begin_edit(cmd);
        }
        if matches!(
            cmd,
            Command::SavePartEdit { .. } |
            Command::CancelPartEdit
        ) {
            return self.exec_library_finish_edit(cmd);
        }
        unreachable!("exec_library 只接受分派給它的指令")
    }

    fn exec_library_add_part(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddPartToLibrary {
                assembly_id,
                proto_id,
                name,
            } => {
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                let (has_proto, already) = match self.doc.assembly(&assembly_id) {
                    Some(asm) => (
                        asm.protos.iter().any(|p| p.proto_id == proto_id),
                        self.doc
                            .part_for_proto(&asm.source_hash, proto_id)
                            .is_some(),
                    ),
                    None => return Err("找不到要納入零件庫的組裝".into()),
                };
                if !has_proto {
                    return Err("找不到要納入零件庫的零件原型".into());
                }
                if already {
                    return Err("這個零件已在零件庫中".into());
                }
                let prev = self.doc.to_data();
                let part_id = self
                    .doc
                    .add_part_from_assembly(&assembly_id, proto_id, &name)?;
                let count = self.doc.part_ref_count(&part_id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將「{}」納入零件庫（連結 {count} 個零件）",
                    name.trim()
                ))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn exec_library_add_solid(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddSolidToLibrary {
                solid_id,
                name,
                data,
                hash,
                source_name,
                asm,
            } => {
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                // 匯出的 STEP 必須恰好是一個實體：多個分離實體只取 proto 0
                // 會遺失其餘幾何，擋下且不留殘留
                if asm.proto_count != 1
                    || asm.instances.len() != 1
                    || asm.instances[0].proto_id != 0
                {
                    return Err(
                        "這個實體包含多個分離的實體，無法納入零件庫；請先分開成單一實體".into(),
                    );
                }
                // 幾何以實體局部座標匯出，解析回來的擺放必須是單位矩陣，
                // 否則 Instance 的擺放會和幾何位置對不起來
                let identity = [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ];
                if asm.instances[0]
                    .matrix
                    .iter()
                    .zip(identity)
                    .any(|(v, e)| !v.is_finite() || (v - e).abs() > 1e-9)
                {
                    return Err("實體幾何轉換失敗，無法納入零件庫".into());
                }
                match self.doc.find(&solid_id) {
                    Some(SceneNode::Solid(_)) => {}
                    Some(SceneNode::Group(_)) => {
                        return Err(
                            "只能把單一實體納入零件庫，群組請先解除群組或選取群組內的實體".into(),
                        );
                    }
                    Some(_) => return Err("只能把單一實體納入零件庫".into()),
                    None => return Err("找不到要納入零件庫的實體".into()),
                }
                let prev = self.doc.to_data();
                let (part_id, _created) =
                    self.doc
                        .add_part_from_solid(&solid_id, &name, data, hash, source_name)?;
                let part_name = self
                    .doc
                    .part(&part_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| name.trim().to_owned());
                let count = self.doc.part_ref_count(&part_id);
                self.history.push(&prev);
                self.selection = vec![solid_id];
                self.dirty = true;
                Ok(format!(
                    "已將「{part_name}」納入零件庫（連結 {count} 個零件）"
                ))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn exec_library_part_meta(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::RenamePart { part_id, name } => {
                if self.doc.part(&part_id).is_none() {
                    return Err("找不到零件庫中的這個零件".into());
                }
                if name.trim().is_empty() {
                    return Err("零件名稱不可空白".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.rename_part(&part_id, &name) {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將零件改名為「{}」", name.trim()))
            }
            Command::SetPartColor { part_id, color } => {
                let norm = match color {
                    Some(c) => Some(
                        normalize_hex(&c)
                            .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?,
                    ),
                    None => None,
                };
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let prev = self.doc.to_data();
                if !self.doc.set_part_color(&part_id, norm.clone()) {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(match norm {
                    Some(c) => format!("已設定零件「{part_name}」的預設顏色為 {c}"),
                    None => format!("已清除零件「{part_name}」的預設顏色"),
                })
            }
            Command::DeletePart { part_id } => {
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let count = self.doc.part_ref_count(&part_id);
                if count > 0 {
                    return Err(format!("仍有 {count} 個零件使用這個零件，無法刪除"));
                }
                let prev = self.doc.to_data();
                self.doc
                    .delete_part(&part_id)
                    .map_err(|n| format!("仍有 {n} 個零件使用這個零件，無法刪除"))?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除零件「{part_name}」"))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn exec_library_instance(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddInstance { part_id, t } => {
                // 鏡射產生的物體帶負縮放，只禁止 0（比照 SetTransform）
                if t.s.iter().any(|&v| !v.is_finite() || v.abs() <= 1e-9)
                    || t.p.iter().any(|&v| !v.is_finite())
                    || t.q.iter().any(|&v| !v.is_finite())
                {
                    return Err("變換參數不正確（縮放不可為 0）".into());
                }
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                let prev = self.doc.to_data();
                let Some(id) = self.doc.add_instance(&part_id, t) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!("已加入「{part_name}」零件"))
            }
            Command::ReimportPart {
                part_id,
                data,
                hash,
                name,
                path,
                proto_id,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                if proto_id >= asm.proto_count {
                    return Err("找不到要重新匯入的零件原型".into());
                }
                let Some(part_name) = self.doc.part(&part_id).map(|p| p.name.clone()) else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                // 原型顏色取該原型第一個有色實例（比照 assembly_parts）；拿不到給 None 保留舊預設色
                let color = asm
                    .instances
                    .iter()
                    .find(|i| i.proto_id == proto_id && i.color.is_some())
                    .and_then(|i| i.color.clone());
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .reimport_part(&part_id, data, hash, name, path, proto_id, color)
                {
                    return Err("找不到零件庫中的這個零件".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已重新匯入零件「{part_name}」（全部連結的零件已更新）"
                ))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn exec_library_begin_edit(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::BeginPartEdit { part_id } => {
                let Some(entry) = self.doc.part(&part_id).cloned() else {
                    return Err("找不到零件庫中的這個零件".into());
                };
                // 編輯場景：零件幾何以一般實體打開（原點、單位擺放），
                // 之後智慧縮放／布林／特徵等工具都作用在這顆實體上；
                // 完成時把世界擺放烘進幾何存回，所以移動／縮放都算數。
                let mut edit_doc = Doc::default();
                // 共用孔／螺紋孔在編輯場景也要能用（0.23.1）：種入
                // 原文件的孔規格與共用孔定義（複本、同 id，連結不
                // 斷），零件模板孔放到編輯實體上（id 與模板相同，
                // 存回時以 id 差異判斷新增／刪除／改規格）。各零件
                // 自己的 instance-local 孔不種入——它們不屬於零件
                // 定義，存回時保留、只跟著幾何換座標。取消編輯時
                // 整個編輯場景丟掉，種入的複本不影響原文件。
                edit_doc.hole_specs = self.doc.hole_specs.clone();
                edit_doc.part_library.shared_holes = self.doc.part_library.shared_holes.clone();
                let geom = Geom::Imported {
                    format: "step".into(),
                    data: entry.data.clone(),
                    hash: entry.source_step_hash.clone(),
                    name: Some(entry.source_name.clone()),
                    part: Some(entry.proto_id),
                };
                let solid_id = edit_doc.add_solid(
                    geom,
                    Transform::default(),
                    &entry.name,
                    entry.color.as_deref(),
                );
                if let Some(SceneNode::Solid(sol)) = edit_doc.find_mut(&solid_id) {
                    sol.holes = entry.holes.clone();
                    sol.shared_holes = entry.shared_holes.clone();
                }
                let state = PartEditState {
                    part_id: entry.part_id.clone(),
                    part_name: entry.name.clone(),
                    saved_doc: std::mem::replace(&mut self.doc, edit_doc),
                    saved_history: std::mem::replace(&mut self.history, History::default()),
                    saved_selection: std::mem::replace(&mut self.selection, vec![solid_id]),
                    saved_dirty: std::mem::replace(&mut self.dirty, false),
                    saved_clipboard: std::mem::take(&mut self.clipboard),
                    saved_paste_count: std::mem::replace(&mut self.paste_count, 0),
                };
                let part_name = state.part_name.clone();
                self.part_edit = Some(state);
                Ok(format!(
                    "正在編輯零件「{part_name}」：改完按「完成編輯」存回零件庫，全部零件一起更新"
                ))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn exec_library_finish_edit(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SavePartEdit { data, hash, asm } => {
                let Some(state) = &self.part_edit else {
                    return Err("目前不在零件編輯中".into());
                };
                // 先驗證再還原原文件：失敗留在編輯場景，原文件與條目都不動
                if data.trim().is_empty() || hash.trim().is_empty() {
                    return Err("零件幾何轉換失敗，無法存回零件庫".into());
                }
                if asm.proto_count != 1
                    || asm.instances.len() != 1
                    || asm.instances[0].proto_id != 0
                {
                    return Err(
                        "編輯結果包含多個分離的實體，無法存回零件庫；請先合併成單一實體".into(),
                    );
                }
                let identity = [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ];
                if asm.instances[0]
                    .matrix
                    .iter()
                    .zip(identity)
                    .any(|(v, e)| !v.is_finite() || (v - e).abs() > 1e-9)
                {
                    return Err("零件幾何轉換失敗，無法存回零件庫".into());
                }
                if state.saved_doc.part(&state.part_id).is_none() {
                    return Err("找不到零件庫中的這個零件".into());
                }
                let (new_holes, new_shared, world) = self.part_edit_scene_holes()?;
                let edit_specs = self.doc.hole_specs.clone();
                let edit_shared_defs = self.doc.part_library.shared_holes.clone();
                let (old_holes, old_shared) = state
                    .saved_doc
                    .part(&state.part_id)
                    .map(|e| (e.holes.clone(), e.shared_holes.clone()))
                    .unwrap_or_default();
                let state = self.end_part_edit().expect("part_edit 已確認存在");
                let prev = self.doc.to_data();
                let source_name = format!("{}.step", state.part_name);
                if !self
                    .doc
                    .reimport_part(&state.part_id, data, hash, source_name, None, 0, None)
                {
                    return Err("找不到零件庫中的這個零件".into());
                }
                // 規格／定義合併（新增補入、改過覆寫）＋孔同步回
                // 模板與全部連結零件，與幾何更新同一筆 Undo
                self.doc
                    .merge_part_edit_hole_defs(edit_specs, edit_shared_defs);
                self.doc.apply_part_edit_holes(
                    &state.part_id,
                    &old_holes,
                    &old_shared,
                    &new_holes,
                    &new_shared,
                    world,
                );
                let count = self.doc.part_ref_count(&state.part_id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新零件「{}」（{count} 個零件一起更新）",
                    state.part_name
                ))
            }
            Command::CancelPartEdit => {
                let Some(state) = self.end_part_edit() else {
                    return Err("目前不在零件編輯中".into());
                };
                Ok(format!("已取消編輯零件「{}」，保留原零件", state.part_name))
            }
            _ => unreachable!("exec_library 只接受分派給它的指令"),
        }
    }

    fn part_edit_scene_holes(
        &self,
    ) -> Result<(Vec<doc::HoleFeature>, Vec<doc::SharedHoleFeature>, DMat4), String> {
        // 編輯場景的孔先收出來（0.23.1）：場景實體上的螺孔／
        // 共用孔已挖洞＋種入的規格／定義，完成存回時同步回
        // 零件定義與全部連結零件。多個實體時孔的宿主對不上
        // 存回的單一幾何，先擋下留在編輯場景（UI 本來就擋
        // 多實體完成，這裡是 session 層的保險）。
        fn collect_solids<'a>(nodes: &'a [SceneNode], out: &mut Vec<&'a doc::SolidNode>) {
            for n in nodes {
                match n {
                    SceneNode::Solid(sol) => out.push(sol),
                    SceneNode::Group(g) => collect_solids(&g.children, out),
                    _ => {}
                }
            }
        }
        let mut solids = Vec::new();
        collect_solids(&self.doc.nodes, &mut solids);
        if solids.len() > 1
            && solids
                .iter()
                .any(|sol| !sol.holes.is_empty() || !sol.shared_holes.is_empty())
        {
            return Err("編輯場景有多個實體，孔無法存回零件；請先合併成單一實體".into());
        }
        let (new_holes, new_shared, world) = match solids.as_slice() {
            [sol] => (
                sol.holes.clone(),
                sol.shared_holes.clone(),
                self.doc.world_of(&sol.id).unwrap_or(DMat4::IDENTITY),
            ),
            _ => (Vec::new(), Vec::new(), DMat4::IDENTITY),
        };
        // 孔引用的規格／定義必須在編輯場景的定義清單裡
        // （正常流程一定在；擋下是防呆，免得存回孤兒引用）
        if new_holes
            .iter()
            .any(|h| self.doc.hole_spec(&h.spec_id).is_none())
        {
            return Err("找不到孔規格".into());
        }
        if new_shared
            .iter()
            .any(|h| self.doc.shared_hole(&h.shared_id).is_none())
        {
            return Err("找不到共用孔".into());
        }
        Ok((new_holes, new_shared, world))
    }
}
