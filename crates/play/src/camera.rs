//! 鏡頭怎麼動：播放錄下的移動，以及積木切換鏡頭、看著或跟著物件、第一人稱與玩家能做的操作。
//!
//! 只算視角，畫面由呼叫端更新。匯出的 HTML 對應 `tools/glb-viewer/src/camera.js`。

use crate::names::find;
use geom::Vec3;
use geom::anim::math::{self, M4};
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{CameraMove, CameraPath, CameraPose, CameraSetup, CameraShot, Follow, FollowSide, Shifts, object_id, step_back, stick_on_ground};
use glam::DVec3;
use logic_run::CameraOrder;

/// 一次拉近拉遠的範圍，和 `tools/glb-viewer/src/camera.js` 相同。
const ZOOM: std::ops::RangeInclusive<f64> = 0.1..=10.0;
/// 鏡頭和看著的位置至少離這麼遠（mm）。
const NEAREST: f64 = 0.01;
/// 第一人稱的視角（度）；眼睛在物件中心往上，占高度的比例。和匯出的 HTML 相同。
pub const EYE_FOV: f64 = 55.0;
pub const EYE: f64 = 0.4;

/// 鏡頭要問的場景。長度 mm、Z 朝上。
pub trait Stage {
    fn scene(&self) -> &AnimScene;
    /// 存下的鏡頭。
    fn shot(&self, id: &str) -> Option<&CameraShot>;
    /// 物件現在的外框（最小, 最大）；沒有形狀時是它的原點。
    fn bounds(&self, target: &AnimTarget) -> (Vec3, Vec3);
    /// 物件現在的位置與方向。
    fn world(&self, target: &AnimTarget) -> Option<M4>;
}

/// 物件的眼睛。
struct Eyes {
    target: AnimTarget,
    /// 眼睛長在哪個零件上；扮演單一物件時就是它自己。
    body: AnimTarget,
    /// 在 `body` 自己座標裡的位置。
    local: Vec3,
    /// 進來之前的視角，離開時退回。
    back: CameraPose,
    /// 物件有多高。
    height: f64,
}

impl Eyes {
    fn new(target: &AnimTarget, back: CameraPose, stage: &dyn Stage) -> Option<Self> {
        let (lo, hi) = stage.bounds(target);
        let height = (hi[2] - lo[2]).max(1.0);
        let mut eye = center((lo, hi));
        eye[2] += height * EYE;
        let scene = stage.scene();
        let whole = |t: &&AnimTarget| !scene.nodes.values().any(|n| n.parent.as_ref() == Some(*t));
        let parts = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(target, t));
        let body = parts.filter(whole).min().unwrap_or(target).clone();
        let inv = math::inverse(&stage.world(&body)?)?;
        Some(Self { target: target.clone(), body, local: math::transform_point(&inv, eye), back, height })
    }

    /// 現在在哪裡。
    fn at(&self, stage: &dyn Stage) -> Option<Vec3> {
        Some(math::transform_point(&stage.world(&self.body)?, self.local))
    }
}

/// 播放中的錄製。
struct Playback {
    path: CameraPath,
    fov: f64,
    flat: bool,
    secs: f64,
    /// 錄的時候為主的物件，第三人稱才有；第一人稱的在 [`Director::inside`]。
    about: Option<AnimTarget>,
    begun: bool,
}

impl Playback {
    fn new(shot: &CameraShot, secs: f64) -> Option<Self> {
        let path = shot.path.clone()?;
        Some(Self { path, fov: shot.fov, flat: shot.flat, secs, about: None, begun: false })
    }
}

#[derive(Default)]
pub struct Director {
    /// 正中央正方形的視角；沒有開場鏡頭、積木也沒動過鏡頭時是 `None`，照原來的。
    pub fov: Option<f64>,
    pub flat: bool,
    /// 玩家不能轉動。
    pub lock_turn: bool,
    /// 玩家不能縮放與平移。
    pub lock_zoom: bool,
    moving: Option<CameraMove>,
    follow: Option<(AnimTarget, Follow)>,
    /// 第一人稱：鏡頭在 `follow` 那個物件的眼睛上。
    eyes: Option<Eyes>,
    playback: Option<Playback>,
    /// 錄的時候從它的眼睛看出去；播完後鏡頭還在它裡面時也不畫它。
    inside: Option<Eyes>,
    /// 錄製推著走的物件現在移開多遠；播完留在最後的位置，再播一次才從頭來。
    shifts: Shifts,
}

