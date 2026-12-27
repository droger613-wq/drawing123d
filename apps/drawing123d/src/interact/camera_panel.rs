//! 「鏡頭」面板：存下目前畫面、選開場鏡頭、決定玩家能不能轉動或縮放，並試看。

use super::WIDTH;
use doc::Doc;
use eframe::egui::{self, Align2, Button, RichText, Ui, vec2};
use geom::anim::AnimTarget;
use geom::interact::{CameraMove, CameraPose, CameraSetup, CameraShot, Follow};
use i18n::I18n;
use ui_kit::LIGHT_CAD;
use viewport::Camera;

/// 手指按得到的高度。
const TOUCH: f32 = 32.0;

/// 套用中的開場鏡頭與限制，結束時把原來的視角換回來。
pub(crate) struct Playing {
    pub(crate) saved: Camera,
    /// 開場鏡頭的視角；沒有開場鏡頭時不改。
    pub(crate) fov: Option<f64>,
    pub(crate) flat: bool,
    pub(crate) rev: u64,
    /// 由積木試玩帶起的；否則是鏡頭面板的試看。
    pub(crate) blocks: bool,
    /// 積木正在移動鏡頭。
    pub(crate) moving: Option<CameraMove>,
    /// 積木要鏡頭跟著的物件。
    pub(crate) follow: Option<(AnimTarget, Follow)>,
    /// 第一人稱：鏡頭在 `follow` 那個物件的眼睛上。
    pub(crate) eyes: Option<Eyes>,
}

/// 物件的眼睛。
pub(crate) struct Eyes {
    pub(crate) target: AnimTarget,
    /// 眼睛長在哪個零件上；扮演單一物件時就是它自己。
    pub(crate) body: AnimTarget,
    /// 在 `body` 自己座標裡的位置。
    pub(crate) local: [f64; 3],
    /// 進來之前的視角，離開時退回。
    pub(crate) back: CameraPose,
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
    /// 面板開著時用 2D 看。
    pub(crate) flat: bool,
    /// 面板目前的位置。
    rect: Option<egui::Rect>,
}

pub(crate) enum ShotsExit {
    Set(CameraSetup),
    /// 把目前畫面存成新的鏡頭。
    Capture,
    /// 把這個鏡頭改成目前畫面。
    Update(String),
    Look(String),
    Preview,
    ExportHtml,
}

pub(crate) struct ShotsCtx<'a> {
    pub(crate) state: &'a mut ShotsState,
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    /// 不能存或試看的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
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
        let phone = stage.width() < WIDTH * 1.6;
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
        ui.horizontal_wrapped(|ui| {
            if self.button(ui, free, "panel.interact_camera.capture").clicked() {
                self.exits.push(ShotsExit::Capture);
            }
            if phone {
                self.output_ui(ui, free);
            }
        });
        self.flat_ui(ui, free);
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
        });
        if !viewing {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.button(ui, free && !is_start, "panel.interact_camera.set_start").clicked() {
                self.change(|c| c.start = Some(shot.id.clone()));
            }
            let update = self.button(ui, free, "panel.interact_camera.update");
            if update.on_hover_text(self.tr("panel.interact_camera.update_tip")).clicked() {
                self.exits.push(ShotsExit::Update(shot.id.clone()));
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
