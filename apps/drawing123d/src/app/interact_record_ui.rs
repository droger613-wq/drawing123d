//! 鏡頭的操控、錄製與播放：控制球、以物件為主的第一／第三人稱，以及錄下的一段移動。
//!
//! 錄製時視角怎麼動就怎麼記（控制球、方塊、拖曳都算），停止後一次寫進文件。

use super::state::App;
use crate::interact::camera_pad::corner;
use crate::interact::camera_panel::NARROW;
use crate::interact::camera_rig::{About, Run, Size, Turning, clock};
use eframe::egui::{self, Align2, Area, Color32, Id, Key, RichText, Sense, vec2};
use geom::anim::math::{add, len, normalize, scale3, sub};
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{CameraAbout, CameraAt, CameraPath, CameraShot, RigPush, RigView, half_turn, object_id, rig_aim, rig_angles, rig_step};
use play::camera::EYE;
use session::Command;
use viewport::{Camera, CameraAnim};

/// 換到物件的視角用的秒數。
const ENTER_SECS: f64 = 0.4;
/// 一段最長錄幾秒。
const LONGEST: f64 = 600.0;
/// 解說的一步最長錄幾秒。
const LONGEST_STEP: f64 = 30.0;

fn pad_id() -> Id {
    Id::unique("interact_camera_pad")
}

fn exact(p: glam::Vec3) -> [f64; 3] {
    p.as_dvec3().to_array()
}

fn single(p: [f64; 3]) -> glam::Vec3 {
    glam::DVec3::from(p).as_vec3()
}

impl App {
    /// 面板開著、沒在試看也沒被別的工具占用，才能操控與錄製。
    pub(super) fn rig_on(&self) -> bool {
        let free = self.shots.preview.is_none() && !self.interact.busy() && self.blocks.picking.is_none();
        if self.guide_running() || self.watching() {
            // 錄或看解說的鏡頭時，那一步的動畫可以一起播
            return free && self.anim.rec.is_none() && self.sketch_session.is_none() && self.feature_session.is_none();
        }
        free && self.shots.open && self.shots_blocked().is_none()
    }