fn center((lo, hi): (Vec3, Vec3)) -> Vec3 {
    std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5)
}

impl Director {
    /// 從開場鏡頭開始，錄了移動的會播放；視角由呼叫端先換過去。
    pub fn new(setup: &CameraSetup) -> Self {
        let start = setup.start_shot();
        Self {
            fov: start.map(|s| s.fov),
            flat: start.is_some_and(|s| s.flat),
            lock_turn: setup.lock_turn,
            lock_zoom: setup.lock_zoom,
            playback: start.and_then(|s| Playback::new(s, 0.0)),
            ..Self::default()
        }
    }

    /// 正在用第一人稱。
    pub fn walking(&self) -> bool {
        self.eyes.is_some()
    }

    /// 第一人稱（含播放中的）時扮演的物件；它自己不畫，才不會擋住畫面。
    pub fn me(&self) -> Option<&AnimTarget> {
        Some(&self.eyes.as_ref().or(self.inside.as_ref())?.target)
    }

    pub fn following(&self) -> bool {
        self.follow.is_some()
    }

    /// 正在播放錄下的移動。
    pub fn playing(&self) -> bool {
        self.playback.is_some()
    }

    /// 往鏡頭方向射要用的：眼睛的位置與方向。`at` 不是自己時沒有眼睛，從它的中心射。
    pub fn aim(&self, now: &CameraPose, at: &str) -> (Option<DVec3>, DVec3) {
        let (pos, target) = (DVec3::from(now.pos), DVec3::from(now.target));
        let mine = self.me().is_some_and(|me| object_id(me) == at.trim_end_matches('!'));
        (mine.then_some(pos), (target - pos).normalize_or(DVec3::Y))
    }

    /// 搖桿的（右, 上）照現在的視角換成世界的（X, Y）。
    pub fn ground(now: &CameraPose, stick: [f64; 2]) -> [f64; 2] {
        stick_on_ground(now, stick)
    }

    /// 錄製推著走的物件這一幀移開多遠。每一幀算物件的姿態前呼叫，`dt` 和接著的 [`run`](Self::run) 相同。
    pub fn carry(&mut self, scene: &AnimScene, dt: f64) -> &Shifts {
        if let Some(p) = &self.playback
            && let Some(by) = p.path.moved(p.secs + dt)
            && let Some(target) = p.path.about.as_ref().and_then(|a| find(scene, &a.object))
        {
            self.shifts.insert(target.clone(), by);
        }
        &self.shifts
    }

    pub fn shifts(&self) -> &Shifts {
        &self.shifts
    }

    /// 走一幀：走完進行中的移動，再做積木新交代的事。`now` 含玩家剛做的轉動。
    pub fn run(&mut self, now: CameraPose, orders: &[CameraOrder], dt: f64, stage: &dyn Stage) -> CameraPose {
        let mut now = self.advance(now, dt);
        now = self.play_on(now, dt, stage);
        for order in orders {
            now = self.order(now, order, stage);
        }
        now = self.keep_up(now, dt, stage);
        self.step_out(&now, stage);
        now
    }

    fn order(&mut self, now: CameraPose, order: &CameraOrder, stage: &dyn Stage) -> CameraPose {
        match order {
            CameraOrder::Shot { shot, secs, late } => match stage.shot(shot) {
                Some(to) => self.go(now, to.pose(), true, *secs, *late),
                None => now,
            },
            CameraOrder::Play { shot, secs, late } => match stage.shot(shot) {
                Some(shot) if shot.path.is_some() => {
                    self.stop();
                    self.playback = Playback::new(shot, *late);
                    self.play_on(now, 0.0, stage)
                }
                Some(to) => self.go(now, to.pose(), true, *secs, *late),
                None => now,
            },
            CameraOrder::Look { object, secs, late } => {
                let Some(target) = find(stage.scene(), object) else { return now };
                let now = self.leave(now);
                let at = center(stage.bounds(target));
                if math::len(math::sub(now.pos, at)) > NEAREST {
                    return self.go(now, CameraPose { target: at, ..now }, false, *secs, *late);
                }
                now
            }
            CameraOrder::Zoom { times, secs, late } => self.zoom(now, *times, *secs, *late),
            CameraOrder::Follow { object, side } if side == "first" => match find(stage.scene(), object) {
                Some(target) => self.look_out(now, target, stage),
                None => now,
            },
            CameraOrder::Follow { object, side } => {
                let now = CameraPose { roll: 0.0, ..self.leave(now) };
                self.stop();
                self.follow = find(stage.scene(), object).map(|t| (t.clone(), Follow::new(FollowSide::parse(side))));
                now
            }
            CameraOrder::Stay => {
                let now = self.leave(now);
                (self.follow, self.playback) = (None, None);
                now
            }
            CameraOrder::Player { what, on } => {
                match what.as_str() {
                    "turn" => self.lock_turn = !on,
                    "zoom" => self.lock_zoom = !on,
                    _ => {}
                }
                now
            }
        }
    }

