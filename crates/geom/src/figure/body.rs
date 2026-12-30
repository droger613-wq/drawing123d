//! 人形的關節點：從外框猜位置、左右對稱，以及變成一套骨架。
//!
//! 人物面朝 -Y，所以左手在 +X 那邊。

use super::{Bone, Rig};
use crate::{Transform, Vec3};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// 骨頭在人形裡是哪一根。做動作、伸手和拿東西都靠它找骨頭。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Hips,
    Chest,
    Head,
    LeftUpperArm,
    LeftForearm,
    LeftHand,
    RightUpperArm,
    RightForearm,
    RightHand,
    LeftThigh,
    LeftShin,
    LeftFoot,
    RightThigh,
    RightShin,
    RightFoot,
}

/// 照這個順序：每根骨頭、上一層，以及末端。末端是別根骨頭的起點，或 [`Role::ALL`] 後面的端點。
const BONES: [(Role, Option<usize>, usize); Role::ALL.len()] = [
    (Role::Hips, None, 1),
    (Role::Chest, Some(0), 2),
    (Role::Head, Some(1), HEAD_TOP),
    (Role::LeftUpperArm, Some(1), 4),
    (Role::LeftForearm, Some(3), 5),
    (Role::LeftHand, Some(4), HEAD_TOP + 1),
    (Role::RightUpperArm, Some(1), 7),
    (Role::RightForearm, Some(6), 8),
    (Role::RightHand, Some(7), HEAD_TOP + 2),
    (Role::LeftThigh, Some(0), 10),
    (Role::LeftShin, Some(9), 11),
    (Role::LeftFoot, Some(10), HEAD_TOP + 3),
    (Role::RightThigh, Some(0), 13),
    (Role::RightShin, Some(12), 14),
    (Role::RightFoot, Some(13), HEAD_TOP + 4),
];
const HEAD_TOP: usize = Role::ALL.len();
/// 關節加上頭頂、兩手指尖、兩腳尖。
pub const POINTS: usize = HEAD_TOP + 5;

/// 每個點的名字：前面是骨頭的起點，後面是末端。
pub const NAMES: [&str; POINTS] = [
    "hips",
    "chest",
    "head",
    "left_upper_arm",
    "left_forearm",
    "left_hand",
    "right_upper_arm",
    "right_forearm",
    "right_hand",
    "left_thigh",
    "left_shin",
    "left_foot",
    "right_thigh",
    "right_shin",
    "right_foot",
    "head_top",
    "left_fingers",
    "right_fingers",
    "left_toes",
    "right_toes",
];

impl Role {
    pub const ALL: [Self; 15] = [
        Self::Hips,
        Self::Chest,
        Self::Head,
        Self::LeftUpperArm,
        Self::LeftForearm,
        Self::LeftHand,
        Self::RightUpperArm,
        Self::RightForearm,
        Self::RightHand,
        Self::LeftThigh,
        Self::LeftShin,
        Self::LeftFoot,
        Self::RightThigh,
        Self::RightShin,
        Self::RightFoot,
    ];

    /// 名字，例如 `left_hand`。
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }

    /// 身體比四肢粗：量距離時把它們算近一點。
    pub(super) fn thickness(self) -> f64 {
        match self {
            Self::Hips | Self::Chest => 1.7,
            Self::Head => 2.0,
            _ => 1.0,
        }
    }
}

/// 大人的肩膀在身高的幾成。
const SHOULDER: f64 = 0.81;

/// 外框：左右前後的中間、腳底，以及大小。
struct Frame {
    mid: DVec3,
    floor: f64,
    tall: f64,
    half: f64,
    deep: f64,
}

/// 指尖離中線多遠、前後與高度（mm）。
struct Tip {
    out: f64,
    y: f64,
    z: f64,
}

impl Frame {
    fn new(lo: DVec3, hi: DVec3) -> Self {
        let size = (hi - lo).max(DVec3::splat(1.0));
        Self { mid: (lo + hi) * 0.5, floor: lo.z, tall: size.z, half: size.x * 0.5, deep: size.y }
    }

