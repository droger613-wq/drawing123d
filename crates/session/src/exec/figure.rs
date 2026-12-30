//! 人物的指令：匯入時收成一個人物、改骨架與動作。
use crate::Session;
use doc::FigurePlan;
use geom::figure::Rig;

impl Session {
    /// 剛匯入的物件收成一個人物並選取；復原步驟由匯入指令記。
    pub(super) fn figure_from_import(&mut self, ids: &[String], rig: Rig, warn: &str) -> Result<String, String> {
        let (name, bones, motions) = (rig.name.clone(), rig.bones.len(), rig.motions.len());
        self.selection = vec![self.doc.add_figure(ids, rig)?];
        self.dirty = true;
        Ok(format!("已匯入人物「{name}」（{} 個物件、{bones} 根骨頭、{motions} 個動作）{warn}", ids.len()))
    }

    pub(super) fn figure_build(&mut self, plan: &FigurePlan) -> Result<String, String> {
        let prev = self.doc.to_data();
        let known = self.doc.figures().iter().any(|f| plan.ids.contains(&f.node.id));
        self.selection = vec![self.doc.build_figure(plan)?];
        self.history.push(&prev);
        self.dirty = true;
        Ok(if known { "已調整骨架" } else { "已裝上骨架" }.into())
    }

    pub(super) fn rig_set(&mut self, rig: Rig) -> Result<String, String> {
        let prev = self.doc.to_data();
        if !self.doc.set_rig(rig)? {
            return Ok("人物沒有變更".into());
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新人物的骨架與動作".into())
    }
}
