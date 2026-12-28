//! 「鏡頭」的 adapter：面板、存下目前畫面，試看與積木試玩時套用開場鏡頭與限制。
//!
//! 面板開著和試看時，單指（滑鼠左鍵）拖曳就是轉視角，和匯出的 HTML 一樣操作。

use super::state::App;
use crate::anim_export_ui::ExportFocus;
use crate::interact::camera_panel::{Eyes, Playing, ShotsCtx, ShotsExit};
use eframe::egui::{self, Align2, Color32, Key, Stroke, vec2};
use geom::anim::AnimTarget;
use geom::interact::{
    CameraMove, CameraPose, CameraShot, FOV_RANGE, Follow, FollowSide, shown_fov, square_fov, step_back,
    stick_on_ground,
};
use glam::{DMat4, DVec3, Vec3};
use logic_run::CameraOrder;
use session::Command;
use viewport::{Camera, CameraAnim, CameraLock};
use viewport_egui::NavMode;

const LOOK_SECS: f64 = 0.4;
/// 一次拉近拉遠的範圍，和 `tools/glb-viewer/src/camera.js` 相同。
const ZOOM: std::ops::RangeInclusive<f64> = 0.1..=10.0;
/// 鏡頭和看著的位置至少離這麼遠（mm）。
const NEAREST: f64 = 0.01;
/// 第一人稱的視角（度）；眼睛在物件中心往上，占高度的比例。和匯出的 HTML 相同。
const EYE_FOV: f64 = 55.0;
const EYE: f64 = 0.4;

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn to_vec(p: [f64; 3]) -> Vec3 {
    Vec3::from_array(p.map(|v| v as f32))
}

/// 存到 0.0001 mm 就夠，不留單精度的尾數。
fn from_vec(p: Vec3) -> [f64; 3] {
    p.to_array().map(|v| (f64::from(v) * 1e4).round() / 1e4)
}

impl App {
    pub(crate) fn shots_toggle(&mut self) {
        self.shots.open = !self.shots.open;
        self.shots.preview = None;
        if self.shots.open {
            // 兩個面板在同一個位置，只留一個
            self.interact.open = false;
            self.interact_take_over();
        }
    }

    pub(crate) fn shots_close(&mut self) {
        self.shots.open = false;
        self.shots.preview = None;
    }