    /// 肩膀離中線多遠。
    fn shoulder(&self) -> f64 {
        (self.tall * 0.11).min(self.half * 0.6)
    }

    /// 肩膀在 `shoulder`（身高的幾成）、手臂和大人一樣長時，指尖在哪裡。
    fn hand(&self, shoulder: f64) -> Tip {
        let arm = self.tall * 0.42;
        let reach = (self.half * 0.96 - self.shoulder()).clamp(0.0, arm);
        let z = self.floor + shoulder * self.tall - (arm * arm - reach * reach).sqrt();
        Tip { out: self.shoulder() + reach, y: self.mid.y, z }
    }

    /// 手張開時最外側的點是指尖，往裡一段的點配一條直線就是手臂；看不出來是 `None`。
    fn arms(&self, points: &[DVec3]) -> Option<(f64, Tip)> {
        if self.half < self.tall * 0.25 {
            return None;
        }
        // 左右疊在一起看；`x` 是離中線多遠
        let out = |p: &DVec3| DVec3::new((p.x - self.mid.x).abs(), p.y, p.z);
        let mean = |ps: &[DVec3]| (!ps.is_empty()).then(|| ps.iter().sum::<DVec3>() / ps.len() as f64);
        let far: Vec<DVec3> = points.iter().map(out).filter(|p| p.x > self.half * 0.94).collect();
        let tip = mean(&far)?;
        let arm = (self.half * 0.7)..(self.half * 0.92);
        let near = |p: &DVec3| arm.contains(&p.x) && (p.z - tip.z).abs() < self.tall * 0.15;
        let near: Vec<DVec3> = points.iter().map(out).filter(near).collect();
        let c = mean(&near).unwrap_or(tip);
        let (up, wide) = near.iter().fold((0.0, 0.0), |(u, w), p| (u + (p.x - c.x) * (c.z - p.z), w + (p.x - c.x).powi(2)));
        let slope = if wide > 1e-6 { (up / wide).clamp(0.0, 1.5) } else { 0.0 };
        let z = |x: f64| c.z + slope * (c.x - x);
        let shoulder = (z(self.shoulder()) - self.floor) / self.tall;
        let end = self.half * 0.97;
        (0.3..0.9).contains(&shoulder).then_some((shoulder, Tip { out: end, y: tip.y, z: z(end) }))
    }

    /// 肩膀以下照大人的比例縮放。
    fn body(&self, shoulder: f64, tip: Tip) -> Body {
        let low = shoulder / SHOULDER;
        let at = |x: f64, y: f64, z: f64| DVec3::new(self.mid.x + x, self.mid.y + y, self.floor + z * self.tall);
        let hip = (self.tall * 0.055).min(self.half * 0.4);
        let toe = (self.deep * 0.45).min(self.tall * 0.12);
        let mut points = [DVec3::ZERO; POINTS];
        points[0] = at(0.0, 0.0, 0.53 * low);
        points[1] = at(0.0, 0.0, 0.63 * low);
        points[2] = at(0.0, 0.0, 0.85 * low);
        points[HEAD_TOP] = at(0.0, 0.0, 1.0);
        for (k, side) in [1.0, -1.0].into_iter().enumerate() {
            let from = at(side * self.shoulder(), 0.0, shoulder);
            let to = DVec3::new(self.mid.x + side * tip.out, tip.y, tip.z);
            for (n, f) in [0.0, 0.42, 0.8].into_iter().enumerate() {
                points[3 + k * 3 + n] = from.lerp(to, f);
            }
            points[HEAD_TOP + 1 + k] = to;
            points[9 + k * 3] = at(side * hip, 0.0, 0.5 * low);
            points[10 + k * 3] = at(side * hip, 0.0, 0.27 * low);
            points[11 + k * 3] = at(side * hip, 0.0, 0.05 * low);
            points[HEAD_TOP + 3 + k] = at(side * hip, -toe, 0.02 * low);
        }
        Body { points: points.map(|p| p.to_array()) }
    }
}

