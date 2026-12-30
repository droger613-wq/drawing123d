//! 鏡頭跟著物件走。每一幀從目前的視角算起，所以玩家在跟隨中轉動、縮放都會留著；
//! 只有物件在移動時，鏡頭才慢慢轉回指定的方位。
//!
//! 和 `tools/glb-viewer/src/follow.js` 算法相同，兩邊讀同一份案例。座標 Z 朝上，長度單位不限。

use super::camera::{CameraPose, around};
use crate::Vec3;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// 一開始換到指定角度用的秒數。
const START: f64 = 0.8;
/// 追上物件與轉到方位的快慢（每秒）。
const CATCH: f64 = 10.0;
const TURN: f64 = 2.5;
/// 轉到方位最快每秒幾弧度，急轉彎時畫面才不會甩。
const SPIN: f64 = 2.0;
/// 最多落後鏡頭距離的這個比例，物件再快也不會跑出畫面。
const LAG: f64 = 0.15;
/// 每秒移動不到鏡頭距離的這個比例就算停著。
const STILL: f64 = 0.03;
/// 2D 時仰角小於這個（弧度，約 15 度）算從旁邊看。
const LEVEL: f64 = 0.26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowSide {
    /// 移動方向的後面。
    Behind,
    /// 移動方向的側面；選離鏡頭近的那一側，來回走不會翻面。
    Side,
    Top,
    /// 目前的角度。
    Keep,
    /// 從物件的眼睛看出去；用 [`Follow::first`] 建立。
    First,
}

impl FollowSide {
    pub fn parse(text: &str) -> Self {
        match text {
            "behind" => Self::Behind,
            "side" => Self::Side,
            "top" => Self::Top,
            _ => Self::Keep,
        }
    }

    /// 開始時換到的仰角；2D 的側面是平視。
    fn pitch(self, flat: bool) -> Option<f64> {
        let degrees: f64 = match self {
            Self::Behind => 25.0,
            Self::Side if flat => 0.0,
            Self::Side => 10.0,
            // 正上方沒有方位角，差一點點
            Self::Top => 89.5,
            Self::First => 0.0,
            Self::Keep => return None,
        };
        Some(degrees.to_radians())
    }
}

/// 頭尾放慢的一段變化。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    from: f64,
    to: f64,
    secs: f64,
    elapsed: f64,
}

impl Ease {
    fn step(ease: &mut Option<Self>, dt: f64) -> Option<f64> {
        let e = ease.as_mut()?;
        e.elapsed += dt;
        if e.elapsed >= e.secs - 1e-6 {
            let to = e.to;
            *ease = None;
            return Some(to);
        }
        let k = (e.elapsed / e.secs).clamp(0.0, 1.0);
        Some(e.from + (e.to - e.from) * k * k * (3.0 - 2.0 * k))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    side: FollowSide,
    fresh: bool,
    last: Option<Vec3>,
    az: f64,
    pitch: Option<Ease>,
    dist: Option<Ease>,
    /// 剛開始時離物件還很遠，允許的落後量慢慢縮小，畫面才不會跳。
    gap: Option<Ease>,
    /// 第一人稱看著前面多遠的一點，以及一開始離眼睛的位移。
    reach: f64,
    from: Vec3,
}

impl Follow {
    pub fn new(side: FollowSide) -> Self {
        Self { side, fresh: true, last: None, az: -FRAC_PI_2, pitch: None, dist: None, gap: None, reach: 0.0, from: [0.0; 3] }
    }

    /// 第一人稱；`reach` 大約是物件的高度。之後 [`step`](Self::step) 的 `center` 給眼睛的位置。
    pub fn first(reach: f64) -> Self {
        Self { reach, ..Self::new(FollowSide::First) }
    }

    /// 鏡頭釘在眼睛上，方向由玩家轉。
    fn look_out(&mut self, now: &CameraPose, eye: Vec3, dt: f64) -> CameraPose {
        let (_, az, pitch) = around(now);
        self.az = az.unwrap_or(self.az);
        if std::mem::take(&mut self.fresh) {
            self.from = std::array::from_fn(|i| now.pos[i] - eye[i]);
            let ease = |from, to| Some(Ease { from, to, secs: START, elapsed: 0.0 });
            (self.pitch, self.gap) = (ease(pitch, 0.0), ease(1.0, 0.0));
        }
        let pitch = Ease::step(&mut self.pitch, dt).unwrap_or(pitch);
        let k = Ease::step(&mut self.gap, dt).unwrap_or(0.0);
        let pos: Vec3 = std::array::from_fn(|i| eye[i] + self.from[i] * k);
        let back = offset(self.reach, self.az, pitch);
        CameraPose { pos, target: std::array::from_fn(|i| pos[i] - back[i]), ..*now }
    }

    /// 跟隨中拉近幾倍。
    pub fn zoom(&mut self, now: &CameraPose, times: f64, secs: f64, late: f64) {
        let from = around(now).0;
        self.dist = Some(Ease { from, to: from / times, secs, elapsed: late });
    }

