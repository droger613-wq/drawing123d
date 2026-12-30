//! 「人物」的 adapter：面板開關、匯入、選取，以及改動作清單。

use super::state::App;
use crate::interact::figure_panel::{FigureCtx, FigureExit};
use eframe::egui;
use session::Command;

impl App {
    pub(crate) fn figures_toggle(&mut self) {
        self.figures.open = !self.figures.open;
        if self.figures.open {
            // 四個面板在同一個位置，只留一個
            self.interact.open = false;
            self.places.open = false;
            self.shots_close();
            self.interact_take_over();
        }
    }

    pub(super) fn figures_window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.figures.open {
            self.figure_bend();
            return;
        }
        self.figure_rig_check();
        self.figure_motion_check(ctx);
        let bare = self.figure_bare();
        let mut exits = Vec::new();
        FigureCtx {
            bare,
            blocked: self.places_blocked(),
            state: &mut self.figures,
            doc: &self.session.doc,
            i18n: &self.i18n,
            selected: self.session.selection.first().map(String::as_str),
            exits: &mut exits,
        }
        .window_ui(ctx, stage);
        if !self.figures.open {
            self.figures.rig = None;
            self.figures.motion = None;
        }
        self.figure_bend();
        for exit in exits {
            match exit {
                FigureExit::Import => self.import_any(),
                FigureExit::Select(id) => self.session.selection = vec![id],
                FigureExit::RigStart(ids) => self.figure_rig_start(ids),
                FigureExit::RigDone => self.figure_rig_done(),
                FigureExit::RigCancel => self.figures.rig = None,
                FigureExit::AddPreset(id, preset) => self.figure_add_preset(&id, preset),
                FigureExit::MotionStart(id, motion) => self.figure_motion_start(id, motion.as_deref()),
                FigureExit::MotionDone => self.figure_motion_done(),
                FigureExit::MotionCancel => self.figures.motion = None,
                FigureExit::SetRig(rig) => {
                    self.exec(Command::SetRig { rig });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "figure_ui_tests.rs"]
mod tests;