/// 一個人形的全部關節點（群組座標，mm）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub points: [Vec3; POINTS],
}

impl Body {
    /// 只知道外框時猜一個大人比例、站著的人；手臂照外框的寬度張開。
    pub fn guess(lo: Vec3, hi: Vec3) -> Self {
        let frame = Frame::new(lo.into(), hi.into());
        frame.body(SHOULDER, frame.hand(SHOULDER))
    }

    /// 從模型的點猜：手張開的人看手在多高、手臂多斜，推出肩膀，大頭矮身的人也對得上。
    pub fn fit(points: &[DVec3]) -> Self {
        let grow = |(lo, hi): (DVec3, DVec3), p: &DVec3| (lo.min(*p), hi.max(*p));
        let (lo, hi) = points.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), grow);
        if points.is_empty() {
            return Self::guess([0.0; 3], [0.0; 3]);
        }
        let frame = Frame::new(lo, hi);
        frame.arms(points).map_or_else(|| Self::guess(lo.to_array(), hi.to_array()), |(shoulder, tip)| frame.body(shoulder, tip))
    }

    /// 從 [`Body::rig`] 做的骨架讀回關節點；其他骨架是 `None`。
    pub fn of(rig: &Rig) -> Option<Self> {
        if rig.bones.len() != BONES.len() {
            return None;
        }
        let mut points = [DVec3::ZERO; POINTS];
        for (i, (b, (role, parent, end))) in rig.bones.iter().zip(&BONES).enumerate() {
            if b.role != Some(*role) || b.parent.map(usize::from) != *parent {
                return None;
            }
            points[i] = DVec3::from(b.rest.p) + parent.map_or(DVec3::ZERO, |p| points[p]);
            if *end >= HEAD_TOP {
                points[*end] = points[i] + DVec3::from(b.tip?);
            }
        }
        Some(Self { points: points.map(|p| p.to_array()) })
    }

    /// 另一邊對應的點；中間的點是自己。
    pub fn twin(point: usize) -> usize {
        match point {
            3..=5 | 9..=11 => point + 3,
            6..=8 | 12..=14 => point - 3,
            16 | 18 => point + 1,
            17 | 19 => point - 1,
            _ => point,
        }
    }

    /// 移動一個點；`both` 為真時另一邊照身體中線對稱移動，中間的點只上下前後動。
    pub fn move_point(&mut self, point: usize, to: Vec3, both: bool) {
        let Some(slot) = self.points.get_mut(point) else { return };
        *slot = to;
        let twin = Self::twin(point);
        if both && twin != point {
            let middle = self.points[0][0];
            self.points[twin] = [middle * 2.0 - to[0], to[1], to[2]];
        }
    }

    /// 每根骨頭的起點與末端。
    pub fn segments(&self) -> [(Role, DVec3, DVec3); Role::ALL.len()] {
        let at = |i: usize| DVec3::from(self.points[i]);
        std::array::from_fn(|i| (BONES[i].0, at(i), at(BONES[i].2)))
    }

    /// 骨頭的方向都和群組一致，做動作時角度才好懂。
    pub fn rig(&self, name: String) -> Rig {
        let at = |i: usize| DVec3::from(self.points[i]);
        let bone = |(i, (role, parent, end)): (usize, &(Role, Option<usize>, usize))| {
            let p = at(i) - parent.map_or(DVec3::ZERO, at);
            let rest = Transform { p: p.to_array(), ..Default::default() };
            let tip = (*end >= HEAD_TOP).then(|| (at(*end) - at(i)).to_array());
            Bone { name: NAMES[i].into(), role: Some(*role), parent: parent.map(|p| p as u16), rest, tip }
        };
        Rig { name, bones: BONES.iter().enumerate().map(bone).collect(), ..Default::default() }
    }
}