    /// 每一幀 egui 處理輸入之前：先收走按在箭頭上的手指，可以好幾根同時按。
    pub(super) fn rig_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let pad = &self.shots.rig.pad;
        // 上面蓋著別的視窗時，按到的是那個視窗
        let hit = |pos| pad.hit(pos).filter(|_| ctx.layer_id_at(pos).is_some_and(|l| l.id == pad_id()));
        let touched = self.shots.rig.fingers.filter(&mut raw.events, hit);
        for (zone, what) in touched {
            self.shots.rig.pad.touched(zone, what);
        }
    }

    fn rig_keys(&self, ctx: &egui::Context) -> RigPush {
        if ctx.egui_wants_keyboard_input() || self.watching() {
            return RigPush::default();
        }
        ctx.input(|i| {
            let on = |plus, minus| {
                let down = |key| f64::from(u8::from(i.key_down(key) && !i.modifiers.any()));
                down(plus) - down(minus)
            };
            RigPush {
                right: on(Key::D, Key::A),
                up: on(Key::E, Key::Q),
                ahead: on(Key::W, Key::S),
                ..Default::default()
            }
        })
    }

    /// 每幀一次：播放、固定在物件上、照按著的方向移動，再記下一個取樣。
    pub(super) fn rig_tick(&mut self, ctx: &egui::Context) {
        let changed = match &self.shots.rig.run {
            Some(Run::Record { rev, .. } | Run::Play { rev, .. }) => *rev != self.doc_rev,
            None => false,
        };
        if changed {
            if matches!(self.shots.rig.run, Some(Run::Record { .. })) {
                self.set_err(self.tr("panel.interact_camera.record_lost").to_owned());
            }
            self.shots.rig.run = None;
        }
        if !self.rig_on() {
            self.rig_stop(ctx);
            self.shots.rig.pad.hide();
            self.shots.rig.moving = RigPush::default();
            self.shots.rig.turning = None;
            if !self.shots.open {
                self.rig_free();
            }
            return;
        }
        self.rig_measure();
        let now = ctx.input(|i| i.time);
        if matches!(self.shots.rig.run, Some(Run::Play { .. })) {
            self.shots.rig.turning = None;
            self.rig_play_step(now);
            ctx.request_repaint();
            return;
        }
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        self.rig_move(ctx, f64::from(dt));
        self.rig_sample(ctx, now);
    }

    fn rig_move(&mut self, ctx: &egui::Context, dt: f64) {
        let want = crate::interact::camera_pad::plus(&self.shots.rig.pad.push(), &self.rig_keys(ctx));
        let push = self.shots.rig.ease(&want, dt);
        if push.is_some() {
            self.camera.anim = None;
            ctx.request_repaint();
        }
        if self.camera.anim.is_none() && let Some(a) = &mut self.shots.rig.about {
            a.entering = false;
        }
        let from = self.rig_at();
        let mut to = self.rig_hold(from);
        if let Some(push) = push {
            let held = to;
            to = rig_step(&held, &push, self.rig_view(), dt);
            if let Some(a) = &mut self.shots.rig.about {
                // 物件和鏡頭一起走
                let by = sub(to.pos, held.pos);
                (a.moved, a.eye) = (add(a.moved, by), add(a.eye, by));
            }
        }
        if let Some(mut t) = self.shots.rig.turning.take().filter(|t| self.camera.anim.is_none() && t.untouched(&to)) {
            let there = t.step(dt);
            to = rig_aim(&to, self.shots.rig.first(), t.now);
            t.placed = to;
            self.shots.rig.turning = (!there).then_some(t);
            ctx.request_repaint();
        }
        // 差得比單精度的尾數還小就不寫回，畫面才不會抖
        let same = |a: [f64; 3], b: [f64; 3]| len(sub(a, b)) < len(sub(from.pos, from.target)) * 1e-6;
        if !same(from.pos, to.pos) || !same(from.target, to.target) || from.roll != to.roll {
            self.rig_put(&to);
        }
    }

    fn rig_at(&self) -> CameraAt {
        CameraAt { pos: exact(self.camera.pos), target: exact(self.camera.target), roll: self.camera.roll.into() }
    }

    /// 現在的（左右, 上下, 歪斜）角度；正在轉的是要轉到的。
    fn rig_facing(&self) -> [f64; 3] {
        match &self.shots.rig.turning {
            Some(t) => [half_turn(t.want[0]), t.want[1], half_turn(t.want[2])],
            None => rig_angles(&self.rig_at(), self.shots.rig.first()),
        }
    }

    /// 轉到輸入的角度，走比較近的那邊。
    pub(super) fn rig_turn(&mut self, which: usize, deg: f64) {
        let at = self.rig_at();
        let now = rig_angles(&at, self.shots.rig.first());
        let mut want = self.rig_facing();
        want[which] = deg;
        want[1] = want[1].clamp(-90.0, 90.0);
        for i in [0, 2] {
            want[i] = now[i] + half_turn(want[i] - now[i]);
        }
        self.camera.anim = None;
        self.shots.rig.turning = Some(Turning { now, want, placed: at });
    }

    fn rig_put(&mut self, to: &CameraAt) {
        (self.camera.pos, self.camera.target) = (single(to.pos), single(to.target));
        self.camera.roll = to.roll as f32;
    }

    fn rig_view(&self) -> RigView {
        match &self.shots.rig.about {
            None => RigView::Free { flat: self.shots.flat },
            Some(a) if a.first => RigView::Eyes { reach: a.size.height },
            Some(_) => RigView::Around,
        }
    }

    /// 以物件為主時，拖曳、縮放與方塊只能轉動或拉遠近，不能離開它；要移動就用按鈕推著它走。
    fn rig_hold(&self, c: CameraAt) -> CameraAt {
        let Some(a) = self.shots.rig.about.as_ref().filter(|a| !a.entering) else { return c };
        if a.first {
            let ahead = normalize(sub(c.target, c.pos)).unwrap_or([0.0, 1.0, 0.0]);
            return CameraAt { pos: a.eye, target: add(a.eye, scale3(ahead, a.size.height)), ..c };
        }
        let by = sub(a.center(), c.target);
        CameraAt { pos: add(c.pos, by), target: a.center(), ..c }
    }

    // ---------- 以誰為主 ----------

    fn rig_size(&self, scene: &AnimScene, target: &AnimTarget) -> Size {
        let (lo, hi) = self.interact_bounds(scene, target);
        let (lo, hi) = (exact(lo), exact(hi));
        Size {
            rev: self.doc_rev,
            center: scale3(add(lo, hi), 0.5),
            height: (hi[2] - lo[2]).max(1.0),
            radius: (len(sub(hi, lo)) * 0.5).max(0.5),
        }
    }

    fn rig_about(&mut self, target: &AnimTarget, first: bool) -> Option<About> {
        let scene = self.interact_scene();
        scene.nodes.get(target)?;
        // 量的是模型裡的位置，不是被推到的地方
        let pose = self.anim.interact_pose.take();
        let size = self.rig_size(&scene, target);
        self.anim.interact_pose = pose;
        let mine = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(target, t));
        Some(About {
            target: target.clone(),
            first,
            entering: true,
            eye: eye_of(&size),
            moved: [0.0; 3],
            hidden: mine.map(|t| t.leaf_id().to_owned()).collect(),
            size,
        })
    }

    /// 文件改了：物件搬了家就重新量，不見了就回到全域。
    fn rig_measure(&mut self) {
        let Some((target, first)) = self.shots.rig.about.as_ref().filter(|a| a.size.rev != self.doc_rev).map(|a| (a.target.clone(), a.first))
        else {
            return;
        };
        let Some(new) = self.rig_about(&target, first) else { return self.rig_free() };
        if let Some(a) = &mut self.shots.rig.about {
            let by = sub(eye_of(&new.size), eye_of(&a.size));
            if len(by) > 1e-6 {
                // 模型裡的物件被搬動了：從新的位置重新開始推
                a.eye = add(sub(a.eye, a.moved), by);
                a.moved = [0.0; 3];
            }
            (a.size, a.hidden) = (new.size, new.hidden);
        }
    }

    /// 回到全域。
    fn rig_free(&mut self) {
        if self.shots.rig.about.take().is_some_and(|a| a.first) && self.shots.viewing.is_none() {
            self.camera.fov_deg = Camera::default().fov_deg;
        }
    }

    pub(super) fn rig_choose(&mut self, ctx: &egui::Context, about: Option<(AnimTarget, bool)>) {
        let pushed = self.shots.rig.about.as_ref().map(|a| (a.target.clone(), a.moved));
        self.rig_free();
        let Some(mut a) = about.and_then(|(target, first)| self.rig_about(&target, first)) else { return };
        if let Some((_, by)) = pushed.filter(|(target, _)| *target == a.target) {
            // 同一個物件換第一、第三人稱，留在推到的地方
            (a.moved, a.eye) = (by, add(a.eye, by));
        }
        let back = normalize(sub(exact(self.camera.pos), exact(self.camera.target))).unwrap_or([0.0, -1.0, 0.0]);
        let (pos, target) = if a.first {
            // 平視現在看的方向
            let ahead = normalize([-back[0], -back[1], 0.0]).unwrap_or([0.0, 1.0, 0.0]);
            (a.eye, add(a.eye, scale3(ahead, a.size.height)))
        } else {
            let half = f64::from(self.camera.fov_deg.to_radians() * 0.5).sin().max(0.05);
            (add(a.center(), scale3(back, a.size.radius / half * 1.6)), a.center())
        };
        if a.first {
            self.shots.flat = false;
        }
        self.shots.viewing = None;
        self.shots.rig.about = Some(a);
        self.rig_go(ctx, pos, target);
    }

    fn rig_go(&mut self, ctx: &egui::Context, pos: [f64; 3], target: [f64; 3]) {
        self.camera.anim = Some(CameraAnim {
            start_sec: ctx.input(|i| i.time),
            duration_sec: ENTER_SECS,
            from_pos: self.camera.pos,
            to_pos: single(pos),
            from_target: self.camera.target,
            to_target: single(target),
        });
        ctx.request_repaint();
    }

    /// 移到鏡頭的起點，換成它錄的時候為主的物件。
    pub(super) fn rig_look(&mut self, ctx: &egui::Context, shot: &CameraShot, jump: bool) {
        let start = self.rig_follow(shot);
        self.shots.flat = shot.flat;
        self.shots.viewing = Some(shot.id.clone());
        self.camera.roll = start.roll as f32;
        if jump {
            self.camera.anim = None;
            self.rig_put(&start);
        } else {
            self.rig_go(ctx, start.pos, start.target);
        }
    }

    /// 回傳這個鏡頭的起點。
    fn rig_follow(&mut self, shot: &CameraShot) -> CameraAt {
        let still = CameraAt { pos: shot.pos, target: shot.target, roll: shot.roll };
        self.shots.rig.about = None;
        let Some(path) = &shot.path else { return still };
        let scene = self.interact_scene();
        let about = path.about.as_ref().and_then(|a| Some((play::names::find(&scene, &a.object)?.clone(), a.first)));
        let about = about.and_then(|(target, first)| self.rig_about(&target, first));
        let start = path.at(0.0, about.as_ref().map(anchor)).unwrap_or(still);
        let moved = path.moved(0.0).unwrap_or_default();
        self.shots.rig.about = about.map(|a| About { eye: start.pos, moved, ..a });
        start
    }

    /// 被推走的物件回到模型裡的位置，鏡頭跟著回去。
    pub(super) fn rig_home(&mut self) {
        let Some(a) = &mut self.shots.rig.about else { return };
        a.eye = sub(a.eye, a.moved);
        a.moved = [0.0; 3];
    }

    /// 第一人稱時自己不畫。
    pub(crate) fn rig_hides(&self, solid: &str) -> bool {
        self.shots.rig.about.as_ref().is_some_and(|a| a.first && a.hidden.contains(solid)) && self.rig_on()
    }

    // ---------- 錄製與播放 ----------

    /// 從目前畫面開始錄；`into` 是要錄進的鏡頭，從它的起點開始。
    pub(super) fn rig_record(&mut self, ctx: &egui::Context, into: Option<String>) {
        if let Some(shot) = into.as_ref().and_then(|id| self.session.doc.interact.camera.shot(id)).cloned() {
            self.rig_look(ctx, &shot, true);
        }
        if let Some(a) = self.camera.anim.take() {
            // 還在移過去就按下錄製：直接到定位
            (self.camera.pos, self.camera.target) = (a.to_pos, a.to_target);
        }
        if let Some(a) = &mut self.shots.rig.about {
            a.entering = false;
        }
        self.shots.rig.secs = 0.0;
        let samples = vec![(ctx.input(|i| i.time), self.rig_hold(self.rig_at()))];
        self.shots.rig.run = Some(Run::Record { into, samples, rev: self.doc_rev });
        ctx.request_repaint();
    }

    fn rig_sample(&mut self, ctx: &egui::Context, now: f64) {
        let at = self.rig_hold(self.rig_at());
        let Some(Run::Record { samples, .. }) = &mut self.shots.rig.run else { return };
        samples.push((now, at));
        self.shots.rig.secs = now - samples[0].0;
        ctx.request_repaint();
        let (longest, full) = if self.guide_running() {
            (LONGEST_STEP, "panel.guide.record_full")
        } else {
            (LONGEST, "panel.interact_camera.record_full")
        };
        if self.shots.rig.secs >= longest {
            self.rig_stop(ctx);
            self.set_ok(self.tr(full).to_owned());
        }
    }

    pub(super) fn rig_play(&mut self, ctx: &egui::Context, id: &str) {
        let Some(shot) = self.shot_of(id).cloned() else { return };
        self.rig_look(ctx, &shot, true);
        self.shots.rig.secs = 0.0;
        self.shots.rig.pad.hide();
        let start = ctx.input(|i| i.time);
        self.shots.rig.run = Some(Run::Play { id: id.to_owned(), start, rev: self.doc_rev });
        ctx.request_repaint();
    }

    fn rig_play_step(&mut self, now: f64) {
        let Some(Run::Play { id, start, .. }) = &self.shots.rig.run else { return };
        let secs = now - start;
        let path = self.shot_of(id).and_then(|s| s.path.as_ref());
        let moved = path.and_then(|p| p.moved(secs)).unwrap_or_default();
        let at = path.and_then(|p| p.at(secs, self.shots.rig.about.as_ref().map(anchor)));
        let done = path.is_none_or(|p| secs >= p.secs());
        self.shots.rig.secs = secs;
        self.camera.anim = None;
        if let Some(at) = at {
            self.rig_put(&at);
            if let Some(a) = &mut self.shots.rig.about {
                (a.eye, a.moved, a.entering) = (at.pos, moved, false);
            }
        }
        if done {
            self.shots.rig.run = None;
        }
    }

    /// 停止錄製或播放；錄的那一段寫進文件。
    pub(super) fn rig_stop(&mut self, ctx: &egui::Context) {
        let Some(Run::Record { into, mut samples, .. }) = self.shots.rig.run.take() else { return };
        samples.push((ctx.input(|i| i.time), self.rig_hold(self.rig_at())));
        let about = self.shots.rig.about.as_ref().map(|a| CameraAbout {
            object: object_id(&a.target),
            first: a.first,
            at: anchor(a),
            carry: true,
        });
        let Some(path) = CameraPath::record(&samples, about) else { return };
        let Some(start) = path.at(0.0, None) else { return };
        if let Some(id) = into.as_ref().filter(|id| self.session.doc.guide.step(id).is_some()) {
            return self.guide_recorded(id.clone(), start, path);
        }
        let mut setup = self.session.doc.interact.camera.clone();
        let kept = into.and_then(|id| setup.shots.iter().position(|s| s.id == id));
        let index = kept.unwrap_or_else(|| {
            let shot = self.shot_new(&setup);
            if setup.shots.is_empty() {
                setup.start = Some(shot.id.clone());
            }
            setup.shots.push(shot);
            setup.shots.len() - 1
        });
        let now = self.shot_now(String::new(), String::new());
        let shot = &mut setup.shots[index];
        (shot.pos, shot.target, shot.roll) = (start.pos, start.target, start.roll);
        (shot.fov, shot.flat, shot.path) = (now.fov, now.flat, Some(path));
        let id = shot.id.clone();
        self.exec(Command::SetInteractCamera { setup });
        self.shots.viewing = Some(id);
    }

    /// Esc 停止；移動用的按鍵不再當成快速鍵。
    pub(super) fn rig_owns_keys(&mut self, ctx: &egui::Context) -> bool {
        if !self.rig_on() || ctx.egui_wants_keyboard_input() {
            return false;
        }
        if self.shots.rig.run.is_some() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.rig_stop(ctx);
            return true;
        }
        self.rig_keys(ctx) != RigPush::default()
    }

    // ---------- 畫面 ----------

    /// 錄製與播放中只留時間與停止的按鈕。
    pub(super) fn rig_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let time = clock(self.shots.rig.secs);
        let (text, stop, color) = match &self.shots.rig.run {
            Some(Run::Record { .. }) => {
                let text = self.tr_args("panel.interact_camera.recording", &[("time", &time)]);
                (text, "panel.interact_camera.stop_record", Color32::from_rgb(197, 34, 31))
            }
            Some(Run::Play { id, .. }) => {
                let path = self.shot_of(id).and_then(|s| s.path.as_ref());
                let total = clock(path.map_or(0.0, CameraPath::secs));
                let text = self.tr_args("panel.interact_camera.playing", &[("time", &time), ("total", &total)]);
                (text, "panel.interact_camera.stop_play", ui_kit::LIGHT_CAD.accent)
            }
            None => return,
        };
        let stop = self.tr(stop).to_owned();
        let (pivot, at) = if stage.width() < NARROW {
            (Align2::LEFT_TOP, stage.left_top() + vec2(8.0, 8.0))
        } else {
            (Align2::CENTER_TOP, stage.center_top() + vec2(0.0, 12.0))
        };
        let shown = Area::new(Id::unique("interact_camera_run")).fixed_pos(at).pivot(pivot).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(6.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(text).color(color).strong().monospace());
                    let button = egui::Button::new(RichText::new(stop).color(Color32::WHITE)).fill(color);
                    ui.add(button.min_size(vec2(88.0, 36.0))).clicked()
                })
                .inner
            })
        });
        if shown.inner.inner {
            self.rig_stop(ctx);
        }
    }

    pub(super) fn rig_pad_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.rig_on() || matches!(self.shots.rig.run, Some(Run::Play { .. })) {
            self.shots.rig.pad.hide();
            return;
        }
        let narrow = stage.width() < NARROW;
        let panel = self.shots.rect.filter(|_| narrow && self.shots.rig.run.is_none()).map(|r| r.top() - 4.0);
        let pad = &mut self.shots.rig.pad;
        (pad.center, pad.size) = corner(stage, narrow, panel);
        let pad = &self.shots.rig.pad;
        let names = ["right", "left", "up", "down", "ahead", "back"].map(|n| format!("panel.interact_camera.pad.{n}"));
        let names = names.each_ref().map(|key| self.i18n.t(key));
        let switch = self.i18n.t("panel.interact_camera.pad.turns");
        let labels = super::viewport_panel::cube_labels(&self.i18n);
        let tip = self.i18n.t("tool.viewcube.tip");
        let camera = &mut self.camera;
        Area::new(pad_id()).fixed_pos(pad.rect().min).constrain(false).show(ctx, |ui| {
            ui.allocate_exact_size(pad.rect().size(), Sense::click_and_drag());
            let hover = ctx.pointer_hover_pos().filter(|p| ctx.layer_id_at(*p).is_some_and(|l| l.id == pad_id()));
            let painter = ui.painter().clone();
            pad.paint_back(&painter);
            let now = ui.input(|i| i.time);
            viewport_egui::viewcube(ui, camera, pad.cube_rect(), now, tip, &labels);
            pad.paint(&painter, hover, &names, switch);
        });
        if self.shots.rig.pad.turns {
            self.rig_turns_ui(ctx);
        }
    }

    /// 控制球上面：輸入角度來轉。
    fn rig_turns_ui(&mut self, ctx: &egui::Context) {
        let (rect, facing) = (self.shots.rig.pad.rect(), self.rig_facing());
        let mut typed = None;
        let area = Area::new(Id::unique("interact_camera_turns")).fixed_pos(rect.center_top()).pivot(Align2::CENTER_BOTTOM);
        area.show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(6.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, key) in ["around", "over", "lean"].iter().enumerate() {
                        let key = format!("panel.interact_camera.turns.{key}");
                        let name = ui.label(self.i18n.t(&key));
                        // 避免顯示 -0
                        let mut deg = (facing[i] * 10.0).round() / 10.0 + 0.0;
                        let field = egui::DragValue::new(&mut deg).suffix("°").max_decimals(1).update_while_editing(false);
                        let shown = ui.add_sized(vec2(54.0, 34.0), field).labelled_by(name.id);
                        if shown.on_hover_text(self.i18n.t(&format!("{key}_tip"))).changed() {
                            typed = Some((i, deg));
                        }
                    }
                });
                ui.small(self.i18n.t("panel.interact_camera.turns.hint"));
            });
        });
        if let Some((which, deg)) = typed {
            self.rig_turn(which, deg);
            ctx.request_repaint();
        }
    }
}

/// 物件的眼睛，高度和第一人稱積木相同。
fn eye_of(s: &Size) -> [f64; 3] {
    add(s.center, [0.0, 0.0, s.height * EYE])
}

/// 錄的位置相對物件的哪一點；是物件還沒被推走時的位置。
fn anchor(a: &About) -> [f64; 3] {
    if a.first { eye_of(&a.size) } else { a.size.center }
}

/// 可以選來當主角的物件：最上層的，照名稱排。
pub(super) fn rig_subjects(scene: &AnimScene) -> Vec<(String, AnimTarget)> {
    let tops = scene.nodes.iter().filter(|(_, n)| n.parent.is_none()).map(|(t, _)| t);
    let mut out: Vec<_> = tops.map(|t| (crate::interact::target_name(scene, t), t.clone())).collect();
    out.sort_by(|a, b| (&a.0, a.1.leaf_id()).cmp(&(&b.0, b.1.leaf_id())));
    out
}

#[cfg(test)]
#[path = "interact_record_tests.rs"]
mod tests;