    fn zoom(&mut self, now: CameraPose, times: f64, secs: f64, late: f64) -> CameraPose {
        let times = times.clamp(*ZOOM.start(), *ZOOM.end());
        if self.walking() {
            // 眼睛就在物件上，沒有遠近可調
            return now;
        }
        if let Some((_, by)) = &mut self.follow {
            by.zoom(&now, times, secs, late);
            return now;
        }
        let pos = std::array::from_fn(|i| now.target[i] + (now.pos[i] - now.target[i]) / times);
        if math::len(math::sub(pos, now.target)) > NEAREST {
            return self.go(now, CameraPose { pos, ..now }, false, secs, late);
        }
        now
    }

    fn look_out(&mut self, now: CameraPose, target: &AnimTarget, stage: &dyn Stage) -> CameraPose {
        // 同一個物件再做一次，不能從已經藏起來的樣子量
        if self.eyes.as_ref().is_some_and(|e| e.target == *target) {
            return now;
        }
        let back = self.eyes.as_ref().map_or(CameraPose { roll: 0.0, ..now }, |e| e.back);
        let Some(eyes) = Eyes::new(target, back, stage) else { return now };
        self.stop();
        self.follow = Some((target.clone(), Follow::first(eyes.height)));
        self.eyes = Some(eyes);
        (self.fov, self.flat) = (Some(EYE_FOV), false);
        CameraPose { fov: EYE_FOV, flat: false, roll: 0.0, ..now }
    }

    /// 離開第一人稱，退回看得到物件的距離。
    fn leave(&mut self, now: CameraPose) -> CameraPose {
        let Some(e) = self.eyes.take() else { return now };
        let to = step_back(&now, &e.back);
        (self.fov, self.flat) = (Some(to.fov), to.flat);
        to
    }

    /// 跟著物件走一幀；玩家這一幀轉的角度留著。
    fn keep_up(&mut self, now: CameraPose, dt: f64, stage: &dyn Stage) -> CameraPose {
        let Some((target, by)) = &mut self.follow else { return now };
        let eye = self.eyes.as_ref().and_then(|e| e.at(stage));
        let at = eye.unwrap_or_else(|| center(stage.bounds(target)));
        by.step(&now, at, dt)
    }

    /// 換別的動法之前，原來的都停下來。
    fn stop(&mut self) {
        (self.moving, self.follow, self.eyes) = (None, None, None);
        (self.playback, self.inside) = (None, None);
    }

    /// 播放錄下的移動；以物件為主錄的，物件在哪裡就跟到哪裡。
    fn play_on(&mut self, now: CameraPose, dt: f64, stage: &dyn Stage) -> CameraPose {
        let Some(mut p) = self.playback.take() else { return now };
        p.secs += dt;
        if !p.begun {
            p.begun = true;
            if let Some((about, target)) = p.path.about.as_ref().and_then(|a| Some((a, find(stage.scene(), &a.object)?))) {
                if about.first {
                    self.inside = Eyes::new(target, now, stage);
                } else {
                    p.about = Some(target.clone());
                }
            }
        }
        let main = match &self.inside {
            Some(eyes) => eyes.at(stage),
            None => p.about.as_ref().map(|t| center(stage.bounds(t))),
        };
        // 錄製自己推的那一段已經在取樣裡，不能再算一次
        let pushed = p.path.about.as_ref().filter(|a| a.carry).and_then(|a| self.shifts.get(find(stage.scene(), &a.object)?));
        let main = main.map(|at| pushed.map_or(at, |by| math::sub(at, *by)));
        let Some(at) = p.path.at(p.secs, main) else { return now };
        let now = CameraPose { pos: at.pos, target: at.target, fov: p.fov, flat: p.flat, roll: at.roll };
        (self.fov, self.flat) = (Some(p.fov), p.flat);
        if p.secs < p.path.secs() - 1e-6 {
            self.playback = Some(p);
        }
        now
    }

