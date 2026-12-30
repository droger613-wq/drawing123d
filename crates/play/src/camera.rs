//! 積木移動鏡頭：切換鏡頭、看著或跟著物件、第一人稱與玩家能做的操作。
//!
//! 只算視角，畫面由呼叫端更新。匯出的 HTML 對應 `tools/glb-viewer/src/camera.js`。

use crate::names::find;
use geom::Vec3;
use geom::anim::math::{self, M4};
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{CameraMove, CameraPose, CameraSetup, Follow, FollowSide, object_id, step_back, stick_on_ground};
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
    fn shot(&self, id: &str) -> Option<CameraPose>;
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
}

fn center((lo, hi): (Vec3, Vec3)) -> Vec3 {
    std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5)
}

impl Director {
    /// 從開場鏡頭開始；視角由呼叫端先換過去。
    pub fn new(setup: &CameraSetup) -> Self {
        let start = setup.start_shot();
        Self {
            fov: start.map(|s| s.fov),
            flat: start.is_some_and(|s| s.flat),
            lock_turn: setup.lock_turn,
            lock_zoom: setup.lock_zoom,
            ..Self::default()
        }
    }

    /// 正在用第一人稱。
    pub fn walking(&self) -> bool {
        self.eyes.is_some()
    }

    /// 第一人稱時扮演的物件；它自己不畫，才不會擋住畫面。
    pub fn me(&self) -> Option<&AnimTarget> {
        Some(&self.eyes.as_ref()?.target)
    }

    pub fn following(&self) -> bool {
        self.follow.is_some()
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

    /// 走一幀：走完進行中的移動，再做積木新交代的事。`now` 含玩家剛做的轉動。
    pub fn run(&mut self, now: CameraPose, orders: &[CameraOrder], dt: f64, stage: &dyn Stage) -> CameraPose {
        let mut now = self.advance(now, dt);
        for order in orders {
            now = self.order(now, order, stage);
        }
        self.keep_up(now, dt, stage)
    }

    fn order(&mut self, now: CameraPose, order: &CameraOrder, stage: &dyn Stage) -> CameraPose {
        match order {
            CameraOrder::Shot { shot, secs, late } => match stage.shot(shot) {
                Some(to) => self.go(now, to, true, *secs, *late),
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
                let now = self.leave(now);
                self.moving = None;
                self.follow = find(stage.scene(), object).map(|t| (t.clone(), Follow::new(FollowSide::parse(side))));
                now
            }
            CameraOrder::Stay => {
                self.follow = None;
                self.leave(now)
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
        if self.me() == Some(target) {
            return now;
        }
        let (lo, hi) = stage.bounds(target);
        let height = (hi[2] - lo[2]).max(1.0);
        let mut eye = center((lo, hi));
        eye[2] += height * EYE;
        let scene = stage.scene();
        let whole = |t: &&AnimTarget| !scene.nodes.values().any(|n| n.parent.as_ref() == Some(*t));
        let parts = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(target, t));
        let body = parts.filter(whole).min().unwrap_or(target).clone();
        let Some(inv) = stage.world(&body).and_then(|w| math::inverse(&w)) else { return now };
        let back = self.eyes.take().map_or(now, |e| e.back);
        self.eyes = Some(Eyes { target: target.clone(), body, local: math::transform_point(&inv, eye), back });
        self.follow = Some((target.clone(), Follow::first(height)));
        self.moving = None;
        (self.fov, self.flat) = (Some(EYE_FOV), false);
        CameraPose { fov: EYE_FOV, flat: false, ..now }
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
        let eye = self.eyes.as_ref().and_then(|e| Some(math::transform_point(&stage.world(&e.body)?, e.local)));
        let at = eye.unwrap_or_else(|| center(stage.bounds(target)));
        by.step(&now, at, dt)
    }

    /// 開始一段移動；`late` 是已經過了多久，才會和積木同時做完。
    fn go(&mut self, from: CameraPose, to: CameraPose, orbit: bool, secs: f64, late: f64) -> CameraPose {
        (self.follow, self.eyes) = (None, None);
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

    struct One {
        scene: AnimScene,
        at: Vec3,
    }

    impl Stage for One {
        fn scene(&self) -> &AnimScene {
            &self.scene
        }
        fn shot(&self, id: &str) -> Option<CameraPose> {
            (id == "c").then_some(CameraPose { pos: [0.0, -500.0, 0.0], target: [0.0; 3], fov: 30.0, flat: true })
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
        One { scene, at: [100.0, 0.0, 0.0] }
    }

    const START: CameraPose = CameraPose { pos: [0.0, -1000.0, 0.0], target: [0.0; 3], fov: 40.0, flat: false };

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
}
