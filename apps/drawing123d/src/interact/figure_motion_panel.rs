//! 「人物」面板裡加動作、自己擺動作的那一段。

use super::figure_motion::MotionDraft;
use super::figure_panel::{FigureCtx, FigureExit, TOUCH};
use super::figure_rig_panel::bone;
use eframe::egui::containers::menu::MenuButton;
use eframe::egui::{Align, Button, DragValue, RichText, Slider, TextEdit, Ui, vec2};
use geom::figure::Preset;

/// 順序同 [`Preset::ALL`]。
pub(crate) const PRESETS: [&str; Preset::ALL.len()] = [
    "panel.figure_motion.preset_stand",
    "panel.figure_motion.preset_walk",
    "panel.figure_motion.preset_run",
    "panel.figure_motion.preset_wave",
    "panel.figure_motion.preset_nod",
    "panel.figure_motion.preset_reach",
    "panel.figure_motion.preset_pick_up",
    "panel.figure_motion.preset_sit",
];
/// 動作最長（秒）。
const LONGEST: f64 = 60.0;

/// 拖動作的時間；回傳有沒有真的拖。拉桿自己會四捨五入，不能算成拖過，不然一播就停。
pub(super) fn time_slider(ui: &mut Ui, at: &mut f64, secs: f64) -> bool {
    let shown = ((*at * 100.0).round() / 100.0).min(secs);
    let mut to = shown;
    ui.add(Slider::new(&mut to, 0.0..=secs).max_decimals(2));
    let moved = (to - shown).abs() > 0.006;
    if moved {
        *at = to;
    }
    moved
}

impl FigureCtx<'_> {
    /// 加內建的動作或自己擺一段。
    pub(super) fn add_motion_ui(&mut self, ui: &mut Ui, figure: &str) {
        let i18n = self.i18n;
        let add = Button::new(i18n.t("panel.figure_motion.add")).min_size(vec2(0.0, TOUCH));
        MenuButton::from_button(add).ui(ui, |ui| {
            let item = |key: &'static str| Button::new(i18n.t(key)).min_size(vec2(120.0, TOUCH));
            for (preset, key) in Preset::ALL.into_iter().zip(PRESETS) {
                if ui.add(item(key)).clicked() {
                    self.exits.push(FigureExit::AddPreset(figure.to_owned(), preset));
                    ui.close();
                }
            }
            ui.separator();
            if ui.add(item("panel.figure_motion.own")).clicked() {
                self.exits.push(FigureExit::MotionStart(figure.to_owned(), None));
                ui.close();
            }
        });
    }

    pub(super) fn motion_ui(&mut self, ui: &mut Ui, draft: &mut MotionDraft) {
        let i18n = self.i18n;
        let button = |key: &'static str| Button::new(i18n.t(key)).min_size(vec2(0.0, TOUCH));
        ui.label(RichText::new(i18n.t("panel.figure_motion.title")).strong());
        ui.add(TextEdit::singleline(&mut draft.name).vertical_align(Align::Center).min_size(vec2(0.0, TOUCH)));
        self.hint(ui, self.blocked.unwrap_or("panel.figure_motion.hint"));
        ui.horizontal(|ui| {
            let play = if draft.playing { "panel.figure_motion.pause" } else { "panel.figure_motion.play" };
            if ui.add(button(play)).clicked() {
                draft.playing = !draft.playing;
            }
            ui.label(i18n.t("panel.figure_motion.secs"));
            let shortest = draft.shortest();
            ui.add(DragValue::new(&mut draft.secs).speed(0.05).range(shortest..=LONGEST).max_decimals(2));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.figure_motion.at"));
            let secs = draft.secs;
            if time_slider(ui, &mut draft.at, secs) {
                draft.playing = false;
            }
        });
        ui.label(i18n.t("panel.figure_motion.keys"));
        let now = draft.key();
        ui.horizontal_wrapped(|ui| {
            for (i, t) in draft.times().collect::<Vec<_>>().into_iter().enumerate() {
                if ui.add(Button::selectable(now == Some(i), format!("{t:.2}")).min_size(vec2(0.0, TOUCH))).clicked() {
                    (draft.at, draft.playing) = (t, false);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(now.is_some() && draft.times().count() > 1, button("panel.figure_motion.remove")).clicked() {
                draft.remove_key();
            }
            if ui.add(button("panel.figure_motion.loop")).on_hover_text(i18n.t("panel.figure_motion.loop_tip")).clicked() {
                draft.close_loop();
            }
        });
        ui.separator();
        self.pose_ui(ui, draft);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add(button("panel.figure_motion.done")).clicked() {
                self.exits.push(FigureExit::MotionDone);
            }
            if ui.add(button("panel.figure_motion.cancel")).clicked() {
                self.exits.push(FigureExit::MotionCancel);
            }
        });
    }

    fn pose_ui(&self, ui: &mut Ui, draft: &mut MotionDraft) {
        let i18n = self.i18n;
        match draft.role() {
            Some(role) => ui.label(i18n.t_args("panel.figure_motion.bone", &[("name", bone(i18n, role))])),
            None => ui.label(i18n.t("panel.figure_motion.no_bone")),
        };
        let reset = Button::new(i18n.t("panel.figure_motion.reset")).min_size(vec2(0.0, TOUCH));
        if ui.add_enabled(draft.bone.is_some(), reset).clicked() {
            draft.reset_bone();
        }
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.figure_motion.down"));
            let mut by = draft.height();
            if ui.add(DragValue::new(&mut by).speed(2.0).suffix(" mm").max_decimals(1)).changed() {
                draft.playing = false;
                draft.set_height(by);
            }
        });
    }
}

#[cfg(test)]
#[path = "figure_motion_panel_tests.rs"]
mod tests;
