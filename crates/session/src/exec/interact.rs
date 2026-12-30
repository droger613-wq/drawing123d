//! 互動節點的指令：新增／修改、刪除、把拖好的姿態寫回模型。
use crate::{Command, Session};
use geom::guide::Guide;
use geom::interact::{CameraSetup, InteractNode, Places, Values};

impl Session {
    pub(crate) fn exec_interact(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::UpsertInteractNode { node } => self.interact_upsert(node),
            Command::DeleteInteractNode { id } => self.interact_delete(&id),
            Command::SetInteractLogic { workspace } => self.interact_logic(&workspace),
            Command::SetInteractCamera { setup } => self.interact_camera(setup),
            Command::SetInteractPlaces { places, logic } => self.interact_places(places, logic.as_deref()),
            Command::SetGuide { guide } => self.guide_set(guide),
            Command::SetRig { rig } => self.rig_set(rig),
            Command::BuildFigure { plan } => self.figure_build(&plan),
            Command::ApplyInteractPose { values } => self.interact_apply(&values),
            _ => unreachable!("exec_interact 只接受分派給它的指令"),
        }
    }

    fn interact_upsert(&mut self, node: InteractNode) -> Result<String, String> {
        let known = self.doc.interact.node_for(&node.target).is_some();
        let prev = self.doc.to_data();
        if !self.doc.set_interact_node(node)? {
            return Ok("節點沒有變更".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok(if known { "已更新節點" } else { "已增加節點" }.into())
    }

    fn interact_delete(&mut self, id: &str) -> Result<String, String> {
        let prev = self.doc.to_data();
        if !self.doc.remove_interact_node(id) {
            return Err("找不到這個節點".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("已刪除節點".into())
    }

    fn interact_logic(&mut self, workspace: &str) -> Result<String, String> {
        let prev = self.doc.to_data();
        if !self.doc.set_interact_logic(workspace)? {
            return Ok("互動程式沒有變更".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新互動程式".into())
    }

    fn interact_camera(&mut self, setup: CameraSetup) -> Result<String, String> {
        let prev = self.doc.to_data();
        if !self.doc.set_interact_camera(setup)? {
            return Ok("鏡頭沒有變更".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新鏡頭".into())
    }

    fn interact_places(&mut self, places: Places, logic: Option<&str>) -> Result<String, String> {
        let prev = self.doc.to_data();
        let mut next = self.doc.clone();
        let mut changed = next.set_interact_places(places)?;
        if let Some(logic) = logic {
            changed |= next.set_interact_logic(logic)?;
        }
        if !changed {
            return Ok("入口與觸發區沒有變更".into());
        }
        self.doc = next;
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新入口與觸發區".into())
    }

    fn guide_set(&mut self, guide: Guide) -> Result<String, String> {
        let prev = self.doc.to_data();
        if !self.doc.set_guide(guide)? {
            return Ok("解說步驟沒有變更".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新解說步驟".into())
    }

    fn interact_apply(&mut self, values: &Values) -> Result<String, String> {
        let prev = self.doc.to_data();
        let (changed, approx) = self.doc.apply_interact_pose(values)?;
        if !changed {
            return Ok("物件已經在這個位置".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok(if approx == 0 {
            "已把拖好的位置設為目前位置".into()
        } else {
            format!("已把拖好的位置設為目前位置（{approx} 個物件含斜切，已近似）")
        })
    }
}
