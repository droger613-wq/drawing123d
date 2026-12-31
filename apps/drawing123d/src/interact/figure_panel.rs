//! 「人物」面板：目前場景有哪些人物，以及每個人物的動作清單。

use super::WIDTH;
use super::camera_panel::NARROW;
use super::figure_motion::MotionDraft;
use super::figure_motion_panel::time_slider;
use super::figure_play::FigurePlay;
use super::figure_rig::RigDraft;
use doc::{Doc, Figure};
use eframe::egui::{self, Align2, Button, Checkbox, RichText, TextEdit, Ui, vec2};
use geom::figure::{Body, Preset, Rig};
use i18n::I18n;
use ui_kit::LIGHT_CAD;

/// 手指按得到的高度。
pub(super) const TOUCH: f32 = 32.0;

#[derive(Default)]
pub(crate) struct FigureState {
    pub(crate) open: bool,
    /// 改名中的（人物, 動作）與輸入內容。
    name: Option<((String, String), String)>,
    /// 正在擺的骨架。
    pub(crate) rig: Option<RigDraft>,
    /// 正在做的動作。
    pub(crate) motion: Option<MotionDraft>,
    pub(crate) play: FigurePlay,
}

pub(crate) enum FigureExit {
    Import,
    /// 在 3D 畫面選取這個人物。
    Select(String),
    SetRig(Rig),
    /// 播放：人物、動作。
    Play(String, String),
    Stop(String),
    /// 替這些物件裝骨架，或調整裝好的。
    RigStart(Vec<String>),
    RigDone,
    /// 加內建動作：人物、動作。
    AddPreset(String, Preset),
    /// 自己擺動作：人物、要改的動作（沒有就是新的）。
    MotionStart(String, Option<String>),
    MotionDone,
    MotionCancel,
    RigCancel,
}

pub(crate) struct FigureCtx<'a> {
    pub(crate) state: &'a mut FigureState,
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    /// 3D 畫面選取的物件；選到的人物展開。
    pub(crate) selected: Option<&'a str>,
    /// 選取的物件裡可以裝骨架的；空的就是不行。
    pub(crate) bare: Vec<String>,
    /// 不能改的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
    pub(crate) exits: &'a mut Vec<FigureExit>,
}

