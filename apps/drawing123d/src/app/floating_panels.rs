//! 特徵參數浮動面板與 gizmo 精準數值輸入框。

use eframe::egui;
use crate::feature_ctrl::FeaturePanelAction;
use glam::Vec3;
use session::Command;
use super::state::{App};

impl App {
    /// 浮動面板只在對應 session 存在時顯示，入口常駐在工具列/情境列；
    /// 不要把功能入口藏進這裡的條件顯示。
    pub(crate) fn floating_panels_block(
        &mut self,
        ctx: &egui::Context,
        vp_rect_for_prompt: Option<egui::Rect>,
        gizmo_draw_info: Option<(Vec3, f32)>,
    ) {
        // 若正在編輯參數化特徵，顯示右側參數浮動面板
        if let Some(vp_rect) = vp_rect_for_prompt
            && self.feature_session.is_some()
        {
            let mut act = FeaturePanelAction::None;
            let busy = self.worker.is_busy();
            let unit = self.unit();
            egui::Area::new(egui::Id::unique("feature_floating_panel"))
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(vp_rect.left() + 12.0, vp_rect.bottom() - 14.0))
                .constrain_to(vp_rect)
                .show(&ctx, |ui| {
                    if let Some(fs) = &mut self.feature_session {
                        act = fs.panel_ui(ui, busy, &self.i18n, unit);
                    }
                });
            match act {
                FeaturePanelAction::Apply => self.commit_feature_session(),
                FeaturePanelAction::Cancel => {
                    self.feature_session = None;
                    self.feature_preview = None;
                    self.pending_verify = None;
                    self.set_ok(self.tr("msg.feature.setting_cancelled").to_owned());
                }
                FeaturePanelAction::LoadFont => self.load_text_font(),
                FeaturePanelAction::Changed | FeaturePanelAction::None => {}
            }
        }

        // 選取草圖封閉區域時的快捷動作由情境工具列的「擠出／旋轉成形」提供

        // 若使用者剛點一下 Gizmo 把手，於把手旁顯示精準數值輸入框
        let replace_rev = self.gizmo.prompt.as_ref().and_then(|p| p.replace_rev);
        let unit = self.unit();
        if let (Some(vp_rect), Some((g_center, g_scale))) = (vp_rect_for_prompt, gizmo_draw_info)
            && let Some(cmd) = self.gizmo.show_numeric_prompt(
                &ctx,
                vp_rect,
                &self.camera,
                g_center,
                g_scale,
                &self.i18n,
                unit,
            )
        {
            if replace_rev == Some(self.doc_rev) {
                self.exec(Command::Undo);
            }
            self.exec_gizmo(cmd);
        }
        if let Some(stage) = vp_rect_for_prompt {
            self.copy_series_ui(ctx, stage);
        }
        self.remember_focus(&ctx);
    }
}
