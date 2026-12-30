//! 「鏡頭」面板：存下目前畫面、選開場鏡頭、決定玩家能不能轉動或縮放，並試看。

use super::WIDTH;
use super::camera_rig::{Rig, clock};
use doc::Doc;
use eframe::egui::{self, Align2, Button, Color32, RichText, Ui, vec2};
use geom::anim::AnimTarget;
use geom::interact::{CameraPath, CameraSetup, CameraShot, Shifts};
use i18n::I18n;
use play::camera::Director;
use std::collections::HashSet;
use ui_kit::LIGHT_CAD;
use viewport::Camera;

/// 手指按得到的高度。
const TOUCH: f32 = 32.0;
/// 3D 畫面比這窄就照手機排。
pub(crate) const NARROW: f32 = WIDTH * 1.6;
const RECORD: Color32 = Color32::from_rgb(197, 34, 31);

/// 套用中的開場鏡頭與限制，結束時把原來的視角換回來。
pub(crate) struct Playing {
    pub(crate) saved: Camera,
    pub(crate) rev: u64,
    /// 由積木試玩帶起的；否則是鏡頭面板的試看。
    pub(crate) blocks: bool,
    /// 視角、限制與積木要鏡頭做的事。
    pub(crate) director: Director,
}

#[derive(Default)]
pub(crate) struct ShotsState {
    pub(crate) open: bool,
    /// 正在看的鏡頭 id。
    pub(crate) viewing: Option<String>,
    /// 改名中的鏡頭 id 與輸入內容。
    pub(crate) rename: Option<(String, String)>,
    /// 試看開始時的文件版次；沒在試看時是 `None`。
    pub(crate) preview: Option<u64>,
    pub(crate) playing: Option<Playing>,
    /// 從它的眼睛看出去時，它自己的各個零件。
    pub(crate) hidden: HashSet<String>,
    /// 畫面上物件被推離原位多遠，以及那時的文件版次；都在原位時是 `None`。
    pub(crate) shown: Option<(u64, Shifts)>,
    /// 面板開著時用 2D 看。
    pub(crate) flat: bool,
    /// 控制球、錄製與播放。
    pub(crate) rig: Rig,
    /// 面板目前的位置。
    pub(crate) rect: Option<egui::Rect>,
}

pub(crate) enum ShotsExit {
    Set(CameraSetup),
    /// 把目前畫面存成新的鏡頭。
    Capture,
    /// 把這個鏡頭改成目前畫面。
    Update(String),
    Look(String),
    /// 換主角；`true` 是第一人稱，`None` 是全域。
    About(Option<(AnimTarget, bool)>),
    /// 傾斜歸零。
    Level,
    /// 被推走的物件回到模型裡的位置。
    Home,
    /// 開始錄；`None` 錄成新的鏡頭。
    Record(Option<String>),
    Play(String),
    Preview,
    ExportHtml,
}

pub(crate) struct ShotsCtx<'a> {
    pub(crate) state: &'a mut ShotsState,
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    /// 不能存或試看的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
    /// 可以當主角的物件。
    pub(crate) subjects: Vec<(String, AnimTarget)>,
    /// 畫面目前有傾斜。
    pub(crate) tilted: bool,
    pub(crate) exits: &'a mut Vec<ShotsExit>,
}