impl FigureCtx<'_> {
    pub(super) fn hint(&self, ui: &mut Ui, key: &str) {
        ui.label(RichText::new(self.i18n.t(key)).color(LIGHT_CAD.muted).size(12.0));
    }

    pub(crate) fn window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let mut open = true;
        // 手機上放在下方，看得到上半部的畫面
        let phone = stage.width() < NARROW;
        let (pivot, at) = if phone {
            (Align2::LEFT_BOTTOM, stage.left_bottom() + vec2(8.0, -8.0))
        } else {
            (Align2::LEFT_TOP, stage.left_top() + vec2(14.0, 14.0))
        };
        let height = if phone { stage.height() * 0.45 } else { (stage.height() - 120.0).max(200.0) };
        egui::Window::new(self.i18n.t("panel.figure.title"))
            .id(egui::Id::unique("figure_window"))
            .open(&mut open)
            .pivot(pivot)
            .default_pos(at)
            .default_height(height + 40.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(WIDTH.min(stage.width() - 40.0));
                egui::ScrollArea::vertical().id_salt("figures").max_height(height).show(ui, |ui| self.body_ui(ui));
            });
        self.state.open = open;
    }

    fn body_ui(&mut self, ui: &mut Ui) {
        let free = self.blocked.is_none();
        if let Some(mut draft) = self.state.rig.take() {
            ui.add_enabled_ui(free, |ui| self.rig_ui(ui, &mut draft));
            self.state.rig = Some(draft);
            return;
        }
        if let Some(mut draft) = self.state.motion.take() {
            ui.add_enabled_ui(free, |ui| self.motion_ui(ui, &mut draft));
            self.state.motion = Some(draft);
            return;
        }
        let import = Button::new(self.i18n.t("panel.figure.import")).min_size(vec2(0.0, TOUCH));
        if ui.add_enabled(free, import).on_hover_text(self.i18n.t("panel.figure.import_tip")).clicked() {
            self.exits.push(FigureExit::Import);
        }
        let add = Button::new(self.i18n.t("panel.figure_rig.add")).min_size(vec2(0.0, TOUCH));
        let ready = free && !self.bare.is_empty();
        if ui.add_enabled(ready, add).on_hover_text(self.i18n.t("panel.figure_rig.add_tip")).clicked() {
            self.exits.push(FigureExit::RigStart(self.bare.clone()));
        }
        let doc = self.doc;
        let figures = doc.figures();
        let hint = if figures.is_empty() { "panel.figure.empty" } else { "panel.figure.hint" };
        self.hint(ui, self.blocked.unwrap_or(hint));
        if !figures.is_empty() {
            let bones = Checkbox::new(&mut self.state.play.bones, self.i18n.t("panel.figure.bones"));
            ui.add_enabled(free, bones);
        }
        for f in figures {
            ui.separator();
            ui.push_id(&f.node.id, |ui| self.figure_ui(ui, f, free));
        }
    }

    fn figure_ui(&mut self, ui: &mut Ui, f: Figure, free: bool) {
        let on = self.selected == Some(f.node.id.as_str());
        let row = Button::selectable(on, f.node.name.as_str()).min_size(vec2(ui.available_width(), TOUCH));
        if ui.add_enabled(free, row).clicked() && !on {
            self.exits.push(FigureExit::Select(f.node.id.clone()));
        }
        let (bones, motions) = (f.rig.bones.len().to_string(), f.rig.motions.len().to_string());
        let text = self.i18n.t_args("panel.figure.counts", &[("bones", &bones), ("motions", &motions)]);
        ui.label(RichText::new(text).color(LIGHT_CAD.muted).size(12.0));
        // 只有這裡裝的人形骨架能調整和做動作
        let own = self.doc.get(&f.node.id).is_some() && Body::of(f.rig).is_some();
        if on && free && own {
            let edit = Button::new(self.i18n.t("panel.figure_rig.edit")).min_size(vec2(0.0, TOUCH));
            if ui.add(edit).clicked() {
                self.exits.push(FigureExit::RigStart(vec![f.node.id.clone()]));
            }
            self.add_motion_ui(ui, &f.node.id);
        }
        if on && free {
            self.motions_ui(ui, f, own);
        }
    }

    fn motions_ui(&mut self, ui: &mut Ui, f: Figure, own: bool) {
        for (at, m) in f.rig.motions.iter().enumerate() {
            let mut change = None;
            ui.push_id(&m.id, |ui| {
                ui.horizontal(|ui| {
                    if let Some(name) = self.name_ui(ui, (&f.node.id, &m.id), &m.name, own) {
                        change = Some(Some(name));
                    }
                    let secs = format!("{:.1}", m.secs);
                    ui.label(self.i18n.t_args("panel.figure.secs", &[("n", &secs)]));
                    self.play_ui(ui, &f.node.id, &m.id);
                    let edit = Button::new(self.i18n.t("panel.figure_motion.edit")).min_size(vec2(0.0, TOUCH));
                    if own && ui.add(edit).clicked() {
                        self.exits.push(FigureExit::MotionStart(f.node.id.clone(), Some(m.id.clone())));
                    }
                    let delete = Button::new(self.i18n.t("panel.figure.delete")).min_size(vec2(0.0, TOUCH));
                    if ui.add(delete).clicked() {
                        change = Some(None);
                    }
                });
                self.time_ui(ui, &f.node.id, &m.id);
            });
            let Some(change) = change else { continue };
            let mut rig = f.rig.clone();
            match change {
                Some(name) => rig.motions[at].name = name,
                None => {
                    rig.motions.remove(at);
                }
            }
            self.exits.push(FigureExit::SetRig(rig));
        }
    }

    fn play_ui(&mut self, ui: &mut Ui, figure: &str, motion: &str) {
        let on = self.state.play.of(figure, motion).is_some();
        let key = if on { "panel.figure.stop" } else { "panel.figure.play" };
        if ui.add(Button::new(self.i18n.t(key)).selected(on).min_size(vec2(0.0, TOUCH))).clicked() {
            let figure = figure.to_owned();
            self.exits.push(if on { FigureExit::Stop(figure) } else { FigureExit::Play(figure, motion.to_owned()) });
        }
    }

    /// 播放中的動作：暫停，或拖到想看的時間。
    fn time_ui(&mut self, ui: &mut Ui, figure: &str, motion: &str) {
        let Some(p) = self.state.play.of(figure, motion) else { return };
        ui.horizontal(|ui| {
            let key = if p.paused { "panel.figure.resume" } else { "panel.figure_motion.pause" };
            if ui.add(Button::new(self.i18n.t(key)).min_size(vec2(0.0, TOUCH))).clicked() {
                p.paused = !p.paused;
            }
            let secs = p.secs();
            if time_slider(ui, &mut p.at, secs) {
                p.paused = true;
            }
        });
    }

    /// 動作名稱；改好離開時回傳新的。
    fn name_ui(&mut self, ui: &mut Ui, key: (&str, &str), name: &str, own: bool) -> Option<String> {
        let typing = self.state.name.as_ref().filter(|((f, m), _)| (f.as_str(), m.as_str()) == key);
        let mut text = typing.map_or_else(|| name.to_owned(), |n| n.1.clone());
        let r = ui.add(TextEdit::singleline(&mut text).vertical_align(egui::Align::Center).desired_width(if own { 110.0 } else { 150.0 }).min_size(vec2(0.0, TOUCH)));
        if r.has_focus() {
            self.state.name = Some(((key.0.to_owned(), key.1.to_owned()), text));
            return None;
        }
        if !r.lost_focus() {
            return None;
        }
        self.state.name = None;
        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
        Some(text.trim().to_owned()).filter(|t| !cancelled && !t.is_empty() && t != name)
    }
}
