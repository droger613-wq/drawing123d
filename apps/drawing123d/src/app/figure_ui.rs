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

    fn figure_play(&mut self, figure: &str, motion: &str) {
        let figures = self.session.doc.figures();
        let Some(motion) = figures.iter().find(|f| f.node.id == figure).and_then(|f| f.rig.motion(motion)) else { return };
        if let Err(e) = self.figures.play.start(figure, motion) {
            self.set_err(e);
        }
    }

    fn figure_play_tick(&mut self, ctx: &egui::Context) {
        let figures = self.session.doc.figures();
        self.figures.play.check(|id| figures.iter().find(|f| f.node.id == id).map(|f| f.rig));
        if self.figures.play.bones {
            for f in &figures {
                let skins = self.session.doc.figure_solids(&f.node.id).into_iter().filter_map(|(s, _)| s.skin.as_ref()).collect();
                self.figures.play.find_movers(&f.node.id, f.rig, skins);
            }
        }
        let free = self.places_blocked().is_none();
        if free && self.figures.play.tick(ctx.input(|i| f64::from(i.stable_dt)).min(0.1)) {
            ctx.request_repaint();
        }
    }

    pub(super) fn figures_window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.figures.open {
            self.figures.play.stop_all();
            self.figure_bend();
            return;
        }
        self.figure_rig_check();
        self.figure_motion_check(ctx);
        self.figure_play_tick(ctx);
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
            self.figures.play.stop_all();
        }
        self.figure_bend();
        for exit in exits {
            match exit {
                FigureExit::Import => self.import_any(),
                FigureExit::Select(id) => self.session.selection = vec![id],
                FigureExit::RigStart(ids) => self.figure_rig_start(ids),
                FigureExit::Play(figure, motion) => self.figure_play(&figure, &motion),
                FigureExit::Stop(figure) => self.figures.play.stop(&figure),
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
