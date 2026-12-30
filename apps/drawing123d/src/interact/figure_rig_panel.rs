//! 「人物」面板裡裝骨架的那一段。

use super::figure_panel::{FigureCtx, FigureExit, TOUCH};
use super::figure_rig::RigDraft;
use eframe::egui::{Button, CollapsingHeader, ComboBox, RichText, Ui, vec2};
use geom::figure::Role;
use i18n::I18n;

/// 順序同 [`Role::ALL`]。
const BONES: [&str; Role::ALL.len()] = [
    "panel.figure_rig.hips",
    "panel.figure_rig.chest",
    "panel.figure_rig.head",
    "panel.figure_rig.left_upper_arm",
    "panel.figure_rig.left_forearm",
    "panel.figure_rig.left_hand",
    "panel.figure_rig.right_upper_arm",
    "panel.figure_rig.right_forearm",
    "panel.figure_rig.right_hand",
    "panel.figure_rig.left_thigh",
    "panel.figure_rig.left_shin",
    "panel.figure_rig.left_foot",
    "panel.figure_rig.right_thigh",
    "panel.figure_rig.right_shin",
    "panel.figure_rig.right_foot",
];

pub(super) fn bone(i18n: &I18n, role: Role) -> &str {
    i18n.t(BONES[role as usize])
}

impl FigureCtx<'_> {
    pub(super) fn rig_ui(&mut self, ui: &mut Ui, draft: &mut RigDraft) {
        let i18n = self.i18n;
        ui.label(RichText::new(i18n.t("panel.figure_rig.title")).strong());
        self.hint(ui, self.blocked.unwrap_or("panel.figure_rig.hint"));
        ui.checkbox(&mut draft.both, i18n.t("panel.figure_rig.both"));
        ui.horizontal_wrapped(|ui| {
            let button = |key: &str| Button::new(i18n.t(key)).min_size(vec2(0.0, TOUCH));
            if ui.add(button("panel.figure_rig.done")).clicked() {
                self.exits.push(FigureExit::RigDone);
            }
            if ui.add(button("panel.figure_rig.cancel")).clicked() {
                self.exits.push(FigureExit::RigCancel);
            }
            if ui.add(button("panel.figure_rig.again")).on_hover_text(i18n.t("panel.figure_rig.again_tip")).clicked() {
                draft.guess_again();
            }
        });
        ui.separator();
        CollapsingHeader::new(i18n.t("panel.figure_rig.parts")).id_salt("figure_parts").show(ui, |ui| {
            self.hint(ui, "panel.figure_rig.parts_hint");
            for i in 0..draft.parts.len() {
                part_ui(i18n, ui, draft, i);
            }
        });
    }
}

/// 一個物件跟著哪根骨頭。
fn part_ui(i18n: &I18n, ui: &mut Ui, draft: &mut RigDraft, i: usize) {
    let part = &draft.parts[i];
    let mut role = draft.fixed.get(&part.id).copied();
    ui.push_id(i, |ui| {
        ui.horizontal(|ui| {
            let shown = role.map_or(i18n.t("panel.figure_rig.auto"), |r| bone(i18n, r));
            ComboBox::from_id_salt("bone").selected_text(shown).width(110.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut role, None, i18n.t("panel.figure_rig.auto"));
                for r in Role::ALL {
                    ui.selectable_value(&mut role, Some(r), bone(i18n, r));
                }
            });
            ui.label(&part.name);
        });
    });
    match role {
        Some(r) => draft.fixed.insert(part.id.clone(), r),
        None => draft.fixed.remove(&part.id),
    };
}
