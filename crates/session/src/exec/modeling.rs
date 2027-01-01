//! 變換、對齊、材質與物件樹指令執行。
use doc::{SceneNode, snap_face_to_face};
use geom::align::align_deltas;
use geom::material::normalize_hex;
use geom::{BBox, MaterialSpec};
use crate::command::*;
use crate::Session;
use super::helpers::{node_has_explodable};

/// 智慧縮放共用的輸入檢查（局部軸、世界軸兩種指令）。
fn check_resize(factor: geom::Vec3, offset: geom::Vec3) -> Result<(), String> {
    if factor.iter().any(|&v| !v.is_finite() || v <= 0.0) || offset.iter().any(|v| !v.is_finite()) {
        return Err("尺寸必須大於 0".into());
    }
    if factor.iter().all(|f| (f - 1.0).abs() < 1e-9) && offset.iter().all(|o| o.abs() < 1e-9) {
        return Err("尺寸沒有改變".into());
    }
    Ok(())
}

impl Session {
    // 變換／對齊／外觀／物件樹按 arm 分組；Copy、Paste、Duplicate
    // 的相對順序與剪貼簿狀態不變，仍是各自獨立的交易。
    pub(crate) fn exec_modeling(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::Import123dx { .. } |
            Command::Translate { .. } |
            Command::Rotate { .. }
        ) {
            return self.exec_modeling_import_transform(cmd);
        }
        if matches!(
            cmd,
            Command::Scale { .. } |
            Command::SmartScale { .. } |
            Command::SmartScaleWorld { .. } |
            Command::SketchSmartScale { .. } |
            Command::SetTransform { .. }
        ) {
            return self.exec_modeling_scale_transform(cmd);
        }
        if matches!(
            cmd,
            Command::Align { .. } |
            Command::SnapFace { .. }
        ) {
            return self.exec_modeling_align_snap(cmd);
        }
        if matches!(
            cmd,
            Command::SetPrimParams { .. } |
            Command::SetColor { .. } |
            Command::SetMaterial { .. } |
            Command::SetFacePaints { .. } |
            Command::DeleteCustomMaterial { .. }
        ) {
            return self.exec_modeling_appearance(cmd);
        }
        if matches!(
            cmd,
            Command::UpsertCustomMaterial { .. } |
            Command::SetHidden { .. } |
            Command::ShowAll
        ) {
            return self.exec_modeling_material_visibility(cmd);
        }
        if matches!(
            cmd,
            Command::Rename { .. } |
            Command::SetProps { .. } |
            Command::Delete { .. } |
            Command::Copy { .. } |
            Command::Paste |
            Command::Duplicate { .. } |
            Command::Pattern { .. }
        ) {
            return self.exec_modeling_tree_edit(cmd);
        }
        if matches!(
            cmd,
            Command::Group { .. } |
            Command::Ungroup { .. } |
            Command::CommitBooleanMesh { .. }
        ) {
            return self.exec_modeling_group_boolean(cmd);
        }
        unreachable!("exec_modeling 只接受分派給它的指令")
    }

    fn exec_modeling_import_transform(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Import123dx { file, parts } => {
                if parts.is_empty() {
                    return Err("檔案中沒有可匯入的實體".into());
                }
                self.history.push(&self.doc.to_data());
                let count = parts.len();
                let colored = parts.iter().filter(|p| p.color.is_some()).count();
                let mut ids = Vec::with_capacity(count);
                for p in parts {
                    let id = if p.asm.instances.len() > 1 {
                        self.add_step_assembly(
                            &p.data,
                            &p.hash,
                            &p.name,
                            p.color.as_deref(),
                            &p.asm,
                        )
                    } else {
                        let color = p
                            .color
                            .or_else(|| p.asm.instances.first().and_then(|i| i.color.clone()));
                        self.add_step_solid(p.data, p.hash, &p.name, color.as_deref())
                    };
                    ids.push(id);
                }
                self.selection = ids;
                self.dirty = true;
                let colored = if colored > 0 {
                    format!("，已套用 {colored} 個零件的顏色")
                } else {
                    String::new()
                };
                Ok(format!(
                    "已匯入「{file}」（{count} 個零件{colored}；面層級的顏色與擺放資訊尚未解析）"
                ))
            }
            Command::Translate { ids, delta } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.translate(&ids, delta);
                self.dirty = true;
                Ok("已移動選取物體".into())
            }
            Command::Rotate {
                ids,
                axis,
                angle_deg,
                pivot,
            } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                if !angle_deg.is_finite() {
                    return Err("旋轉角度必須為有限數值".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.rotate(&ids, axis, angle_deg.to_radians(), pivot);
                self.dirty = true;
                Ok(format!("已旋轉 {angle_deg:.1}°"))
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_scale_transform(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Scale { ids, factor, pivot } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                if factor.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                    return Err("縮放倍率必須大於 0".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.scale(&ids, factor, pivot);
                self.dirty = true;
                Ok("已縮放選取物體".into())
            }
            Command::SmartScaleWorld { id, factor, offset } => {
                check_resize(factor, offset)?;
                let prev = self.doc.to_data();
                self.doc.resize_world(&id, factor, offset)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已修改尺寸".into())
            }
            Command::SmartScale { id, factor, offset } => {
                check_resize(factor, offset)?;
                let prev = self.doc.to_data();
                if !self.doc.resize(&id, factor, offset) {
                    return Err("找不到要修改尺寸的物體".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已修改尺寸".into())
            }
            Command::SketchSmartScale { id, factor, offset } => {
                if factor.iter().any(|&v| !v.is_finite() || v <= 0.0)
                    || offset.iter().any(|v| !v.is_finite())
                {
                    return Err("尺寸必須大於 0".into());
                }
                if factor.iter().all(|f| (f - 1.0).abs() < 1e-9)
                    && offset.iter().all(|o| o.abs() < 1e-9)
                {
                    return Err("尺寸沒有改變".into());
                }
                let prev = self.doc.to_data();
                self.doc.scale_sketch(&id, factor, offset)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已修改草圖尺寸".into())
            }
            Command::SetTransform { id, t } => {
                // 鏡射產生的物體帶負縮放，只禁止 0
                if t.s.iter().any(|&v| !v.is_finite() || v.abs() <= 1e-9)
                    || t.p.iter().any(|&v| !v.is_finite())
                    || t.q.iter().any(|&v| !v.is_finite())
                {
                    return Err("變換參數不正確（縮放不可為 0）".into());
                }
                self.history.push(&self.doc.to_data());
                if !self.doc.set_transform(&id, t) {
                    return Err("找不到要更新變換的物體".into());
                }
                self.dirty = true;
                Ok("已更新變換屬性".into())
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_align_snap(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Align { items, handle } => {
                // 爆炸只是顯示位移：爆炸狀態下不准對齊組裝／Instance，
                // 先歸位再擺放（規劃 5.4）。一般實體對齊不受影響。
                if self.doc.explode_percent > 0.0
                    && items
                        .iter()
                        .any(|(id, _)| node_has_explodable(&self.doc, id))
                {
                    return Err("爆炸狀態下不能對齊或面貼附，請先歸位（爆炸 0%）再擺放".into());
                }
                if items.len() < 2 {
                    return Err("對齊需要選取至少兩個實體或群組".into());
                }
                if handle.axis > 2 || items.iter().any(|(id, _)| self.doc.get(id).is_none()) {
                    return Err("找不到要對齊的物體".into());
                }
                let boxes: Vec<BBox> = items.iter().map(|(_, b)| *b).collect();
                if boxes
                    .iter()
                    .any(|b| b.min.iter().chain(&b.max).any(|v| !v.is_finite()))
                {
                    return Err("物體外框數值不正確".into());
                }
                let deltas = align_deltas(&boxes, handle);
                if deltas.iter().all(|d| *d == [0.0; 3]) {
                    return Err("在此方向已經對齊".into());
                }
                self.history.push(&self.doc.to_data());
                for ((id, _), d) in items.iter().zip(deltas) {
                    if d != [0.0; 3] {
                        self.doc.translate(std::slice::from_ref(id), d);
                    }
                }
                self.dirty = true;
                Ok(format!("已對齊：{}", handle.label()))
            }
            Command::SnapFace {
                id,
                from_point,
                from_normal,
                to_point,
                to_normal,
            } => {
                if self.doc.explode_percent > 0.0 && node_has_explodable(&self.doc, &id) {
                    return Err("爆炸狀態下不能對齊或面貼附，請先歸位（爆炸 0%）再擺放".into());
                }
                let all = [from_point, from_normal, to_point, to_normal];
                if all.iter().flatten().any(|v| !v.is_finite())
                    || from_normal == [0.0; 3]
                    || to_normal == [0.0; 3]
                {
                    return Err("貼齊的面資料不正確".into());
                }
                let Some(node) = self.doc.get(&id) else {
                    return Err("找不到要貼齊的物體".into());
                };
                let t = snap_face_to_face(
                    node.transform(),
                    from_point,
                    from_normal,
                    to_point,
                    to_normal,
                );
                self.history.push(&self.doc.to_data());
                self.doc.set_transform(&id, t);
                self.selection = vec![id];
                self.dirty = true;
                Ok("已貼齊".into())
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_appearance(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SetPrimParams { id, params } => {
                let prev = self.doc.to_data();
                self.doc.set_prim_params(&id, params)?;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新形體尺寸參數".into())
            }
            Command::SetColor { ids, color } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                let norm = normalize_hex(&color)
                    .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?;
                self.history.push(&self.doc.to_data());
                self.doc.set_color(&ids, &norm);
                self.dirty = true;
                Ok(format!("已變更顏色為 {norm}"))
            }
            Command::SetMaterial { ids, mat, color } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                let norm_color = match color {
                    Some(c) => Some(
                        normalize_hex(&c)
                            .ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?,
                    ),
                    None => None,
                };
                self.history.push(&self.doc.to_data());
                self.doc.set_material(&ids, mat, norm_color.as_deref());
                self.dirty = true;
                Ok("已套用材質設定".into())
            }
            Command::SetFacePaints { id, mut paints } => {
                for p in &mut paints {
                    p.color = normalize_hex(&p.color).ok_or_else(|| "色碼格式不正確（例如 #3fa34d）".to_owned())?;
                    p.place.scale = if p.place.scale.is_finite() { p.place.scale.clamp(0.01, 1000.0) } else { 1.0 };
                }
                let before = self.doc.to_data();
                if !self.doc.set_face_paints(&id, paints) {
                    return Err("只有實體的面能單獨上色".into());
                }
                self.history.push(&before);
                self.dirty = true;
                Ok("已更新單面材質".into())
            }
            Command::DeleteCustomMaterial { id } => {
                let Some(name) = self.doc.custom_material(&id).map(|m| m.name.clone()) else {
                    return Err("找不到這個自訂材質".into());
                };
                let count = self.doc.custom_material_ref_count(&id);
                if count > 0 {
                    return Err(format!(
                        "仍有 {count} 個物體使用自訂材質「{name}」，無法刪除"
                    ));
                }
                let prev = self.doc.to_data();
                self.doc
                    .delete_custom_material(&id)
                    .map_err(|n| format!("仍有 {n} 個物體使用自訂材質「{name}」，無法刪除"))?;
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除自訂材質「{name}」"))
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_material_visibility(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::UpsertCustomMaterial {
                material,
                textures,
                apply_ids,
            } => {
                if material.id.is_empty() || material.name.trim().is_empty() {
                    return Err("自訂材質名稱不可空白".into());
                }
                let mut material = material;
                material.metallic = material.metallic.clamp(0.0, 1.0);
                material.roughness = material.roughness.clamp(0.03, 1.0);
                material.clearcoat = material.clearcoat.clamp(0.0, 1.0);
                material.texture_scale_mm = material.texture_scale_mm.clamp(1.0, 100_000.0);
                for c in material.base_color.iter_mut() {
                    *c = c.clamp(0.0, 1.0);
                }
                self.history.push(&self.doc.to_data());
                for tex in textures {
                    if let Some(slot) = self.doc.textures.iter_mut().find(|t| t.id == tex.id) {
                        *slot = tex;
                    } else {
                        self.doc.textures.push(tex);
                    }
                }
                let name = material.name.clone();
                let color = material.display_hex();
                if let Some(slot) = self
                    .doc
                    .custom_materials
                    .iter_mut()
                    .find(|m| m.id == material.id)
                {
                    *slot = material.clone();
                } else {
                    self.doc.custom_materials.push(material.clone());
                }
                if !apply_ids.is_empty() {
                    let spec = MaterialSpec {
                        preset: "default".into(),
                        overlay: false,
                        custom: Some(material.id.clone()),
                    };
                    self.doc.set_material(&apply_ids, spec, Some(&color));
                }
                self.dirty = true;
                Ok(format!("已套用自訂材質「{name}」"))
            }
            Command::SetHidden { ids, hidden } => {
                if ids.is_empty() {
                    return Err("請先選取物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.set_hidden(&ids, hidden);
                if hidden {
                    self.selection.retain(|s| !ids.contains(s));
                }
                self.dirty = true;
                Ok(if hidden {
                    "已隱藏選取物體"
                } else {
                    "已顯示選取物體"
                }
                .into())
            }
            Command::ShowAll => {
                self.history.push(&self.doc.to_data());
                let shown = self.doc.show_all();
                self.dirty = true;
                Ok(format!("已顯示 {} 個隱藏物體", shown.len()))
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_tree_edit(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Rename { id, name } => {
                self.history.push(&self.doc.to_data());
                if !self.doc.rename(&id, &name) {
                    return Err("名稱不可空白或找不到該物體".into());
                }
                self.dirty = true;
                Ok("已重新命名".into())
            }
            Command::SetProps { id, props } => {
                let before = self.doc.to_data();
                self.doc.set_props(&id, props)?;
                self.history.push(&before);
                self.dirty = true;
                Ok("已更新自訂屬性".into())
            }
            Command::Delete { ids } => {
                if ids.is_empty() {
                    return Err("沒有選取可刪除的物體".into());
                }
                self.history.push(&self.doc.to_data());
                self.doc.remove(&ids);
                self.selection.retain(|s| !ids.contains(s));
                self.dirty = true;
                Ok("已刪除選取物體".into())
            }
            Command::Copy { ids } => {
                let n = self.copy_to_clipboard(&ids)?;
                Ok(format!("已複製 {n} 個物體"))
            }
            Command::Paste => self.paste_clipboard(),
            Command::Duplicate { ids } => {
                self.copy_to_clipboard(&ids)?;
                self.paste_clipboard()
            }
            Command::Pattern { ids, pattern } => {
                if ids.is_empty() || ids.iter().any(|id| self.doc.get(id).is_none()) {
                    return Err("請先選取要陣列的物體".into());
                }
                let matrices = pattern.matrices()?;
                if matrices.is_empty() {
                    return Err("數量至少要 2 才會產生複本".into());
                }
                self.history.push(&self.doc.to_data());
                let created = self.doc.add_copies(&ids, &matrices);
                let n = created.len();
                self.selection = ids.into_iter().chain(created).collect();
                self.dirty = true;
                Ok(if pattern.is_mirror() {
                    "已建立鏡射複本".into()
                } else {
                    format!("已建立 {n} 個複本")
                })
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }

    fn exec_modeling_group_boolean(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Group { ids } => {
                if ids.len() < 2 {
                    return Err("請選取至少兩個物體再群組".into());
                }
                self.history.push(&self.doc.to_data());
                if let Some(gid) = self.doc.group(&ids, None) {
                    self.selection = vec![gid];
                    self.dirty = true;
                }
                Ok("已建立群組".into())
            }
            Command::Ungroup { id } => {
                // 先確認是群組才記歷程：失敗時不該多出一筆復原紀錄
                if !matches!(self.doc.get(&id), Some(SceneNode::Group(_))) {
                    return Err("所選物件不是群組".into());
                }
                self.history.push(&self.doc.to_data());
                // 空群組解除後沒有子物件，但群組本身已移除；這時仍算成功，不能回錯誤（否則歷程與畫面對不上）
                let kids = self.doc.ungroup(&id);
                self.selection = kids;
                self.dirty = true;
                Ok("已解除群組".into())
            }
            Command::CommitBooleanMesh {
                op,
                ids,
                t,
                geom,
                color,
            } => {
                self.history.push(&self.doc.to_data());
                let new_id = self.doc.commit_boolean(op, &ids, geom, t, color, None);
                self.selection = vec![new_id];
                self.dirty = true;
                Ok(format!("{}完成", op.display_name()))
            }
            _ => unreachable!("exec_modeling 只接受分派給它的指令"),
        }
    }
}
