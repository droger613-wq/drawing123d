//! 試跑畫面的標示：舞台上方說明這還沒加入動畫，並附「加入動畫」「歸位」。

use super::AnimCtx;
use eframe::egui::{self, RichText};

impl AnimCtx<'_> {
    /// 有試跑結果（暫存段落）時才畫。
    pub(crate) fn anim_trial_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if self.state.physics_preview.is_none() || self.state.rec.is_some() {
            return;
        }
        let mut add = false;
        let mut home = false;
        egui::Area::new(egui::Id::new("anim_trial_banner"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(stage.center_top() + egui::vec2(0.0, 10.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.tr("panel.anim.trial_banner")).strong());
                        let idle = self.state.physics_job.is_none();
                        let label = self.tr("panel.anim.physics_append");
                        add = ui.add_enabled(idle, egui::Button::new(label)).clicked();
                        home = ui.button(self.tr("panel.anim.home")).clicked();
                    });
                });
            });
        if add {
            let setup = self.doc().physics.clone();
            self.anim_physics_start(1, setup, None);
        } else if home {
            self.state.home();
        }
    }
}