    /// 播完之後離開了主角，就把它畫回來。
    fn step_out(&mut self, now: &CameraPose, stage: &dyn Stage) {
        let Some(eyes) = self.inside.as_ref().filter(|_| self.playback.is_none()) else { return };
        if eyes.at(stage).is_none_or(|at| math::dist(at, now.pos) > eyes.height) {
            self.inside = None;
        }
    }

    /// 開始一段移動；`late` 是已經過了多久，才會和積木同時做完。
    fn go(&mut self, from: CameraPose, to: CameraPose, orbit: bool, secs: f64, late: f64) -> CameraPose {
        self.stop();
        self.moving = Some(CameraMove { from, to, orbit, secs, elapsed: late });
        self.advance(from, 0.0)
    }

    fn advance(&mut self, now: CameraPose, dt: f64) -> CameraPose {
        let Some(m) = &mut self.moving else { return now };
        m.elapsed += dt;
        let now = m.now();
        if m.done() {
            self.moving = None;
        }
        (self.fov, self.flat) = (Some(now.fov), now.flat);
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::anim::SceneNodeInfo;
    use geom::interact::CameraAbout;

    struct One {
        scene: AnimScene,
        at: Vec3,
        shot: CameraShot,
    }

    impl Stage for One {
        fn scene(&self) -> &AnimScene {
            &self.scene
        }
        fn shot(&self, id: &str) -> Option<&CameraShot> {
            (id == "c").then_some(&self.shot)
        }
        fn bounds(&self, _: &AnimTarget) -> (Vec3, Vec3) {
            (math::add(self.at, [-10.0; 3]), math::add(self.at, [10.0; 3]))
        }
        fn world(&self, _: &AnimTarget) -> Option<M4> {
            Some(math::translation(self.at))
        }
    }

    fn stage() -> One {
        let mut scene = AnimScene::default();
        let info = SceneNodeInfo { parent: None, rest_local: math::IDENTITY, name: String::new() };
        scene.nodes.insert(AnimTarget::node("s_1"), info);
        let shot = CameraShot {
            id: "c".into(),
            name: String::new(),
            pos: [0.0, -500.0, 0.0],
            target: [0.0; 3],
            fov: 30.0,
            flat: true,
            roll: 0.0,
            path: None,
        };
        One { scene, at: [100.0, 0.0, 0.0], shot }
    }

    const START: CameraPose = CameraPose { pos: [0.0, -1000.0, 0.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 0.0 };

    #[test]
    fn a_move_ends_at_the_saved_view() {
        let (mut d, stage) = (Director::default(), stage());
        let half = d.run(START, &[CameraOrder::Shot { shot: "c".into(), secs: 1.0, late: 0.0 }], 0.5, &stage);
        assert!(math::len(math::sub(half.pos, START.pos)) < 1e-9 && d.fov == Some(40.0), "這一幀才開始");
        let mid = d.run(half, &[], 0.5, &stage);
        assert!((mid.pos[1] + 750.0).abs() < 1e-6 && !mid.flat, "{mid:?}");
        let end = d.run(mid, &[], 0.6, &stage);
        assert_eq!((end.pos, end.fov, end.flat, d.flat), ([0.0, -500.0, 0.0], 30.0, true, true));
        assert_eq!(d.run(START, &[], 1.0, &stage), START, "做完後玩家可以自己轉");
    }

    #[test]
    fn first_person_steps_back_when_it_ends() {
        let (mut d, mut stage) = (Director::default(), stage());
        let first = CameraOrder::Follow { object: "s_1".into(), side: "first".into() };
        let mut now = d.run(START, &[first], 0.0, &stage);
        assert!(d.walking() && d.me() == Some(&AnimTarget::node("s_1")));
        stage.at[0] = 300.0;
        for _ in 0..100 {
            now = d.run(now, &[], 0.05, &stage);
        }
        assert!(math::len(math::sub(now.pos, [300.0, 0.0, 8.0])) < 1e-6, "眼睛跟著物件 {now:?}");
        assert_eq!(d.aim(&now, "s_1").0, Some(DVec3::from(now.pos)));
        let now = d.run(now, &[CameraOrder::Stay], 0.0, &stage);
        assert!(!d.walking() && !d.following() && d.fov == Some(40.0));
        assert!((math::len(math::sub(now.pos, now.target)) - 1000.0).abs() < 1e-6, "退回原來的距離");
    }

    /// 兩秒往右走 100，同時歪頭；錄的時候物件在原點。
    fn recorded(first: bool) -> One {
        let mut stage = stage();
        let about = Some(CameraAbout { object: "s_1".into(), first, at: [0.0; 3], carry: false });
        let frame = |secs: f64, x: f64, roll: f64| [secs, x, 0.0, 0.0, x, 200.0, 0.0, roll];
        stage.shot.path = Some(CameraPath { about, frames: vec![frame(0.0, 0.0, 0.0), frame(2.0, 100.0, 20.0)] });
        stage
    }

    const PLAY: &str = "c";

    fn play() -> CameraOrder {
        CameraOrder::Play { shot: PLAY.into(), secs: 2.0, late: 0.0 }
    }

    #[test]
    fn a_recording_plays_along_with_its_object_and_then_lets_go() {
        let (mut d, mut stage) = (Director::default(), recorded(false));
        let now = d.run(START, &[play()], 0.1, &stage);
        assert_eq!((now.pos, now.fov, now.flat, now.roll), ([100.0, 0.0, 0.0], 30.0, true, 0.0), "這一幀才開始");
        stage.at[2] = 50.0;
        let now = d.run(START, &[], 1.0, &stage);
        assert!(math::dist(now.pos, [150.0, 0.0, 50.0]) < 1e-9 && now.roll == 10.0 && d.playing(), "{now:?}");
        let end = d.run(now, &[], 1.5, &stage);
        assert!(math::dist(end.pos, [200.0, 0.0, 50.0]) < 1e-9 && end.roll == 20.0 && !d.playing());
        assert_eq!(d.run(START, &[], 1.0, &stage), START, "播完玩家可以自己轉");
        d.run(START, &[play()], 0.0, &stage);
        d.run(START, &[CameraOrder::Follow { object: "s_1".into(), side: "keep".into() }], 0.1, &stage);
        assert!(!d.playing() && d.following(), "做別的事就不再播");
    }

    #[test]
    fn a_pushed_object_goes_along_and_stays_where_it_ends() {
        let mut stage = recorded(false);
        stage.shot.path.as_mut().unwrap().about.as_mut().unwrap().carry = true;
        let me = AnimTarget::node("s_1");
        // 物件還會自己升高；錄的時候在原點，現在的家在 x = 100
        let home = |up: f64| [100.0, 0.0, up];
        let mut d = Director::default();
        let mut step = |orders: &[CameraOrder], dt: f64, up: f64| {
            let by = d.carry(&stage.scene, dt).get(&me).copied().unwrap_or_default();
            stage.at = math::add(home(up), by);
            (d.run(START, orders, dt, &stage), by)
        };
        assert_eq!(step(&[play()], 0.1, 0.0).1, [0.0; 3]);
        let (now, by) = step(&[], 1.0, 7.0);
        assert!(math::dist(by, [50.0, 200.0, 0.0]) < 1e-9, "{by:?}");
        assert!(math::dist(now.target, [150.0, 200.0, 7.0]) < 1e-9, "看著的就是物件：{now:?}");
        let (_, end) = step(&[], 1.5, 0.0);
        assert!(math::dist(end, [100.0, 200.0, 0.0]) < 1e-9);
        assert_eq!(step(&[], 1.0, 0.0).1, end, "播完留在最後的位置");
        step(&[play()], 0.0, 0.0);
        assert!(math::dist(step(&[], 0.0, 0.0).1, [0.0, 200.0, 0.0]) < 1e-9, "再播一次從頭來");
    }

    #[test]
    fn the_object_seen_from_stays_hidden_until_the_view_leaves_it() {
        let (mut d, stage) = (Director::default(), recorded(true));
        let mut now = d.run(START, &[play()], 0.0, &stage);
        assert!(math::dist(now.pos, [100.0, 0.0, 8.0]) < 1e-9, "從眼睛看出去 {now:?}");
        assert!(d.me().is_some() && !d.walking());
        now = d.run(now, &[], 1.9, &stage);
        assert!(d.me().is_some(), "播放中都不畫");
        d.run(now, &[], 0.2, &stage);
        assert!(d.me().is_none());
    }

    #[test]
    fn the_opening_recording_starts_by_itself() {
        let stage = recorded(false);
        let setup = CameraSetup { shots: vec![stage.shot.clone()], start: Some(PLAY.into()), ..Default::default() };
        let mut d = Director::new(&setup);
        assert!(d.playing());
        assert_eq!(d.run(START, &[], 1.0, &stage).roll, 10.0);
        // 沒錄移動的鏡頭直接換過去
        let still = self::stage();
        let now = Director::default().run(START, &[CameraOrder::Play { shot: PLAY.into(), secs: 0.0, late: 0.0 }], 0.0, &still);
        assert_eq!(now, still.shot.pose());
    }
}
