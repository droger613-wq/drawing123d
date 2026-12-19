//! 縮放面板：尺寸／倍率欄位、等比開關，確認後走 Command。

use super::state::ScaleState;
use super::widgets::{bottom_area, fmt, hint_text, live_field, live_field_length, panel_title};
use crate::App;
use egui::{Color32, Context, Rect, RichText};
use session::Command;
use ui_kit::icons::Icons;
use viewport::gizmo::GizmoMode;

impl App {
    // ---------- 縮放面板 ----------

    pub(crate) fn scale_panel_open(&self) -> bool {
        self.gizmo.enabled
            && self.gizmo.mode == GizmoMode::Scale
            && !self.session.selection.is_empty()
            && self.sketch_session.is_none()
            && self.feature_session.is_none()
    }

    // 縮放是暫態預覽：欄位改動即時套到畫面，確認才寫回 Command；
    // 取消要還原原尺寸，所以 ScaleState 留著原始 size/pivot。
    pub(super) fn scale_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if !self.scale_panel_open() {
            self.panels.scale = None;
            return;
        }
        let ids = self.session.selection.clone();
        let rev = self.doc_rev ^ self.unit_rev.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let stale = self
            .panels
            .scale
            .as_ref()
            .is_none_or(|s| s.ids != ids || s.rev != rev);
        if stale {
            let Some(b) = self.bbox_for_ids(Some(&ids)) else {
                return;
            };
            let size = [0, 1, 2].map(|a| (b.max[a] - b.min[a]).max(0.0));
            self.panels.scale = Some(ScaleState {
                ids,
                rev,
                size,
                pivot: [
                    (b.min[0] + b.max[0]) * 0.5,
                    (b.min[1] + b.max[1]) * 0.5,
                    b.min[2],
                ],
                uniform: !self.panels.scale_uniform_off,
                factor: [1.0; 3],
                factor_bufs: ["1".into(), "1".into(), "1".into()],
                size_bufs: size.map(|v| self.unit().format_mm(v)),
                focus: true,
            });
        }
        let Some(mut s) = self.panels.scale.take() else {
            return;
        };
        let (mut apply, mut cancel) = (false, false);
        let focus = std::mem::take(&mut s.focus);
        bottom_area(ctx, "scale_panel", stage, |ui| {
            panel_title(ui, icons, "scale", self.i18n.t("tool.ctx_scale.label"));
            let before = s.uniform;
            egui::ComboBox::from_id_salt("scale_mode")
                .selected_text(if s.uniform {
                    self.i18n.t("panel.scale.uniform")
                } else {
                    self.i18n.t("panel.scale.nonuniform")
                })
                .width(70.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.uniform, true, self.i18n.t("panel.scale.uniform"));
                    ui.selectable_value(
                        &mut s.uniform,
                        false,
                        self.i18n.t("panel.scale.nonuniform"),
                    );
                });
            if before != s.uniform {
                s.factor = [1.0; 3];
                s.factor_bufs = ["1".into(), "1".into(), "1".into()];
                s.size_bufs = s.size.map(|v| self.unit().format_mm(v));
                s.focus = true;
            }
            // 等比時只顯示一組（以高度代表）
            let axes: &[usize] = if s.uniform { &[2] } else { &[0, 1, 2] };
            for (n, &a) in axes.iter().enumerate() {
                ui.vertical(|ui| {
                    let mut changed = None;
                    ui.horizontal(|ui| {
                        ui.label(if s.uniform {
                            self.i18n.t("panel.scale.factor").to_owned()
                        } else {
                            self.i18n
                                .t_args("panel.scale.axis_factor", &[("axis", ["X", "Y", "Z"][a])])
                        });
                        let (v, r) = live_field(ui, &mut s.factor_bufs[a], 52.0, focus && n == 0);
                        if let Some(v) = v.filter(|v| *v > 0.0) {
                            changed = Some((v, false));
                        }
                        apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t([
                            "panel.scale.len_x",
                            "panel.scale.len_y",
                            "panel.scale.len_z",
                        ][a]));
                        let (v, r) =
                            live_field_length(ui, &mut s.size_bufs[a], 52.0, false, self.unit());
                        if let Some(v) = v.filter(|v| *v > 0.0 && s.size[a] > 1e-6) {
                            changed = Some((v / s.size[a], true));
                        }
                        apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        hint_text(ui, self.unit().code());
                    });
                    if let Some((k, from_size)) = changed {
                        if s.uniform {
                            s.factor = [k; 3];
                        } else {
                            s.factor[a] = k;
                        }
                        if from_size {
                            s.factor_bufs[a] = fmt(k);
                        } else {
                            s.size_bufs[a] = self.unit().format_mm(s.size[a] * k);
                        }
                    }
                });
            }
            hint_text(
                ui,
                self.i18n.t_args(
                    "panel.scale.orig_size",
                    &[
                        ("x", &self.unit().format_mm(s.size[0])),
                        ("y", &self.unit().format_mm(s.size[1])),
                        ("z", &self.unit().format_mm(s.size[2])),
                        ("unit", self.unit().code()),
                    ],
                ),
            );
            apply |= ui
                .add(
                    egui::Button::new(
                        RichText::new(self.i18n.t("panel.button.apply")).color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(47, 116, 208)),
                )
                .clicked();
            cancel = ui.button(self.i18n.t("panel.button.cancel")).clicked();
        });
        self.panels.scale_uniform_off = !s.uniform;
        cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if apply && s.factor.iter().any(|f| (f - 1.0).abs() > 1e-6) {
            self.exec(Command::Scale {
                ids: s.ids.clone(),
                factor: s.factor,
                pivot: Some(s.pivot),
            });
            self.gizmo.mode = GizmoMode::Combined;
            self.gizmo.enabled = false;
        } else if cancel {
            self.gizmo.cancel();
            self.gizmo.mode = GizmoMode::Combined;
            self.gizmo.enabled = false;
        } else {
            self.panels.scale = Some(s);
        }
    }
}
