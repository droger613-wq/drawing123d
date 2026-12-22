//! 調整已加入的物理模擬：用目前的設定重算那一段，原地換掉。
//! 前面的動作改過時標「要重算」。模擬只看該片段之前的動作。

use super::AnimCtx;
use automation::physics::PhysicsOutcome;
use eframe::egui::{RichText, Ui};
use geom::anim::sim_basis::{sim_basis, stale_physics};
use geom::anim::{ActionKind, AnimAction, AnimClip, StartRule};
use session::Command;

impl AnimCtx<'_> {
    /// 片段列選到物理片段時的狀態與「重新模擬」。
    pub(super) fn anim_resim_fragment_ui(&mut self, ui: &mut Ui, clip: &AnimClip, action_id: &str) {
        let physics = clip
            .actions
            .iter()
            .any(|a| a.id == action_id && matches!(a.kind, ActionKind::Sampled { .. }));
        if !physics {
            return;
        }
        if stale_physics(&clip.actions).iter().any(|id| id == action_id) {
            ui.label(RichText::new(self.tr("panel.anim.physics_stale")).strong());
        }
        self.anim_resim_button(ui, action_id);
    }

    /// 物理面板：列出目前段落裡要重算的片段。
    pub(super) fn anim_resim_stale_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        for id in stale_physics(&clip.actions) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(self.tr("panel.anim.physics_stale")).strong());
                self.anim_resim_button(ui, &id);
            });
        }
    }

    fn anim_resim_button(&mut self, ui: &mut Ui, action_id: &str) {
        let idle = self.state.physics_job.is_none();
        if ui
            .add_enabled(
                idle,
                eframe::egui::Button::new(self.tr("panel.anim.physics_redo")),
            )
            .on_hover_text(self.tr("panel.anim.physics_redo_tip"))
            .clicked()
            && let Some(clip) = self.anim_clip()
        {
            let setup = self.doc().physics.clone();
            self.anim_physics_start(1, setup, Some((clip.id, action_id.to_owned())));
        }
    }

    /// 把重算結果換掉原片段（同一個 id 與位置，一個段落復原步驟）。
    /// 回傳顯示訊息用的段落名稱；沒有換回傳 `None`。
    pub(super) fn anim_resim_apply(
        &mut self,
        outcome: PhysicsOutcome,
        clip_id: &str,
        action_id: &str,
    ) -> Option<String> {
        if outcome.report["cancelled"].as_bool() == Some(true) {
            return None;
        }
        let mut clip = self.doc().anim_clip(clip_id)?.clone();
        let index = clip.actions.iter().position(|a| a.id == action_id)?;
        let new = outcome.clip.actions.into_iter().next()?;
        if !matches!(new.kind, ActionKind::Sampled { .. }) {
            // 沒有任何會動的零件：保留原片段。
            return None;
        }
        replace_physics(&mut clip, index, new, outcome.takeover.as_ref());
        clip.play.stop_at = None;
        let name = clip.name.clone();
        self.queue_exec(Command::SetPhysics {
            setup: outcome.setup,
        });
        self.queue_exec(Command::UpsertAnimClip { clip });
        Some(name)
    }
}

/// 記下這個物理片段是依哪些前面動作算的。
pub(super) fn stamp_basis(actions: &mut [AnimAction], index: usize) {
    let stamp = sim_basis(&actions[..index]);
    if let Some(a) = actions.get_mut(index)
        && let ActionKind::Sampled { basis, .. } = &mut a.kind
    {
        *basis = Some(stamp);
    }
}

fn replace_physics(
    clip: &mut AnimClip,
    index: usize,
    mut new: AnimAction,
    takeover: Option<&automation::physics::Takeover>,
) {
    let mut suffix = clip.actions.split_off(index);
    let old = suffix.remove(0);
    // 接手時停點時間是照這些前面動作算的，一併帶回。
    if let Some(t) = takeover
        && sim_basis(&t.clip.actions) == sim_basis(&clip.actions)
    {
        clip.actions = t.clip.actions.clone();
    }
    new.id = old.id;
    new.name = old.name;
    new.disabled = old.disabled;
    match takeover {
        Some(t) => t.place(clip, &mut new),
        None => {
            new.start = StartRule::AfterPrevious;
            new.delay = 0.0;
        }
    }
    clip.actions.push(new);
    stamp_basis(&mut clip.actions, index);
    clip.actions.extend(suffix);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_keeps_id_and_place_and_clears_outdated() {
        let mut clip: AnimClip = serde_json::from_value(serde_json::json!({
            "id": "c", "name": "C",
            "actions": [
                {"id": "m", "kind": {"type": "move", "delta": [1.0, 0.0, 0.0]}, "duration": 1.0},
                {"id": "p", "kind": {"type": "sampled", "tracks": []}, "duration": 1.0},
                {"id": "after", "kind": {"type": "dwell"}, "duration": 1.0}
            ]
        }))
        .unwrap();
        stamp_basis(&mut clip.actions, 1);
        clip.actions[0].duration = 2.0;
        assert_eq!(stale_physics(&clip.actions), vec!["p".to_string()]);
        let mut new = clip.actions[1].clone();
        new.id = "other".into();
        new.duration = 3.0;
        replace_physics(&mut clip, 1, new, None);
        let ids: Vec<&str> = clip.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["m", "p", "after"]);
        assert_eq!(clip.actions[1].duration, 3.0);
        assert!(stale_physics(&clip.actions).is_empty());
    }
}