impl ShotsCtx<'_> {
    fn tr(&self, key: &str) -> String {
        self.i18n.t(key).to_owned()
    }

    fn hint(&self, ui: &mut Ui, key: &str) {
        ui.label(RichText::new(self.i18n.t(key)).color(LIGHT_CAD.muted).size(12.0));
    }

    fn button(&self, ui: &mut Ui, on: bool, key: &str) -> egui::Response {
        ui.add_enabled(on, Button::new(self.i18n.t(key)).min_size(vec2(0.0, TOUCH)))
    }

    fn setup(&self) -> &CameraSetup {
        &self.doc.interact.camera
    }

    fn change(&mut self, f: impl FnOnce(&mut CameraSetup)) {
        let mut setup = self.setup().clone();
        f(&mut setup);
        self.exits.push(ShotsExit::Set(setup));
    }

    pub(crate) fn window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let mut open = true;
        // 手機上放在下方並排得精簡，看得到上半部的畫面
        let phone = stage.width() < NARROW;
        if phone && self.turning(ctx, stage) {
            return;
        }
        let (pivot, at) = if phone {
            (Align2::LEFT_BOTTOM, stage.left_bottom() + vec2(8.0, -8.0))
        } else {
            (Align2::LEFT_TOP, stage.left_top() + vec2(14.0, 14.0))
        };
        let shown = egui::Window::new(self.tr("panel.interact_camera.title"))
            .id(egui::Id::unique("interact_camera_window"))
            .open(&mut open)
            .pivot(pivot)
            .default_pos(at)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(WIDTH.min(stage.width() - 40.0));
                self.body_ui(ui, phone);
            });
        self.state.rect = shown.map(|w| w.response.rect);
        self.state.open = open;
    }

    /// 手指正在畫面上拖曳：面板先收起，才看得到整個畫面。
    fn turning(&self, ctx: &egui::Context, stage: egui::Rect) -> bool {
        let from = ctx.input(|i| i.pointer.press_origin().filter(|_| i.pointer.is_decidedly_dragging()));
        from.is_some_and(|p| stage.contains(p) && !self.state.rect.is_some_and(|r| r.contains(p)))
    }

    fn body_ui(&mut self, ui: &mut Ui, phone: bool) {
        let free = self.blocked.is_none();
        let doc = self.doc;
        let shots = &doc.interact.camera.shots;
        self.about_ui(ui, free);
        ui.horizontal_wrapped(|ui| {
            self.record_button(ui, free, "panel.interact_camera.record", None);
            if self.button(ui, free, "panel.interact_camera.capture").clicked() {
                self.exits.push(ShotsExit::Capture);
            }
            if phone {
                self.output_ui(ui, free);
            }
        });
        self.view_ui(ui, free);
        if !phone || shots.is_empty() || self.blocked.is_some() {
            self.hint(ui, self.blocked.unwrap_or("panel.interact_camera.capture_hint"));
        }
        if !phone {
            ui.separator();
        }
        if shots.is_empty() && !phone {
            self.hint(ui, "panel.interact_camera.empty");
        }
        let height = if phone { 110.0 } else { 220.0 };
        egui::ScrollArea::vertical().id_salt("interact_shots").max_height(height).show(ui, |ui| {
            for shot in shots {
                ui.push_id(&shot.id, |ui| self.shot_ui(ui, shot, free));
            }
        });
        if !shots.is_empty() && doc.interact.camera.start.is_none() {
            self.hint(ui, "panel.interact_camera.no_start");
        }
        ui.separator();
        self.locks_ui(ui);
        if !phone {
            ui.separator();
            ui.horizontal_wrapped(|ui| self.output_ui(ui, free));
        }
    }

    /// 以誰為主：全域，或某個物件的第一、第三人稱。
    fn about_ui(&mut self, ui: &mut Ui, free: bool) {
        let now = self.state.rig.about.as_ref().map(|a| (a.target.clone(), a.first));
        let none = self.tr("panel.interact_camera.about_none");
        let shown = |target: &AnimTarget| self.subjects.iter().find(|(_, t)| t == target).map(|(name, _)| name.clone());
        let shown = now.as_ref().and_then(|(target, _)| shown(target)).unwrap_or_else(|| none.clone());
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.label(self.i18n.t("panel.interact_camera.about")).on_hover_text(self.i18n.t("panel.interact_camera.about_tip"));
            ui.add_enabled_ui(free, |ui| {
                egui::ComboBox::from_id_salt("interact_camera_about").width(200.0).selected_text(shown).show_ui(ui, |ui| {
                    if ui.selectable_label(now.is_none(), none).clicked() {
                        pick = Some(None);
                    }
                    let first = now.as_ref().is_some_and(|(_, first)| *first);
                    for (name, target) in &self.subjects {
                        let on = now.as_ref().is_some_and(|(t, _)| t == target);
                        if ui.push_id(target, |ui| ui.selectable_label(on, name.as_str())).inner.clicked() {
                            pick = Some(Some((target.clone(), first)));
                        }
                    }
                });
            });
        });
        if let Some((target, now_first)) = now {
            ui.horizontal(|ui| {
                for (first, key) in [(true, "panel.interact_camera.first"), (false, "panel.interact_camera.third")] {
                    let button = Button::selectable(now_first == first, self.i18n.t(key)).min_size(vec2(0.0, TOUCH));
                    let tip = self.tr(&format!("{key}_tip"));
                    if ui.add_enabled(free, button).on_hover_text(tip).clicked() && now_first != first {
                        pick = Some(Some((target.clone(), first)));
                    }
                }
            });
        }
        if let Some(about) = pick {
            self.exits.push(ShotsExit::About(about));
        }
    }

    fn record_button(&mut self, ui: &mut Ui, free: bool, key: &str, into: Option<&str>) {
        let text = RichText::new(self.i18n.t(key)).color(RECORD).strong();
        let button = Button::new(text).stroke(egui::Stroke::new(1.0, RECORD)).min_size(vec2(0.0, TOUCH));
        if ui.add_enabled(free, button).on_hover_text(self.i18n.t("panel.interact_camera.record_tip")).clicked() {
            self.exits.push(ShotsExit::Record(into.map(str::to_owned)));
        }
    }

    /// 移動速度、2D 與擺正。
    fn view_ui(&mut self, ui: &mut Ui, free: bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.label(self.i18n.t("panel.interact_camera.speed"));
            let slider = egui::Slider::new(&mut self.state.rig.speed, 0.2..=3.0).logarithmic(true).show_value(false);
            ui.add_enabled(free, slider).on_hover_text(self.i18n.t("panel.interact_camera.speed_tip"));
            if self.tilted && self.button(ui, free, "panel.interact_camera.level").clicked() {
                self.exits.push(ShotsExit::Level);
            }
            let pushed = self.state.rig.about.as_ref().is_some_and(|a| a.moved != [0.0; 3]);
            if pushed && self.button(ui, free, "panel.interact_camera.home").clicked() {
                self.exits.push(ShotsExit::Home);
            }
        });
        ui.add_enabled(free, egui::Checkbox::new(&mut self.state.rig.pad.roll, self.i18n.t("panel.interact_camera.roll")))
            .on_hover_text(self.i18n.t("panel.interact_camera.roll_tip"));
        self.flat_ui(ui, free && !self.state.rig.first());
    }

    /// 用 2D 看，存鏡頭時一起記下。
    fn flat_ui(&mut self, ui: &mut Ui, free: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.spacing_mut().icon_width = 20.0;
            let check = egui::Checkbox::new(&mut self.state.flat, self.i18n.t("panel.interact_camera.flat"));
            ui.add_enabled(free, check)
                .on_hover_text(self.i18n.t("panel.interact_camera.flat_tip"))
                .on_disabled_hover_text(self.i18n.t(self.blocked.unwrap_or("panel.interact_camera.flat_tip")));
        });
    }

    /// 試看與匯出。
    fn output_ui(&mut self, ui: &mut Ui, free: bool) {
        let used = !self.setup().is_empty();
        let try_it = self
            .button(ui, free && used, "panel.interact_camera.preview")
            .on_hover_text(self.tr("panel.interact_camera.preview_tip"))
            .on_disabled_hover_text(self.tr(self.blocked.unwrap_or("panel.interact_camera.nothing")));
        if try_it.clicked() {
            self.exits.push(ShotsExit::Preview);
        }
        let export = self
            .button(ui, used, "panel.interact_camera.export")
            .on_hover_text(self.tr("panel.interact_camera.export_tip"))
            .on_disabled_hover_text(self.tr("panel.interact_camera.nothing"));
        if export.clicked() {
            self.exits.push(ShotsExit::ExportHtml);
        }
    }

    fn shot_ui(&mut self, ui: &mut Ui, shot: &CameraShot, free: bool) {
        if self.state.rename.as_ref().is_some_and(|(id, _)| *id == shot.id) {
            self.rename_ui(ui, shot);
            return;
        }
        let viewing = self.state.viewing.as_ref() == Some(&shot.id);
        let is_start = self.setup().start.as_ref() == Some(&shot.id);
        ui.horizontal(|ui| {
            let name = Button::selectable(viewing, shot.name.as_str()).min_size(vec2(0.0, TOUCH));
            if ui.add_enabled(free, name).on_hover_text(self.tr("panel.interact_camera.look_tip")).clicked() {
                self.exits.push(ShotsExit::Look(shot.id.clone()));
            }
            if is_start {
                ui.label(RichText::new(self.tr("panel.interact_camera.is_start")).color(LIGHT_CAD.accent).size(12.0));
            }
            if let Some(path) = &shot.path {
                ui.label(RichText::new(self.length(path)).color(LIGHT_CAD.muted).size(12.0));
                if self.button(ui, free, "panel.interact_camera.play").clicked() {
                    self.exits.push(ShotsExit::Play(shot.id.clone()));
                }
            }
        });
        if !viewing {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.button(ui, free && !is_start, "panel.interact_camera.set_start").clicked() {
                self.change(|c| c.start = Some(shot.id.clone()));
            }
            // 錄好的只能重錄：改起點會讓整段接不起來
            let (key, still) = match shot.path {
                Some(_) => ("panel.interact_camera.record_again", false),
                None => ("panel.interact_camera.record_here", true),
            };
            self.record_button(ui, free, key, Some(&shot.id));
            if still {
                let update = self.button(ui, free, "panel.interact_camera.update");
                if update.on_hover_text(self.tr("panel.interact_camera.update_tip")).clicked() {
                    self.exits.push(ShotsExit::Update(shot.id.clone()));
                }
            }
            if self.button(ui, true, "panel.interact_camera.rename").clicked() {
                self.state.rename = Some((shot.id.clone(), shot.name.clone()));
            }
            if self.button(ui, true, "panel.interact_camera.delete").clicked() {
                self.change(|c| {
                    c.shots.retain(|s| s.id != shot.id);
                    // 開場的刪掉後換成清單第一個
                    if is_start {
                        c.start = c.shots.first().map(|s| s.id.clone());
                    }
                });
            }
        });
    }

    /// 多長、以誰為主。
    fn length(&self, path: &CameraPath) -> String {
        let time = clock(path.secs());
        let Some(about) = &path.about else { return time };
        let who = self.subjects.iter().find(|(_, t)| geom::interact::object_id(t) == about.object);
        let view = self.tr(if about.first { "panel.interact_camera.first" } else { "panel.interact_camera.third" });
        who.map_or(time.clone(), |(name, _)| format!("{time} · {name} · {view}"))
    }

    fn rename_ui(&mut self, ui: &mut Ui, shot: &CameraShot) {
        let Some((_, text)) = &mut self.state.rename else { return };
        let r = ui.add(egui::TextEdit::singleline(text).desired_width(200.0).min_size(vec2(0.0, TOUCH)));
        if !r.lost_focus() {
            r.request_focus();
            return;
        }
        let name = text.trim().to_owned();
        self.state.rename = None;
        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if !cancelled && !name.is_empty() && name != shot.name {
            self.change(|c| c.shots.iter_mut().filter(|s| s.id == shot.id).for_each(|s| s.name.clone_from(&name)));
        }
    }

    fn locks_ui(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(self.tr("panel.interact_camera.player")).strong());
        let (mut turn, mut zoom) = (!self.setup().lock_turn, !self.setup().lock_zoom);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.spacing_mut().icon_width = 20.0;
            if ui.checkbox(&mut turn, self.tr("panel.interact_camera.turn")).changed() {
                self.change(|c| c.lock_turn = !turn);
            }
            if ui.checkbox(&mut zoom, self.tr("panel.interact_camera.zoom")).changed() {
                self.change(|c| c.lock_zoom = !zoom);
            }
        });
    }
}
