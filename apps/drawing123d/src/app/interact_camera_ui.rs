//! 「鏡頭」的 adapter：面板、存下目前畫面，試看與積木試玩時套用開場鏡頭與限制。
//!
//! 面板開著和試看時，單指（滑鼠左鍵）拖曳就是轉視角，和匯出的 HTML 一樣操作。

use super::interact_record_ui::rig_subjects;
use super::state::App;
use crate::anim_export_ui::ExportFocus;
use crate::interact::camera_panel::{Playing, ShotsCtx, ShotsExit};
use crate::interact::camera_rig::Run;
use eframe::egui::{self, Align2, Color32, Key, Stroke, vec2};
use geom::Vec3 as Point;
use geom::anim::math::M4;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{CameraPose, CameraSetup, CameraShot, FOV_RANGE, Shifts, shown_fov, square_fov};
use glam::{DVec3, Vec3};
use logic_run::CameraOrder;
use play::camera::{Director, EYE_FOV, Stage};
use session::Command;
use std::collections::HashSet;
use std::rc::Rc;
use viewport::{Camera, CameraLock};
use viewport_egui::NavMode;

/// 一幀最多走多久（秒），停頓後才不會跳一大段。
const MAX_DT: f64 = 0.1;

fn to_vec(p: [f64; 3]) -> Vec3 {
    Vec3::from_array(p.map(|v| v as f32))
}

/// 存到 0.0001 mm 就夠，不留單精度的尾數。
fn from_vec(p: Vec3) -> [f64; 3] {
    p.to_array().map(|v| (f64::from(v) * 1e4).round() / 1e4)
}

/// 積木移動鏡頭時要問的場景。
struct Shown<'a> {
    app: &'a App,
    scene: Rc<AnimScene>,
}

impl Stage for Shown<'_> {
    fn scene(&self) -> &AnimScene {
        &self.scene
    }

    fn shot(&self, id: &str) -> Option<&CameraShot> {
        self.app.session.doc.interact.camera.shot(id)
    }

    fn bounds(&self, target: &AnimTarget) -> (Point, Point) {
        let (lo, hi) = self.app.interact_bounds(&self.scene, target);
        (from_vec(lo), from_vec(hi))
    }

    fn world(&self, target: &AnimTarget) -> Option<M4> {
        match &self.app.anim.interact_pose {
            Some(pose) => pose.poses.world(&pose.scene, target),
            // 試看時物件都在原位
            None => self.scene.rest_world(target),
        }
    }
}

impl App {
    pub(crate) fn shots_toggle(&mut self) {
        self.shots.open = !self.shots.open;
        self.shots.preview = None;
        if self.shots.open {
            // 幾個面板在同一個位置，只留一個
            self.interact.open = false;
            self.places.open = false;
            self.figures.open = false;
            self.interact_take_over();
        }
    }

    pub(crate) fn shots_close(&mut self) {
        self.shots.open = false;
        self.shots.preview = None;
    }

