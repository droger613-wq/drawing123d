//! 「沿路徑／面移動」面板：選到的路徑、是否跟著轉、可以走的範圍。

use super::panel::{LIMIT, axis_field};
use super::{InteractCtx, InteractExit, target_name};
use eframe::egui::{RichText, Ui};
use geom::interact::Dof;

impl InteractCtx<'_> {
    pub(super) fn track_ui(&mut self, ui: &mut Ui) {
        let Some(draft) = &self.state.draft else { return };
        let Some(along) = &draft.along else { return };
        let (node, mut follow) = (&draft.node, along.follow);
        let chosen = along.picked.is_some() || node.track.is_some();
        ui.label(RichText::new(target_name(&self.core.scene, &node.target)).strong());
        self.hint(ui, "panel.interact.track_hint");
        ui.separator();
        if !chosen {
            self.hint(ui, "panel.interact.track_none");
        } else {
            if let Some(source) = &node.attach {
                let name = target_name(&self.core.scene, source);
                ui.label(self.core.i18n.t_args("panel.interact.along", &[("name", &name)]));
            }
            let track = node.track.as_ref().map(geom::interact::Track::path_length);
            match track {
                // 圓柱面是一般節點：沿軸滑動與繞軸轉
                None => {
                    self.hint(ui, "panel.interact.track_cylinder");
                    self.dof_row(ui, 2);
                    self.dof_row(ui, 5);
                }
                Some(Some((length, closed))) => self.path_range_ui(ui, length, closed),
                Some(None) => self.hint(ui, "panel.interact.track_surface"),
            }
        }
        let label = self.tr("panel.interact.follow");
        if ui.checkbox(&mut follow, label).on_hover_text(self.tr("panel.interact.follow_tip")).changed() {
            self.exits.push(InteractExit::Follow(follow));
        }
        ui.separator();
        self.finish_ui(ui, (!chosen).then_some("panel.interact.track_none"));
    }

    /// 路徑上可以走的一段；起點是 0。
    fn path_range_ui(&mut self, ui: &mut Ui, length: f64, closed: bool) {
        let (i18n, unit) = (self.core.i18n, self.core.unit);
        let shown = format!("{:.*} {}", unit.decimals(), unit.from_mm(length), unit.code());
        let key = if closed { "panel.interact.track_loop" } else { "panel.interact.track_open" };
        ui.label(RichText::new(i18n.t_args(key, &[("length", &shown)])).size(12.0));
        let Some(node) = self.state.draft.as_mut().map(|d| &mut d.node) else { return };
        let (value, dof) = (node.value[0], &mut node.dofs[0]);
        let full = if closed { Dof::Free } else { Dof::Range { min: 0.0, max: length } };
        let limited = *dof != full;
        ui.horizontal(|ui| {
            if ui.selectable_label(!limited, i18n.t("panel.interact.track_all")).clicked() {
                *dof = full;
            }
            if ui.selectable_label(limited, i18n.t("panel.interact.track_part")).clicked() && !limited {
                // 先給目前位置前後各四分之一，再由使用者調整
                let (lo, hi) = if closed { (-LIMIT, LIMIT) } else { (0.0, length) };
                *dof = Dof::Range { min: (value - length / 4.0).max(lo), max: (value + length / 4.0).min(hi) };
            }
        });
        if let Dof::Range { min, max } = dof
            && limited
        {
            let (lo, hi) = if closed { (-LIMIT, LIMIT) } else { (0.0, length) };
            ui.horizontal(|ui| {
                ui.label(i18n.t("panel.interact.min"));
                if let Some(v) = axis_field(ui, unit, "track_min", 0, *min, lo..=value) {
                    *min = v;
                }
                ui.label(i18n.t("panel.interact.max"));
                if let Some(v) = axis_field(ui, unit, "track_max", 0, *max, value..=hi) {
                    *max = v;
                }
            });
        }
    }
}
