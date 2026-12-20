//! 縮放面板：尺寸／倍率欄位、等比開關，確認後走 Command。

use super::state::{PanelCore, PanelState, ScaleState};
use super::widgets::{bottom_area, fmt, hint_text, live_field, live_field_length, panel_title};
use crate::App;
use egui::{Color32, Context, Rect, RichText};
use geom::BBox;
use session::Command;
use ui_kit::icons::Icons;
use viewport::gizmo::GizmoMode;

/// 縮放面板出口：App 收到後才 exec Command／動 gizmo，面板本身不碰。
pub(super) enum ScaleExit {
    None,
    Apply(Command),
    Cancel,
}

fn is_open(core: &PanelCore) -> bool {
    core.gizmo_enabled
        && core.gizmo_mode == GizmoMode::Scale
        && !core.selection.is_empty()
        && !core.sketch_active
        && !core.feature_active
}

impl App {
    pub(crate) fn scale_panel_open(&self) -> bool {
        is_open(&self.panel_core())
    }
}

/// 面板狀態過期（選取或文件/單位版次變了）時回傳要重算 bbox 的 ids；
/// bbox 由 App 算好傳入，面板不自己查文件/網格。
pub(super) fn stale_ids(state: &PanelState, core: &PanelCore) -> Option<Vec<String>> {
    if !is_open(core) {
        return None;
    }
    let rev = core.doc_rev ^ core.unit_rev.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let stale = state
        .scale
        .as_ref()
        .is_none_or(|s| s.ids != core.selection || s.rev != rev);
    stale.then(|| core.selection.to_vec())
}

// 縮放是暫態預覽：欄位改動即時套到畫面，確認才寫回 Command；
// 取消要還原原尺寸，所以 ScaleState 留著原始 size/pivot。
pub(super) fn scale_panel_ui(
    state: &mut PanelState,
    core: &PanelCore,
    bbox: Option<BBox>,
    ctx: &Context,
    icons: &Icons,
    stage: Rect,
) -> ScaleExit {
    if !is_open(core) {
        state.scale = None;
        return ScaleExit::None;
    }
    let ids = core.selection.to_vec();
    let rev = core.doc_rev ^ core.unit_rev.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let stale = state
        .scale
        .as_ref()
        .is_none_or(|s| s.ids != ids || s.rev != rev);
    if stale {
        let Some(b) = bbox else {
            return ScaleExit::None;
        };
        let size = [0, 1, 2].map(|a| (b.max[a] - b.min[a]).max(0.0));
        state.scale = Some(ScaleState {
            ids,
            rev,
            size,
            pivot: [
                (b.min[0] + b.max[0]) * 0.5,
                (b.min[1] + b.max[1]) * 0.5,
                b.min[2],
            ],
            uniform: !state.scale_uniform_off,
            factor: [1.0; 3],
            factor_bufs: ["1".into(), "1".into(), "1".into()],
            size_bufs: size.map(|v| core.unit.format_mm(v)),
            focus: true,
        });
    }
    let Some(mut s) = state.scale.take() else {
        return ScaleExit::None;
    };
    let (mut apply, mut cancel) = (false, false);
    let focus = std::mem::take(&mut s.focus);
    bottom_area(ctx, "scale_panel", stage, |ui| {
        panel_title(ui, icons, "scale", core.i18n.t("tool.ctx_scale.label"));
        let before = s.uniform;
        egui::ComboBox::from_id_salt("scale_mode")
            .selected_text(if s.uniform {
                core.i18n.t("panel.scale.uniform")
            } else {
                core.i18n.t("panel.scale.nonuniform")
            })
            .width(70.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.uniform, true, core.i18n.t("panel.scale.uniform"));
                ui.selectable_value(
                    &mut s.uniform,
                    false,
                    core.i18n.t("panel.scale.nonuniform"),
                );
            });
        if before != s.uniform {
            s.factor = [1.0; 3];
            s.factor_bufs = ["1".into(), "1".into(), "1".into()];
            s.size_bufs = s.size.map(|v| core.unit.format_mm(v));
            s.focus = true;
        }
        // 等比時只顯示一組（以高度代表）
        let axes: &[usize] = if s.uniform { &[2] } else { &[0, 1, 2] };
        for (n, &a) in axes.iter().enumerate() {
            ui.vertical(|ui| {
                let mut changed = None;
                ui.horizontal(|ui| {
                    ui.label(if s.uniform {
                        core.i18n.t("panel.scale.factor").to_owned()
                    } else {
                        core.i18n.t_args("panel.scale.axis_factor", &[("axis", ["X", "Y", "Z"][a])])
                    });
                    let (v, r) = live_field(ui, &mut s.factor_bufs[a], 52.0, focus && n == 0);
                    if let Some(v) = v.filter(|v| *v > 0.0) {
                        changed = Some((v, false));
                    }
                    apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
                ui.horizontal(|ui| {
                    ui.label(core.i18n.t([
                        "panel.scale.len_x",
                        "panel.scale.len_y",
                        "panel.scale.len_z",
                    ][a]));
                    let (v, r) =
                        live_field_length(ui, &mut s.size_bufs[a], 52.0, false, core.unit);
                    if let Some(v) = v.filter(|v| *v > 0.0 && s.size[a] > 1e-6) {
                        changed = Some((v / s.size[a], true));
                    }
                    apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    hint_text(ui, core.unit.code());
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
                        s.size_bufs[a] = core.unit.format_mm(s.size[a] * k);
                    }
                }
            });
        }
        hint_text(
            ui,
            core.i18n.t_args(
                "panel.scale.orig_size",
                &[
                    ("x", &core.unit.format_mm(s.size[0])),
                    ("y", &core.unit.format_mm(s.size[1])),
                    ("z", &core.unit.format_mm(s.size[2])),
                    ("unit", core.unit.code()),
                ],
            ),
        );
        apply |= ui
            .add(
                egui::Button::new(
                    RichText::new(core.i18n.t("panel.button.apply")).color(Color32::WHITE),
                )
                .fill(Color32::from_rgb(47, 116, 208)),
            )
            .clicked();
        cancel = ui.button(core.i18n.t("panel.button.cancel")).clicked();
    });
    state.scale_uniform_off = !s.uniform;
    cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if apply && s.factor.iter().any(|f| (f - 1.0).abs() > 1e-6) {
        ScaleExit::Apply(Command::Scale {
            ids: s.ids.clone(),
            factor: s.factor,
            pivot: Some(s.pivot),
        })
    } else if cancel {
        ScaleExit::Cancel
    } else {
        state.scale = Some(s);
        ScaleExit::None
    }
}