    pub(super) fn shots_blocked(&self) -> Option<&'static str> {
        self.interact_blocked().or(self.interact.play().map(|_| "err.interact.playing"))
    }

    /// 左鍵／單指拖曳要不要改成轉視角。
    pub(super) fn shots_nav(&self) -> Option<NavMode> {
        (self.shots.preview.is_some() || self.rig_on() && self.chrome.nav.is_none()).then_some(NavMode::Orbit)
    }

    // ---------- 試看 ----------

    /// 每幀一次：試看或試玩開始時套用開場鏡頭，結束時換回原來的視角。
    pub(super) fn shots_tick(&mut self, ctx: &egui::Context) {
        let stale = self.shots.preview.is_some_and(|rev| rev != self.doc_rev);
        if stale || !self.shots.open || self.interact.busy() || self.interact_blocked().is_some() {
            self.shots.preview = None;
        }
        let blocks = self.interact.play().is_some();
        let wanted = blocks || self.shots.preview.is_some();
        if self.shots.playing.as_ref().is_some_and(|p| !wanted || p.blocks != blocks) {
            self.shots_end();
        }
        if wanted && self.shots.playing.is_none() {
            self.shots_begin(blocks);
        }
        // 傾斜只在編排與播放鏡頭時用
        if !self.shots.open && !self.guide.open && self.shots.playing.is_none() {
            self.camera.roll = 0.0;
        }
        if self.shots.preview.is_some() && self.shots.playing.is_some() {
            let dt = ctx.input(|i| f64::from(i.stable_dt)).min(MAX_DT);
            self.shots_carry(dt);
            self.shots_show();
            self.shots_run(&[], dt);
        }
        if self.shots.playing.as_ref().is_some_and(|p| p.director.playing()) {
            ctx.request_repaint();
        }
        self.shots_fov();
    }

    // ---------- 錄製推著走的物件 ----------

    /// 播放中的錄製把物件推到這一幀的位置；算姿態前呼叫。
    pub(super) fn shots_carry(&mut self, dt: f64) {
        let scene = self.interact_scene();
        if let Some(p) = &mut self.shots.playing {
            p.director.carry(&scene, dt);
        }
    }

    /// 播放中的錄製或控制球把物件推離原位多遠。
    pub(super) fn shots_shifts(&self) -> Shifts {
        if let Some(p) = &self.shots.playing {
            return p.director.shifts().clone();
        }
        let about = self.shots.rig.about.as_ref().filter(|a| a.moved != [0.0; 3] && self.rig_on());
        about.map(|a| (a.target.clone(), a.moved)).into_iter().collect()
    }

    /// 物件被推動時更新畫面；試玩與節點預覽自己會更新。
    pub(super) fn shots_show(&mut self) {
        let shifts = if self.interact.busy() { Shifts::new() } else { self.shots_shifts() };
        let now = (!shifts.is_empty()).then_some((self.doc_rev, shifts));
        if now == self.shots.shown && (now.is_none() || self.anim.interact_pose.is_some()) {
            return;
        }
        self.shots.shown = now;
        if !self.interact.busy() {
            self.interact_refresh();
        }
    }

    /// 試看時從它的眼睛看出去，自己不畫。
    pub(super) fn shots_hides(&self, solid: &str) -> bool {
        self.shots.preview.is_some() && self.shots.hidden.contains(solid)
    }

    fn shots_begin(&mut self, blocks: bool) {
        if !self.session.doc.interact.camera.is_empty() {
            self.shots_open(blocks);
        }
    }

    /// 記下原來的視角，換上開場鏡頭與限制。
    fn shots_open(&mut self, blocks: bool) {
        let setup = &self.session.doc.interact.camera;
        let start = setup.start_shot();
        self.shots.playing = Some(Playing {
            saved: self.camera.clone(),
            rev: self.doc_rev,
            blocks,
            director: Director::new(setup),
        });
        self.camera.anim = None;
        self.camera.roll = start.map_or(0.0, |s| s.roll as f32);
        if let Some(s) = start {
            (self.camera.pos, self.camera.target) = (to_vec(s.pos), to_vec(s.target));
        }
        self.camera.lock = CameraLock { turn: setup.lock_turn, zoom: setup.lock_zoom };
    }

    pub(super) fn shots_end(&mut self) {
        let Some(p) = self.shots.playing.take() else { return };
        if p.rev == self.doc_rev {
            self.camera = p.saved;
        } else {
            // 模型換了，原來的視角不一定還看得到東西
            self.camera.lock = CameraLock::default();
            self.camera.roll = 0.0;
            self.camera.fov_deg = Camera::default().fov_deg;
        }
    }

    /// 視角跟著畫面比例走，轉了螢幕方向也看得到同樣的範圍。
    fn shots_fov(&mut self) {
        self.camera.flat = self.shots.playing.as_ref().map_or((self.shots.open || self.guide.open) && self.shots.flat, |p| p.director.flat);
        let fov = if let Some(p) = &self.shots.playing {
            p.director.fov
        } else if let Some(id) = &self.shots.viewing {
            let fov = self.shot_of(id).map(|s| s.fov);
            if fov.is_none() {
                self.shots.viewing = None;
                self.camera.fov_deg = Camera::default().fov_deg;
            }
            fov
        } else {
            self.shots.rig.first().then_some(EYE_FOV)
        };
        if let Some(fov) = fov {
            self.camera.fov_deg = shown_fov(fov, f64::from(self.last_vp_aspect)) as f32;
        }
    }

    // ---------- 積木移動鏡頭 ----------

    /// 試玩的每一幀：走完進行中的移動，再做積木新交代的事。
    pub(super) fn shots_orders(&mut self, orders: &[CameraOrder], dt: f64) {
        // 文件沒有鏡頭設定時，積木第一次動鏡頭才接手
        if !orders.is_empty() && !self.shots.playing.as_ref().is_some_and(|p| p.blocks) {
            self.shots_end();
            self.shots_open(true);
        }
        self.shots_run(orders, dt);
        self.shots_fov();
    }

    /// 走一幀：播放錄下的移動，或照積木說的移動。
    fn shots_run(&mut self, orders: &[CameraOrder], dt: f64) {
        let from = self.shots_pose();
        let scene = self.interact_scene();
        let Some(mut p) = self.shots.playing.take() else { return };
        let to = p.director.run(from, orders, dt, &Shown { app: self, scene: scene.clone() });
        self.shots.hidden = match p.director.me() {
            Some(me) => {
                let mine = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(me, t));
                mine.map(|t| t.leaf_id().to_owned()).collect()
            }
            None => HashSet::new(),
        };
        self.camera.lock = CameraLock { turn: p.director.lock_turn, zoom: p.director.lock_zoom };
        self.shots.playing = Some(p);
        if !orders.is_empty() {
            self.camera.anim = None;
        }
        // 沒動鏡頭時不寫回，玩家轉到一半的角度才不會被四捨五入
        if to != from {
            (self.camera.pos, self.camera.target) = (to_vec(to.pos), to_vec(to.target));
            self.camera.roll = to.roll as f32;
        }
    }

    /// 正在用第一人稱。
    pub(super) fn shots_walking(&self) -> bool {
        self.shots.playing.as_ref().is_some_and(|p| p.director.walking())
    }

    /// 第一人稱時扮演的物件；它自己不畫，才不會擋住畫面。
    pub(super) fn shots_me(&self) -> Option<&AnimTarget> {
        self.shots.playing.as_ref()?.director.me()
    }

    /// 往鏡頭方向射要用的：眼睛的位置與方向。
    pub(super) fn shots_aim(&self, at: &str) -> (Option<DVec3>, DVec3) {
        let now = self.shots_pose();
        self.shots.playing.as_ref().map_or_else(|| Director::default().aim(&now, at), |p| p.director.aim(&now, at))
    }

    /// 搖桿的（右, 上）照現在的視角換成世界的（X, Y）。
    pub(super) fn shots_ground(&self, stick: [f64; 2]) -> [f64; 2] {
        Director::ground(&self.shots_pose(), stick)
    }

    pub(super) fn shots_pose(&self) -> CameraPose {
        let fov = self.shots.playing.as_ref().and_then(|p| p.director.fov);
        let fov = fov.unwrap_or_else(|| square_fov(f64::from(self.camera.fov_deg), f64::from(self.last_vp_aspect)));
        CameraPose { pos: from_vec(self.camera.pos), target: from_vec(self.camera.target), fov, flat: self.camera.flat, roll: self.camera.roll.into() }
    }

    /// Esc 結束試看。
    pub(super) fn shots_escape(&mut self, ctx: &egui::Context) -> bool {
        let dialog = self.anim_output.anim_export_dialog.is_some();
        let end = self.shots.preview.is_some() && !dialog && ctx.input(|i| i.key_pressed(Key::Escape));
        if end {
            self.shots.preview = None;
        }
        end
    }

    // ---------- 面板 ----------

    pub(super) fn shots_window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if self.shots.preview.is_some() {
            return self.shots_banner_ui(ctx, stage);
        }
        // 解說的步驟在錄或播時，面板沒開也要有按鈕
        if !self.shots.open && !self.guide_running() {
            return;
        }
        self.rig_pad_ui(ctx, stage);
        if self.shots.rig.run.is_some() {
            return self.rig_banner_ui(ctx, stage);
        }
        let blocked = self.shots_blocked();
        let subjects = rig_subjects(&self.interact_scene());
        let tilted = self.camera.roll != 0.0;
        let mut exits = Vec::new();
        ShotsCtx {
            state: &mut self.shots,
            doc: &self.session.doc,
            i18n: &self.i18n,
            blocked,
            subjects,
            tilted,
            exits: &mut exits,
        }
        .window_ui(ctx, stage);
        for exit in exits {
            self.shots_exit(ctx, exit);
        }
    }

    /// 試看時面板收起來，只留結束的按鈕。
    fn shots_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let label = self.tr("panel.interact_camera.stop").to_owned();
        egui::Area::new(egui::Id::unique("interact_camera_stop"))
            .fixed_pos(stage.center_bottom() - vec2(0.0, 16.0))
            .pivot(Align2::CENTER_BOTTOM)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(4.0).show(ui, |ui| {
                    if ui.add(egui::Button::new(label).min_size(vec2(120.0, 40.0))).clicked() {
                        self.shots.preview = None;
                    }
                });
            });
    }

    fn shots_exit(&mut self, ctx: &egui::Context, exit: ShotsExit) {
        match exit {
            ShotsExit::Set(setup) => self.exec(Command::SetInteractCamera { setup }),
            ShotsExit::Capture => self.shots_capture(),
            ShotsExit::Update(id) => {
                let now = self.shot_now(id.clone(), String::new());
                let mut setup = self.session.doc.interact.camera.clone();
                for s in setup.shots.iter_mut().filter(|s| s.id == id) {
                    (s.pos, s.target, s.fov, s.flat, s.roll) = (now.pos, now.target, now.fov, now.flat, now.roll);
                }
                self.exec(Command::SetInteractCamera { setup });
            }
            ShotsExit::Look(id) => {
                if let Some(shot) = self.session.doc.interact.camera.shot(&id).cloned() {
                    self.rig_look(ctx, &shot, false);
                }
            }
            ShotsExit::About(about) => self.rig_choose(ctx, about),
            ShotsExit::Level => self.camera.roll = 0.0,
            ShotsExit::Home => self.rig_home(),
            ShotsExit::Record(into) => self.rig_record(ctx, into),
            ShotsExit::Play(id) => self.rig_play(ctx, &id),
            ShotsExit::Preview => {
                self.interact_take_over();
                self.shots.preview = Some(self.doc_rev);
                ctx.request_repaint();
            }
            ShotsExit::ExportHtml => self.open_anim_export_for(true, None, ExportFocus::Camera),
        }
    }

    /// 目前畫面；正在移動時取移動後的位置。
    pub(super) fn shot_now(&self, id: String, name: String) -> CameraShot {
        let c = &self.camera;
        let (pos, target) = c.anim.as_ref().map_or((c.pos, c.target), |a| (a.to_pos, a.to_target));
        let fov = square_fov(f64::from(c.fov_deg), f64::from(self.last_vp_aspect));
        let fov = ((fov * 1e4).round() / 1e4).clamp(*FOV_RANGE.start(), *FOV_RANGE.end());
        let roll = (f64::from(c.roll) * 1e4).round() / 1e4;
        CameraShot { id, name, pos: from_vec(pos), target: from_vec(target), fov, flat: c.flat, roll, path: None }
    }

    /// 目前畫面，取一個還沒用過的名稱。
    pub(super) fn shot_new(&self, setup: &CameraSetup) -> CameraShot {
        let named = |n: usize| self.tr_args("panel.interact_camera.default_name", &[("n", &n.to_string())]);
        let name = (setup.shots.len() + 1..).map(named).find(|name| setup.shots.iter().all(|s| s.name != *name));
        self.shot_now(doc::new_id("cam"), name.unwrap_or_default())
    }

    fn shots_capture(&mut self) {
        let mut setup = self.session.doc.interact.camera.clone();
        let shot = self.shot_new(&setup);
        let id = shot.id.clone();
        if setup.shots.is_empty() {
            setup.start = Some(id.clone());
        }
        setup.shots.push(shot);
        self.exec(Command::SetInteractCamera { setup });
        self.shots.viewing = Some(id);
    }

    /// 面板開著時標出任何螢幕都看得到的範圍：畫面正中央的正方形。
    pub(super) fn shots_guide(&self, ui: &egui::Ui, rect: egui::Rect) {
        if !self.shots.open && !self.guide_running() || self.shots.preview.is_some() || self.interact.busy() {
            return;
        }
        let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.width().min(rect.height())));
        let line = match self.shots.rig.run {
            Some(Run::Record { .. }) => Stroke::new(4.0, Color32::from_rgb(217, 48, 37)),
            _ => Stroke::new(1.5, Color32::from_rgba_unmultiplied(26, 95, 180, 150)),
        };
        ui.painter().rect_stroke(square, 0.0, line, egui::StrokeKind::Inside);
    }
}

#[cfg(test)]
#[path = "interact_camera_tests.rs"]
mod tests;
