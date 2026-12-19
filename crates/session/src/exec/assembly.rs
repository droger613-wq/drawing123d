//! 組裝、爆炸圖與動畫指令執行，含 STEP 組裝匯入輔助。
use doc::{AssemblyInstance, AssemblyProto, SceneNode, mat_to_t};
use geom::{Geom, StepAssembly, Transform};
use glam::DMat4;
use crate::command::*;
use crate::Session;
use super::helpers::{explode_msg};

impl Session {
    // 組裝／爆炸／動畫按 arm 分組只搬移不改順序：姿勢套用與
    // 物理設定仍在各自 arm 內記 history，不抽共用前置。
    pub(crate) fn exec_assembly(&mut self, cmd: Command) -> Result<String, String> {
        if matches!(
            cmd,
            Command::ImportAssembly { .. } |
            Command::ReimportAssembly { .. }
        ) {
            return self.exec_assembly_import(cmd);
        }
        if matches!(
            cmd,
            Command::SetInstanceHidden { .. } |
            Command::SetExplode { .. } |
            Command::SetExplodeObjects { .. }
        ) {
            return self.exec_assembly_visibility_explode(cmd);
        }
        if matches!(
            cmd,
            Command::UpsertAnimClip { .. } |
            Command::SetInstanceMatrix { .. } |
            Command::DeleteAnimClip { .. }
        ) {
            return self.exec_assembly_anim_clip(cmd);
        }
        if matches!(
            cmd,
            Command::MoveAnimClip { .. } |
            Command::ApplyAnimPose { .. } |
            Command::SetPhysics { .. }
        ) {
            return self.exec_assembly_anim_pose(cmd);
        }
        if matches!(
            cmd,
            Command::SetExplodeOverride { .. }
        ) {
            return self.exec_assembly_explode_override(cmd);
        }
        unreachable!("exec_assembly 只接受分派給它的指令")
    }