    /// `now` 是目前的視角（含玩家剛做的轉動），`center` 是物件現在的中心。
    pub fn step(&mut self, now: &CameraPose, center: Vec3, dt: f64) -> CameraPose {
        if self.side == FollowSide::First {
            return self.look_out(now, center, dt);
        }
        let (r, az, pitch) = around(now);
        let mut az = az.unwrap_or(self.az);
        let away: Vec3 = std::array::from_fn(|i| center[i] - now.target[i]);
        if std::mem::take(&mut self.fresh) {
            let ease = |from, to| Some(Ease { from, to, secs: START, elapsed: 0.0 });
            self.pitch = self.side.pitch(now.flat).and_then(|to| ease(pitch, to));
            self.gap = ease(length(away), 0.0);
        }
        let r = Ease::step(&mut self.dist, dt).unwrap_or(r);
        let pitch = Ease::step(&mut self.pitch, dt).unwrap_or(pitch);
        if let Some(last) = self.last.replace(center) {
            let (dx, dy) = (center[0] - last[0], center[1] - last[1]);
            if dt > 0.0 && dx.hypot(dy) > r * STILL * dt {
                let by = self.turn(dy.atan2(dx), az) * (1.0 - (-dt * TURN).exp());
                az += by.clamp(-SPIN * dt, SPIN * dt);
            }
        }
        self.az = az;
        let rest = (-dt * CATCH).exp();
        let limit = r * LAG + Ease::step(&mut self.gap, dt).unwrap_or(0.0);
        let left = length(away) * rest;
        let rest = if left > limit { rest * limit / left } else { rest };
        let target: Vec3 = std::array::from_fn(|i| center[i] - away[i] * rest);
        let back = offset(r, az, pitch);
        let pos = std::array::from_fn(|i| target[i] + back[i]);
        CameraPose { pos, target, ..*now }
    }

    /// 物件往 `heading` 走時，方位角還差多少。
    fn turn(&self, heading: f64, az: f64) -> f64 {
        let wrap = |a: f64| a - TAU * (a / TAU).round();
        match self.side {
            FollowSide::Behind => wrap(heading + PI - az),
            FollowSide::Side => {
                let near = wrap(heading + FRAC_PI_2 - az);
                if near.abs() > FRAC_PI_2 { wrap(near + PI) } else { near }
            }
            FollowSide::Top | FollowSide::Keep | FollowSide::First => 0.0,
        }
    }
}

/// 離開第一人稱：退到原來 `back` 的距離與仰角，方向留著，物件回到畫面中間。
pub fn step_back(now: &CameraPose, back: &CameraPose) -> CameraPose {
    let (r, _, pitch) = around(back);
    let away = offset(r, around(now).1.unwrap_or(-FRAC_PI_2), pitch);
    CameraPose { pos: std::array::from_fn(|i| now.pos[i] + away[i]), target: now.pos, ..*back }
}

/// 距離、方位角、仰角 → 從看著的位置到鏡頭。
fn offset(r: f64, az: f64, pitch: f64) -> Vec3 {
    let flat = r * pitch.cos();
    [flat * az.cos(), flat * az.sin(), r * pitch.sin()]
}

/// 搖桿的 (右, 上) 換成世界的 (X, Y)：往上推就是往畫面深處走。
/// 2D 從旁邊看時看不出深度，只留左右。
pub fn stick_on_ground(now: &CameraPose, stick: [f64; 2]) -> [f64; 2] {
    let (_, az, pitch) = around(now);
    let az = az.unwrap_or(-FRAC_PI_2);
    let up = if now.flat && pitch.abs() < LEVEL { 0.0 } else { stick[1] };
    let (sin, cos) = az.sin_cos();
    [-sin * stick[0] - cos * up, cos * stick[0] - sin * up]
}

fn length(v: Vec3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    /// 和 JS 版共用，由 `tools/glb-viewer/test/follow.mjs --write` 產生。
    const CASES: &str = include_str!("../../../../tools/glb-viewer/test/follow-cases.json");

    #[derive(Deserialize)]
    struct Case {
        side: String,
        #[serde(default)]
        flat: bool,
        pos: Vec3,
        target: Vec3,
        steps: Vec<Step>,
    }
    #[derive(Deserialize)]
    struct Step {
        dt: f64,
        center: Vec3,
        #[serde(default)]
        zoom: Option<[f64; 2]>,
        pos: Vec3,
        target: Vec3,
        ground: [f64; 2],
    }

    #[test]
    fn following_matches_the_html_viewer() {
        let cases: Vec<Case> = serde_json::from_str(CASES).unwrap();
        assert_eq!(cases.len(), 7);
        for c in cases {
            let mut follow = if c.side == "first" { Follow::first(40.0) } else { Follow::new(FollowSide::parse(&c.side)) };
            let start = CameraPose { pos: c.pos, target: c.target, fov: 35.0, flat: c.flat, roll: 0.0 };
            let mut now = start;
            for (i, s) in c.steps.iter().enumerate() {
                if let Some([times, secs]) = s.zoom {
                    follow.zoom(&now, times, secs, 0.0);
                }
                now = follow.step(&now, s.center, s.dt);
                let ground = stick_on_ground(&now, [0.0, 1.0]);
                let got = now.pos.iter().chain(&now.target).chain(&ground);
                let want = s.pos.iter().chain(&s.target).chain(&s.ground);
                assert!(got.zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{} 第 {i} 步：{now:?}", c.side);
            }
            if c.side == "first" {
                let out = step_back(&now, &start);
                assert_eq!(out.target, now.pos);
                assert!((around(&out).0 - around(&start).0).abs() < 1e-9);
                assert!((around(&out).1.unwrap() - around(&now).1.unwrap()).abs() < 1e-9);
            }
        }
    }
}
