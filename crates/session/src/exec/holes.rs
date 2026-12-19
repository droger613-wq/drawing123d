//! 孔規格、孔與共用孔指令執行。
use doc::{Doc, History, HoleDepth, SceneNode};
use geom::Transform;
use crate::command::*;
use crate::Session;
use super::helpers::{thread_notice_suffix};
use crate::edit_state::{SharedHoleEditState};

impl Session {
    // 規格／孔／共用孔按 arm 分組；編輯場景守門集中在 execute，
    // 這裡不重複檢查，history.push 與 dirty 由各 arm 自行負責。
    pub(crate) fn exec_holes(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::AddHoleSpec { .. }
        ) {
            return self.exec_hole_add_spec(cmd);
        }
        if matches!(
            cmd,
            Command::UpdateHoleSpec { .. }
        ) {
            return self.exec_hole_update_spec(cmd);
        }
        if matches!(
            cmd,
            Command::DeleteHoleSpec { .. } |
            Command::AddHole { .. }
        ) {
            return self.exec_hole_delete_spec_add(cmd);
        }
        if matches!(
            cmd,
            Command::DeleteHole { .. } |
            Command::SetHoleSpec { .. }
        ) {
            return self.exec_hole_delete_set_spec(cmd);
        }
        if matches!(
            cmd,
            Command::ReplaceHoleSpec { .. }
        ) {
            return self.exec_hole_replace_spec(cmd);
        }
        if matches!(
            cmd,
            Command::CaptureSharedHole { .. } |
            Command::RenameSharedHole { .. } |
            Command::DeleteSharedHole { .. }
        ) {
            return self.exec_shared_hole_capture(cmd);
        }
        if matches!(
            cmd,
            Command::ApplySharedHole { .. } |
            Command::DeleteSharedHoleUse { .. } |
            Command::UpdateSharedHole { .. }
        ) {
            return self.exec_shared_hole_apply(cmd);
        }
        if matches!(
            cmd,
            Command::BeginSharedHoleEdit { .. } |
            Command::SaveSharedHoleEdit |
            Command::CancelSharedHoleEdit
        ) {
            return self.exec_shared_hole_edit(cmd);
        }
        unreachable!("exec_holes 只接受分派給它的指令")
    }

    fn exec_hole_add_spec(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddHoleSpec {
                name,
                diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile,
                left_hand,
            } => {
                // 先用暫時規格驗證，失敗不壓歷程、不留殘留
                let probe = doc::HoleSpec {
                    id: String::new(),
                    name: name.clone(),
                    diameter,
                    thread: thread.clone(),
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                };
                probe.validate()?;
                let notice = thread_notice_suffix(&probe, depth);
                let prev = self.doc.to_data();
                self.doc.add_hole_spec_full(
                    name.clone(),
                    diameter,
                    thread,
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已新增孔規格「{}」{notice}", name.trim()))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_hole_update_spec(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::UpdateHoleSpec {
                spec_id,
                name,
                diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile,
                left_hand,
            } => {
                if self.doc.hole_spec(&spec_id).is_none() {
                    return Err("找不到孔規格".into());
                }
                let probe = doc::HoleSpec {
                    id: spec_id.clone(),
                    name: name.clone(),
                    diameter,
                    thread: thread.clone(),
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                };
                probe.validate()?;
                let notice = thread_notice_suffix(&probe, depth);
                let count = self.doc.hole_spec_ref_count(&spec_id);
                let prev = self.doc.to_data();
                self.doc.update_hole_spec_full(
                    &spec_id,
                    name.clone(),
                    diameter,
                    thread,
                    pitch,
                    depth,
                    countersink,
                    max_turns,
                    profile,
                    left_hand,
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新孔規格「{}」（{count} 顆孔一起更新）{notice}",
                    name.trim()
                ))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_hole_delete_spec_add(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::DeleteHoleSpec { spec_id } => {
                let Some(spec_name) = self.doc.hole_spec(&spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                let count = self.doc.hole_spec_ref_count(&spec_id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 顆孔使用這個規格，無法刪除；請先批次改指到其他規格"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc.delete_hole_spec(&spec_id).map_err(|n| {
                    format!("仍有 {n} 顆孔使用這個規格，無法刪除；請先批次改指到其他規格")
                })?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除孔規格「{spec_name}」"))
            }
            Command::AddHole {
                target,
                position,
                direction,
                spec_id,
                depth_override,
            } => {
                let Some(spec) = self.doc.hole_spec(&spec_id).cloned() else {
                    return Err("找不到孔規格".into());
                };
                let spec_name = spec.name.clone();
                let effective_depth = match depth_override {
                    Some(d) => d.to_option(),
                    None => spec.depth,
                };
                let notice = thread_notice_suffix(&spec, effective_depth);
                if self.doc.holes_for_target(&target).is_none() {
                    return Err("找不到要打孔的實體或零件".into());
                }
                if position.iter().any(|v| !v.is_finite())
                    || direction.iter().any(|v| !v.is_finite())
                    || direction == [0.0; 3]
                    || depth_override.is_some_and(
                        |d| matches!(d, HoleDepth::Blind(v) if !v.is_finite() || v <= 0.0),
                    )
                {
                    return Err("孔的位置、方向或深度不正確".into());
                }
                let prev = self.doc.to_data();
                self.doc
                    .add_hole_target(&target, position, direction, &spec_id, depth_override)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已打孔（{spec_name}）{notice}"))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_hole_delete_set_spec(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::DeleteHole { target, hole_id } => {
                let Some(holes) = self.doc.holes_for_target(&target) else {
                    return Err("找不到要打孔的實體或零件".into());
                };
                if !holes.iter().any(|h| h.id == hole_id) {
                    return Err("找不到這顆孔".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.delete_hole_target(&target, &hole_id) {
                    return Err("找不到這顆孔".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除孔".into())
            }
            Command::SetHoleSpec {
                target,
                hole_id,
                spec_id,
            } => {
                let Some(spec_name) = self.doc.hole_spec(&spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                let Some(holes) = self.doc.holes_for_target(&target) else {
                    return Err("找不到要打孔的實體或零件".into());
                };
                let Some(hole) = holes.iter().find(|h| h.id == hole_id) else {
                    return Err("找不到這顆孔".into());
                };
                if hole.spec_id == spec_id {
                    // 沒改變就不記歷程
                    return Ok(format!("這顆孔已是「{spec_name}」"));
                }
                let prev = self.doc.to_data();
                self.doc.set_hole_spec_target(&target, &hole_id, &spec_id)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將這顆孔改為「{spec_name}」"))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_hole_replace_spec(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ReplaceHoleSpec {
                from_spec_id,
                to_spec_id,
                scope,
            } => {
                let Some(from_name) = self.doc.hole_spec(&from_spec_id).map(|s| s.name.clone())
                else {
                    return Err("找不到孔規格".into());
                };
                let Some(to_name) = self.doc.hole_spec(&to_spec_id).map(|s| s.name.clone()) else {
                    return Err("找不到孔規格".into());
                };
                if from_spec_id == to_spec_id {
                    return Err("批次更換前後規格相同".into());
                }
                let target = scope.target();
                if let Some(target) = &target
                    && self.doc.holes_for_target(target).is_none()
                {
                    return Err("找不到要打孔的實體或零件".into());
                }
                // 先算會改幾顆，0 顆時不壓歷程
                let count = match &target {
                    None => self.doc.hole_spec_ref_count(&from_spec_id),
                    Some(target) => self
                        .doc
                        .holes_for_target(target)
                        .map(|holes| holes.iter().filter(|h| h.spec_id == from_spec_id).count())
                        .unwrap_or(0),
                };
                if count == 0 {
                    return Err("沒有可批次更換的孔".into());
                }
                let prev = self.doc.to_data();
                let changed = self.doc.replace_hole_spec_target(
                    &from_spec_id,
                    &to_spec_id,
                    target.as_ref(),
                )?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將 {changed} 顆孔由「{from_name}」改為「{to_name}」"
                ))
            }

            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_shared_hole_capture(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::CaptureSharedHole { node_id, name } => {
                if name.trim().is_empty() {
                    return Err("共用孔名稱不可空白".into());
                }
                // 先在副本上試擷取，失敗不壓歷程、不留殘留
                let mut next_doc = self.doc.clone();
                let is_sketch = matches!(next_doc.find(&node_id), Some(SceneNode::Sketch(_)));
                if is_sketch {
                    next_doc.add_shared_hole_from_sketch(&node_id, &name)?;
                } else {
                    next_doc.capture_shared_hole(&node_id, &name)?;
                }
                let prev = self.doc.to_data();
                self.doc = next_doc;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已將「{}」納入零件庫共用孔{}",
                    name.trim(),
                    if is_sketch {
                        ""
                    } else {
                        "（原孔已連結，改草圖一起重挖）"
                    }
                ))
            }
            Command::RenameSharedHole { shared_id, name } => {
                if self.doc.shared_hole(&shared_id).is_none() {
                    return Err("找不到共用孔".into());
                }
                if name.trim().is_empty() {
                    return Err("共用孔名稱不可空白".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.rename_shared_hole(&shared_id, &name) {
                    return Err("找不到共用孔".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已將共用孔改名為「{}」", name.trim()))
            }
            Command::DeleteSharedHole { shared_id } => {
                let Some(shared_name) = self.doc.shared_hole(&shared_id).map(|h| h.name.clone())
                else {
                    return Err("找不到共用孔".into());
                };
                let count = self.doc.shared_hole_ref_count(&shared_id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 個已挖洞使用這個共用孔，無法刪除；請先刪除那些洞"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc.delete_shared_hole(&shared_id).map_err(|n| {
                    format!("仍有 {n} 個已挖洞使用這個共用孔，無法刪除；請先刪除那些洞")
                })?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除共用孔「{shared_name}」"))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_shared_hole_apply(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ApplySharedHole {
                target,
                shared_id,
                position,
                direction,
                x_dir,
                depth,
            } => {
                let Some(shared_name) = self.doc.shared_hole(&shared_id).map(|h| h.name.clone())
                else {
                    return Err("找不到共用孔".into());
                };
                if self.doc.shared_holes_for(&target).is_none() {
                    return Err("找不到要挖共用孔的實體或零件".into());
                }
                if position.iter().any(|v| !v.is_finite())
                    || direction.iter().any(|v| !v.is_finite())
                    || direction == [0.0; 3]
                    || x_dir.iter().any(|v| !v.is_finite())
                    || depth.is_some_and(|d| !d.is_finite() || d <= 0.0)
                {
                    return Err("共用孔的位置、方向或深度不正確".into());
                }
                let prev = self.doc.to_data();
                self.doc
                    .add_shared_hole_use(&target, &shared_id, position, direction, x_dir, depth)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已挖共用孔「{shared_name}」"))
            }
            Command::DeleteSharedHoleUse { target, hole_id } => {
                let Some(holes) = self.doc.shared_holes_for(&target) else {
                    return Err("找不到要挖共用孔的實體或零件".into());
                };
                if !holes.iter().any(|h| h.id == hole_id) {
                    return Err("找不到這個共用孔已挖洞".into());
                }
                let prev = self.doc.to_data();
                if !self.doc.delete_shared_hole_use(&target, &hole_id) {
                    return Err("找不到這個共用孔已挖洞".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已刪除共用孔已挖洞".into())
            }
            Command::UpdateSharedHole {
                shared_id,
                entities,
                constraints,
            } => {
                let Some(old) = self.doc.shared_hole(&shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                let probe = doc::SharedHole {
                    entities: entities.clone(),
                    constraints: constraints.clone(),
                    ..old
                };
                probe.validate()?;
                let count = self.doc.shared_hole_ref_count(&shared_id);
                let prev = self.doc.to_data();
                self.doc
                    .update_shared_hole(&shared_id, entities, constraints)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新共用孔「{}」（{count} 個已挖洞一起重挖）",
                    probe.name
                ))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }

    fn exec_shared_hole_edit(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::BeginSharedHoleEdit { shared_id } => {
                let Some(def) = self.doc.shared_hole(&shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                // 編輯場景：一張草圖（原點、圖元＋約束複本），草圖編輯器照常可用
                let mut edit_doc = Doc::default();
                let sketch_id = edit_doc.add_sketch(
                    Transform::default(),
                    None,
                    Some(&def.name),
                    def.entities.clone(),
                );
                if let Some(SceneNode::Sketch(sk)) = edit_doc.find_mut(&sketch_id) {
                    sk.constraints = def.constraints.clone();
                }
                let state = SharedHoleEditState {
                    shared_id: def.id.clone(),
                    shared_name: def.name.clone(),
                    sketch_id: sketch_id.clone(),
                    saved_doc: std::mem::replace(&mut self.doc, edit_doc),
                    saved_history: std::mem::replace(&mut self.history, History::default()),
                    saved_selection: std::mem::replace(&mut self.selection, vec![sketch_id]),
                    saved_dirty: std::mem::replace(&mut self.dirty, false),
                    saved_clipboard: std::mem::take(&mut self.clipboard),
                    saved_paste_count: std::mem::replace(&mut self.paste_count, 0),
                };
                let shared_name = state.shared_name.clone();
                self.shared_hole_edit = Some(state);
                Ok(format!(
                    "正在編輯共用孔「{shared_name}」草圖：改完按「完成編輯」存回零件庫，全部已挖洞一起重挖"
                ))
            }
            Command::SaveSharedHoleEdit => {
                let Some(state) = &self.shared_hole_edit else {
                    return Err("目前不在共用孔草圖編輯中".into());
                };
                // 先讀編輯場景的草圖並驗證，失敗留在編輯場景、原文件不動
                let (entities, constraints) = match self.doc.find(&state.sketch_id) {
                    Some(SceneNode::Sketch(sk)) => (sk.entities.clone(), sk.constraints.clone()),
                    _ => return Err("編輯場景裡找不到共用孔草圖，無法存回；請取消編輯".into()),
                };
                let Some(old) = state.saved_doc.shared_hole(&state.shared_id).cloned() else {
                    return Err("找不到共用孔".into());
                };
                let probe = doc::SharedHole {
                    entities: entities.clone(),
                    constraints: constraints.clone(),
                    ..old
                };
                probe.validate()?;
                let count = state.saved_doc.shared_hole_ref_count(&state.shared_id);
                let state = self
                    .end_shared_hole_edit()
                    .expect("shared_hole_edit 已確認存在");
                let prev = self.doc.to_data();
                self.doc
                    .update_shared_hole(&state.shared_id, entities, constraints)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!(
                    "已更新共用孔「{}」（{count} 個已挖洞一起重挖）",
                    state.shared_name
                ))
            }
            Command::CancelSharedHoleEdit => {
                let Some(state) = self.end_shared_hole_edit() else {
                    return Err("目前不在共用孔草圖編輯中".into());
                };
                Ok(format!(
                    "已取消編輯共用孔「{}」草圖，保留原外型",
                    state.shared_name
                ))
            }
            _ => unreachable!("exec_holes 只接受分派給它的指令"),
        }
    }
}