    fn exec_assembly_import(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::ImportAssembly {
                data,
                hash,
                name,
                path,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                let (protos, instances) = Self::assembly_parts(&asm);
                let count = instances.len();
                let proto_count = protos.len();
                let prev = self.doc.to_data();
                let id =
                    self.doc
                        .add_assembly(&name, name.clone(), hash, path, data, protos, instances);
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已匯入組裝「{name}」（{count} 個實例，共用 {proto_count} 個原型）"
                ))
            }
            Command::ReimportAssembly {
                id,
                data,
                hash,
                name,
                path,
                asm,
            } => {
                Self::validate_assembly(&asm)?;
                if self.doc.assembly(&id).is_none() {
                    return Err("找不到要重新匯入的組裝".into());
                }
                let (protos, instances) = Self::assembly_parts(&asm);
                let count = instances.len();
                let proto_count = protos.len();
                let prev = self.doc.to_data();
                if !self.doc.reimport_assembly(
                    &id,
                    name.clone(),
                    hash,
                    path,
                    data,
                    protos,
                    instances,
                ) {
                    return Err("找不到要重新匯入的組裝".into());
                }
                self.history.push(&prev);
                self.selection = vec![id];
                self.dirty = true;
                Ok(format!(
                    "已重新匯入組裝「{name}」（{count} 個實例，共用 {proto_count} 個原型）"
                ))
            }
            _ => unreachable!("exec_assembly 只接受分派給它的指令"),
        }
    }

    fn exec_assembly_visibility_explode(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SetInstanceHidden {
                assembly_id,
                instance_id,
                hidden,
            } => {
                let exists = self
                    .doc
                    .assembly(&assembly_id)
                    .is_some_and(|a| a.instances.iter().any(|i| i.id == instance_id));
                if !exists {
                    return Err("找不到要隱藏或顯示的組裝實例".into());
                }
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .set_instance_hidden(&assembly_id, &instance_id, hidden)
                {
                    return Err("找不到要隱藏或顯示的組裝實例".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(if hidden {
                    "已隱藏組裝實例"
                } else {
                    "已顯示組裝實例"
                }
                .into())
            }
            Command::SetExplode { percent } => {
                if !percent.is_finite() {
                    return Err("爆炸百分比必須為有限數值".into());
                }
                let percent = percent.clamp(0.0, doc::EXPLODE_PERCENT_MAX);
                if (percent - self.doc.explode_percent).abs() < 1e-9 {
                    // 沒改變就不記歷程（滑桿點一下又放回原值）
                    return Ok(explode_msg(percent));
                }
                let prev = self.doc.to_data();
                self.doc.set_explode_percent(percent);
                self.history.push(&prev);
                self.dirty = true;
                Ok(explode_msg(percent))
            }
            Command::SetExplodeObjects { ids, percent } => {
                if !percent.is_finite() {
                    return Err("爆炸百分比必須為有限數值".into());
                }
                let percent = percent.clamp(0.0, doc::EXPLODE_PERCENT_MAX);
                let prev = self.doc.to_data();
                let ids_changed = self.doc.set_explode_ids(&ids);
                let percent_changed = (percent - self.doc.explode_percent).abs() >= 1e-9;
                if !percent_changed && !ids_changed {
                    return Ok(explode_msg(percent));
                }
                self.doc.set_explode_percent(percent);
                self.history.push(&prev);
                self.dirty = true;
                Ok(explode_msg(percent))
            }
            _ => unreachable!("exec_assembly 只接受分派給它的指令"),
        }
    }

    fn exec_assembly_anim_clip(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::UpsertAnimClip { clip } => {
                geom::anim::validate::validate_clip(&clip)?;
                let prev = self.doc.to_data();
                if self.doc.anim_clip(&clip.id) == Some(&clip) {
                    return Ok(format!("動畫「{}」沒有變更", clip.name));
                }
                let name = clip.name.clone();
                let existed = self.doc.anim_clip(&clip.id).is_some();
                self.doc.upsert_anim_clip(clip);
                self.history.push(&prev);
                self.dirty = true;
                Ok(if existed {
                    format!("已更新動畫「{name}」")
                } else {
                    format!("已新增動畫「{name}」")
                })
            }
            Command::SetInstanceMatrix {
                assembly_id,
                instance_id,
                matrix,
            } => {
                if !matrix.iter().all(|v| v.is_finite())
                    || glam::DMat4::from_cols_array(&matrix).determinant().abs() < 1e-12
                {
                    return Err("零件擺放矩陣無效".into());
                }
                let exists = self
                    .doc
                    .assembly(&assembly_id)
                    .is_some_and(|a| a.instances.iter().any(|i| i.id == instance_id));
                if !exists {
                    return Err("找不到組裝實例".into());
                }
                let prev = self.doc.to_data();
                if let Some(SceneNode::Assembly(a)) = self.doc.find_mut(&assembly_id)
                    && let Some(i) = a.instances.iter_mut().find(|i| i.id == instance_id)
                {
                    i.matrix = matrix;
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok("已移動零件".into())
            }
            Command::DeleteAnimClip { id } => {
                let Some(name) = self.doc.anim_clip(&id).map(|c| c.name.clone()) else {
                    return Err(format!("找不到動畫段落 {id}"));
                };
                let prev = self.doc.to_data();
                self.doc.remove_anim_clip(&id);
                self.history.push(&prev);
                self.dirty = true;
                Ok(format!("已刪除動畫「{name}」"))
            }
            _ => unreachable!("exec_assembly 只接受分派給它的指令"),
        }
    }

    fn exec_assembly_anim_pose(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::MoveAnimClip { id, index } => {
                let Some(from) = self.doc.anim_clips.iter().position(|c| c.id == id) else {
                    return Err(format!("找不到動畫段落 {id}"));
                };
                let to = index.min(self.doc.anim_clips.len() - 1);
                if from == to {
                    return Ok("動畫順序沒有變更".into());
                }
                let prev = self.doc.to_data();
                let c = self.doc.anim_clips.remove(from);
                self.doc.anim_clips.insert(to, c);
                self.history.push(&prev);
                self.dirty = true;
                Ok("已調整動畫順序".into())
            }
            Command::ApplyAnimPose { clip_id, t } => {
                if !t.is_finite() {
                    return Err("時間必須為有限數值".into());
                }
                let Some((_, poses, _)) = self.doc.anim_pose(&clip_id, t) else {
                    return Err(format!("找不到動畫段落 {clip_id}"));
                };
                if poses.local.is_empty() {
                    return Ok("這段動畫沒有帶動任何物件".into());
                }
                let prev = self.doc.to_data();
                let approx = self.doc.apply_anim_pose(&poses);
                self.history.push(&prev);
                self.dirty = true;
                Ok(if approx.is_empty() {
                    format!(
                        "已把 {} 個物件設為動畫在 {t:.2} 秒的位置",
                        poses.local.len()
                    )
                } else {
                    format!(
                        "已把 {} 個物件設為動畫在 {t:.2} 秒的位置（{} 個含斜切，已近似）",
                        poses.local.len(),
                        approx.len()
                    )
                })
            }
            Command::SetPhysics { setup } => {
                setup.validate()?;
                if self.doc.physics == setup {
                    return Ok("物理設定沒有變更".into());
                }
                let prev = self.doc.to_data();
                self.doc.physics = setup;
                self.history.push(&prev);
                self.dirty = true;
                Ok("已更新物理設定".into())
            }
            _ => unreachable!("exec_assembly 只接受分派給它的指令"),
        }
    }

    fn exec_assembly_explode_override(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::SetExplodeOverride {
                assembly_id,
                instance_id,
                dir,
                dist,
            } => {
                if dir.is_some_and(|d| d.iter().any(|v| !v.is_finite()) || d == [0.0; 3])
                    || dist.is_some_and(|d| !d.is_finite() || d < 0.0)
                {
                    return Err("爆炸方向或距離不正確".into());
                }
                if self
                    .doc
                    .explode_effective(assembly_id.as_deref(), &instance_id)
                    .is_none()
                {
                    return Err("找不到要設定爆炸方向的實例".into());
                }
                let prev = self.doc.to_data();
                if !self
                    .doc
                    .set_explode_override(assembly_id.as_deref(), &instance_id, dir, dist)
                {
                    return Err("找不到要設定爆炸方向的實例".into());
                }
                self.history.push(&prev);
                self.dirty = true;
                Ok(if dir.is_none() && dist.is_none() {
                    "已恢復預設爆炸方向與距離".into()
                } else {
                    "已更新爆炸方向與距離".into()
                })
            }
            _ => unreachable!("exec_assembly 只接受分派給它的指令"),
        }
    }

    pub(crate) fn add_step_solid(
        &mut self,
        data: String,
        hash: String,
        name: &str,
        color: Option<&str>,
    ) -> String {
        let geom = Geom::Imported {
            format: "step".into(),
            data,
            hash,
            name: Some(name.to_owned()),
            part: None,
        };
        self.doc.add_solid(geom, Transform::default(), name, color)
    }

    /// 裝配體的每個實例各成一個物體並組成群組，回傳群組 id。
    pub(crate) fn add_step_assembly(
        &mut self,
        data: &str,
        hash: &str,
        name: &str,
        color: Option<&str>,
        asm: &StepAssembly,
    ) -> String {
        let mut child_ids = Vec::with_capacity(asm.instances.len());
        for inst in &asm.instances {
            let part_geom = Geom::Imported {
                format: "step".into(),
                data: data.to_owned(),
                hash: hash.to_owned(),
                name: Some(name.to_owned()),
                part: Some(inst.proto_id),
            };
            let t = mat_to_t(DMat4::from_cols_array(&inst.matrix));
            let color = color.or(inst.color.as_deref());
            child_ids.push(self.doc.add_solid(
                part_geom,
                t,
                &format!("{name}_{}", inst.proto_id + 1),
                color,
            ));
        }
        self.doc
            .group(&child_ids, Some(name))
            .unwrap_or_else(|| child_ids.first().cloned().unwrap_or_default())
    }

    /// 驗證組裝內容可匯入；失敗時呼叫端不改文件、不壓歷程。
    pub(crate) fn validate_assembly(asm: &StepAssembly) -> Result<(), String> {
        if asm.instances.is_empty() || asm.proto_count == 0 {
            return Err("STEP 檔中沒有可匯入的組裝實例".into());
        }
        if asm.instances.iter().any(|i| i.proto_id >= asm.proto_count) {
            return Err("STEP 組裝的原型編號不正確，無法匯入".into());
        }
        if asm
            .instances
            .iter()
            .any(|i| i.matrix.iter().any(|v| !v.is_finite()))
        {
            return Err("STEP 組裝的實例擺放矩陣不正確，無法匯入".into());
        }
        Ok(())
    }

    /// `StepAssembly` → doc 的原型／實例清單。原型顏色取該原型第一個有色實例的顏色；
    /// 實例 id 在這裡以 `doc::new_id("i")` 產生，才能把 parent 索引換成實例 id。
    pub(crate) fn assembly_parts(asm: &StepAssembly) -> (Vec<AssemblyProto>, Vec<AssemblyInstance>) {
        let protos = (0..asm.proto_count)
            .map(|proto_id| AssemblyProto {
                proto_id,
                name: None,
                color: asm
                    .instances
                    .iter()
                    .find(|i| i.proto_id == proto_id && i.color.is_some())
                    .and_then(|i| i.color.clone()),
            })
            .collect();
        let ids: Vec<String> = asm.instances.iter().map(|_| doc::new_id("i")).collect();
        let instances = asm
            .instances
            .iter()
            .zip(&ids)
            .map(|(inst, id)| AssemblyInstance {
                id: id.clone(),
                proto_id: inst.proto_id,
                matrix: inst.matrix,
                name: inst.name.clone(),
                parent: inst.parent.and_then(|p| ids.get(p as usize).cloned()),
                color: inst.color.clone(),
                hidden: false,
                part_id: None,
                holes: Vec::new(),
                shared_holes: Vec::new(),
                explode_dir: None,
                explode_dist: None,
            })
            .collect();
        (protos, instances)
    }
}