    fn shots_blocked(&self) -> Option<&'static str> {
        self.interact_blocked().or(self.interact.play().map(|_| "err.interact.playing"))
    }

    /// 左鍵／單指拖曳要不要改成轉視角。
    pub(super) fn shots_nav(&self) -> Option<NavMode> {
        let composing = self.shots.open && !self.interact.busy() && self.blocks.picking.is_none() && self.shots_blocked().is_none();
        (self.shots.preview.is_some() || composing && self.chrome.nav.is_none()).then_some(NavMode::Orbit)
    }

    // ---------- 試看 ----------

    /// 每幀一次：試看或試玩開始時套用開場鏡頭，結束時換回原來的視角。
    pub(super) fn shots_tick(&mut self) {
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
        self.shots_fov();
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
            fov: start.map(|s| s.fov),
            flat: start.is_some_and(|s| s.flat),
            rev: self.doc_rev,
            blocks,
            moving: None,
            follow: None,
            eyes: None,
        });
        self.camera.anim = None;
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
            self.camera.fov_deg = Camera::default().fov_deg;
        }
    }

    /// 視角跟著畫面比例走，轉了螢幕方向也看得到同樣的範圍。
    fn shots_fov(&mut self) {
        self.camera.flat = self.shots.playing.as_ref().map_or(self.shots.open && self.shots.flat, |p| p.flat);
        let fov = if let Some(p) = &self.shots.playing {
            p.fov
        } else if let Some(id) = &self.shots.viewing {
            let shot = self.session.doc.interact.camera.shot(id).filter(|_| self.shots.open);
            let fov = shot.map(|s| s.fov);
            if fov.is_none() {
                self.shots.viewing = None;
                self.camera.fov_deg = Camera::default().fov_deg;
            }
            fov
        } else {
            None
        };
        if let Some(fov) = fov {
            self.camera.fov_deg = shown_fov(fov, f64::from(self.last_vp_aspect)) as f32;
        }
    }

    // ---------- 積木移動鏡頭 ----------

    /// 試玩的每一幀：走完進行中的移動，再做積木新交代的事。
    pub(super) fn shots_orders(&mut self, orders: &[CameraOrder], dt: f64) {
        self.shots_advance(dt);
        if !orders.is_empty() {
            self.shots_obey(orders);
        }
        self.shots_follow(dt);
    }

    fn shots_obey(&mut self, orders: &[CameraOrder]) {
        // 文件沒有鏡頭設定時，積木第一次動鏡頭才接手
        if !self.shots.playing.as_ref().is_some_and(|p| p.blocks) {
            self.shots_end();
            self.shots_open(true);
        }
        for order in orders {
            self.shots_order(order);
        }
        self.shots_fov();
    }

    fn shots_order(&mut self, order: &CameraOrder) {
        match order {
            CameraOrder::Shot { shot, secs, late } => {
                let Some(s) = self.session.doc.interact.camera.shot(shot) else { return };
                let to = s.pose();
                self.shots_go(to, true, *secs, *late);
            }
            CameraOrder::Look { object, secs, late } => {
                let Some(target) = self.shots_target(object) else { return };
                self.shots_leave();
                let at = self.shots_center(&target);
                let from = self.shots_pose();
                if apart(from.pos, at) > NEAREST {
                    self.shots_go(CameraPose { target: at, ..from }, false, *secs, *late);
                }
            }
            // 眼睛就在物件上，沒有遠近可調
            CameraOrder::Zoom { .. } if self.shots_walking() => {}
            CameraOrder::Zoom { times, secs, late } => {
                let from = self.shots_pose();
                let times = times.clamp(*ZOOM.start(), *ZOOM.end());
                if let Some((_, by)) = self.shots.playing.as_mut().and_then(|p| p.follow.as_mut()) {
                    return by.zoom(&from, times, *secs, *late);
                }
                let pos = std::array::from_fn(|i| from.target[i] + (from.pos[i] - from.target[i]) / times);
                if apart(pos, from.target) > NEAREST {
                    self.shots_go(CameraPose { pos, ..from }, false, *secs, *late);
                }
            }
            CameraOrder::Follow { object, side } if side == "first" => {
                if let Some(target) = self.shots_target(object) {
                    self.shots_look_out(target);
                }
            }
            CameraOrder::Follow { object, side } => {
                self.shots_leave();
                let target = self.shots_target(object);
                let Some(p) = &mut self.shots.playing else { return };
                p.moving = None;
                p.follow = target.map(|t| (t, Follow::new(FollowSide::parse(side))));
                self.camera.anim = None;
            }
            CameraOrder::Stay => {
                self.shots_leave();
                if let Some(p) = &mut self.shots.playing {
                    p.follow = None;
                }
            }
            CameraOrder::Player { what, on } => {
                let lock = &mut self.camera.lock;
                match what.as_str() {
                    "turn" => lock.turn = !on,
                    "zoom" => lock.zoom = !on,
                    _ => {}
                }
            }
        }
    }

    fn shots_target(&mut self, object: &str) -> Option<AnimTarget> {
        self.interact_scene().nodes.keys().find(|t| doc::logic_object(t) == object).cloned()
    }

    /// 物件現在的中心。
    fn shots_center(&mut self, target: &AnimTarget) -> [f64; 3] {
        let scene = self.interact_scene();
        from_vec(self.interact_center(&scene, target))
    }

    /// 正在用第一人稱。
    pub(super) fn shots_walking(&self) -> bool {
        self.shots.playing.as_ref().is_some_and(|p| p.eyes.is_some())
    }

    /// 第一人稱時扮演的物件；它自己不畫，才不會擋住畫面。
    pub(super) fn shots_me(&self) -> Option<&AnimTarget> {
        Some(&self.shots.playing.as_ref()?.eyes.as_ref()?.target)
    }

    /// 往鏡頭方向射要用的：眼睛的位置與方向。`at` 不是自己時沒有眼睛，從它的中心射。
    pub(super) fn shots_aim(&self, at: &str) -> (Option<DVec3>, DVec3) {
        let now = self.shots_pose();
        let (pos, target) = (DVec3::from(now.pos), DVec3::from(now.target));
        let mine = self.shots_me().is_some_and(|me| doc::logic_object(me) == at.trim_end_matches('!'));
        (mine.then_some(pos), (target - pos).normalize_or(DVec3::Y))
    }

    /// 物件現在的位置與方向。
    fn shots_world(&self, target: &AnimTarget) -> Option<DMat4> {
        let pose = self.anim.interact_pose.as_ref()?;
        pose.poses.world(&pose.scene, target).map(|m| DMat4::from_cols_array(&m))
    }

    fn shots_look_out(&mut self, target: AnimTarget) {
        // 同一個物件再做一次，不能從已經藏起來的樣子量
        if self.shots_me() == Some(&target) {
            return;
        }
        let scene = self.interact_scene();
        let (lo, hi) = self.interact_bounds(&scene, &target);
        let height = f64::from(hi.z - lo.z).max(1.0);
        let eye = ((lo + hi) * 0.5).as_dvec3() + DVec3::Z * height * EYE;
        let whole = |t: &&AnimTarget| !scene.nodes.values().any(|n| n.parent.as_ref() == Some(*t));
        let parts = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(&target, t));
        let body = parts.filter(whole).min().unwrap_or(&target).clone();
        let Some(world) = self.shots_world(&body) else { return };
        let now = self.shots_pose();
        let Some(p) = &mut self.shots.playing else { return };
        let back = p.eyes.take().map_or(now, |e| e.back);
        let local = world.inverse().transform_point3(eye).to_array();
        p.eyes = Some(Eyes { target: target.clone(), body, local, back });
        p.follow = Some((target, Follow::first(height)));
        p.moving = None;
        (p.fov, p.flat) = (Some(EYE_FOV), false);
        self.camera.anim = None;
    }

    /// 離開第一人稱，退回看得到物件的距離。
    fn shots_leave(&mut self) {
        let now = self.shots_pose();
        let Some(p) = &mut self.shots.playing else { return };
        let Some(e) = p.eyes.take() else { return };
        let to = step_back(&now, &e.back);
        (p.fov, p.flat) = (Some(to.fov), to.flat);
        (self.camera.pos, self.camera.target) = (to_vec(to.pos), to_vec(to.target));
        self.shots_fov();
    }

    /// 眼睛現在的位置；不是第一人稱時是 `None`。
    fn shots_eye(&self) -> Option<[f64; 3]> {
        let e = self.shots.playing.as_ref()?.eyes.as_ref()?;
        Some(self.shots_world(&e.body)?.transform_point3(e.local.into()).to_array())
    }

    /// 跟著物件走一幀；玩家這一幀轉的角度留著。
    fn shots_follow(&mut self, dt: f64) {
        let Some((target, mut by)) = self.shots.playing.as_mut().and_then(|p| p.follow.take()) else { return };
        let center = self.shots_eye().unwrap_or_else(|| self.shots_center(&target));
        let now = by.step(&self.shots_pose(), center, dt);
        (self.camera.pos, self.camera.target) = (to_vec(now.pos), to_vec(now.target));
        if let Some(p) = &mut self.shots.playing {
            p.follow = Some((target, by));
        }
    }

    /// 搖桿的（右, 上）照現在的視角換成世界的（X, Y）。
    pub(super) fn shots_ground(&self, stick: [f64; 2]) -> [f64; 2] {
        stick_on_ground(&self.shots_pose(), stick)
    }

    fn shots_pose(&self) -> CameraPose {
        let fov = self.shots.playing.as_ref().and_then(|p| p.fov);
        let fov = fov.unwrap_or_else(|| square_fov(f64::from(self.camera.fov_deg), f64::from(self.last_vp_aspect)));
        CameraPose { pos: from_vec(self.camera.pos), target: from_vec(self.camera.target), fov, flat: self.camera.flat }
    }

    /// 開始一段移動；`late` 是已經過了多久，才會和積木同時做完。
    fn shots_go(&mut self, to: CameraPose, orbit: bool, secs: f64, late: f64) {
        let from = self.shots_pose();
        let Some(p) = &mut self.shots.playing else { return };
        (p.follow, p.eyes) = (None, None);
        p.moving = Some(CameraMove { from, to, orbit, secs, elapsed: late });
        self.camera.anim = None;
        self.shots_advance(0.0);
    }

    fn shots_advance(&mut self, dt: f64) {
        let Some(p) = &mut self.shots.playing else { return };
        let Some(m) = &mut p.moving else { return };
        m.elapsed += dt;
        let now = m.now();
        if m.done() {
            p.moving = None;
        }
        (p.fov, p.flat) = (Some(now.fov), now.flat);
        (self.camera.pos, self.camera.target) = (to_vec(now.pos), to_vec(now.target));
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
        if !self.shots.open {
            return;
        }
        let blocked = self.shots_blocked();
        let mut exits = Vec::new();
        ShotsCtx { state: &mut self.shots, doc: &self.session.doc, i18n: &self.i18n, blocked, exits: &mut exits }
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
                    (s.pos, s.target, s.fov, s.flat) = (now.pos, now.target, now.fov, now.flat);
                }
                self.exec(Command::SetInteractCamera { setup });
            }
            ShotsExit::Look(id) => self.shots_look(ctx, id),
            ShotsExit::Preview => {
                self.interact_take_over();
                self.shots.preview = Some(self.doc_rev);
                ctx.request_repaint();
            }
            ShotsExit::ExportHtml => self.open_anim_export_for(true, None, ExportFocus::Camera),
        }
    }

    /// 目前畫面；正在移動時取移動後的位置。
    fn shot_now(&self, id: String, name: String) -> CameraShot {
        let c = &self.camera;
        let (pos, target) = c.anim.as_ref().map_or((c.pos, c.target), |a| (a.to_pos, a.to_target));
        let fov = square_fov(f64::from(c.fov_deg), f64::from(self.last_vp_aspect));
        let fov = ((fov * 1e4).round() / 1e4).clamp(*FOV_RANGE.start(), *FOV_RANGE.end());
        CameraShot { id, name, pos: from_vec(pos), target: from_vec(target), fov, flat: c.flat }
    }

    fn shots_capture(&mut self) {
        let mut setup = self.session.doc.interact.camera.clone();
        let named = |n: usize| self.tr_args("panel.interact_camera.default_name", &[("n", &n.to_string())]);
        let name = (setup.shots.len() + 1..).map(named).find(|name| setup.shots.iter().all(|s| s.name != *name));
        let shot = self.shot_now(doc::new_id("cam"), name.unwrap_or_default());
        let id = shot.id.clone();
        if setup.shots.is_empty() {
            setup.start = Some(id.clone());
        }
        setup.shots.push(shot);
        self.exec(Command::SetInteractCamera { setup });
        self.shots.viewing = Some(id);
    }

    fn shots_look(&mut self, ctx: &egui::Context, id: String) {
        let Some(shot) = self.session.doc.interact.camera.shot(&id) else { return };
        self.camera.anim = Some(CameraAnim {
            start_sec: ctx.input(|i| i.time),
            duration_sec: LOOK_SECS,
            from_pos: self.camera.pos,
            to_pos: to_vec(shot.pos),
            from_target: self.camera.target,
            to_target: to_vec(shot.target),
        });
        self.shots.flat = shot.flat;
        self.shots.viewing = Some(id);
        ctx.request_repaint();
    }

    /// 面板開著時標出任何螢幕都看得到的範圍：畫面正中央的正方形。
    pub(super) fn shots_guide(&self, ui: &egui::Ui, rect: egui::Rect) {
        if !self.shots.open || self.shots.preview.is_some() || self.interact.busy() {
            return;
        }
        let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.width().min(rect.height())));
        let line = Stroke::new(1.5, Color32::from_rgba_unmultiplied(26, 95, 180, 150));
        ui.painter().rect_stroke(square, 0.0, line, egui::StrokeKind::Inside);
    }
}

#[cfg(test)]
#[path = "interact_camera_tests.rs"]
mod tests;
