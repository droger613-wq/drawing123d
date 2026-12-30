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

/// 一個人形的全部關節點（群組座標，mm）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub points: [Vec3; POINTS],
}

impl Body {
    /// 從外框猜一個站著的人；手臂照外框的寬度張開。
    pub fn guess(lo: Vec3, hi: Vec3) -> Self {
        let (lo, hi) = (DVec3::from(lo), DVec3::from(hi));
        let size = (hi - lo).max(DVec3::splat(1.0));
        let (mid, tall) = ((lo + hi) * 0.5, size.z);
        let half = size.x * 0.5;
        let at = |x: f64, y: f64, z: f64| DVec3::new(mid.x + x, mid.y + y, lo.z + z * tall);
        let shoulder = (tall * 0.11).min(half * 0.6);
        let hip = (tall * 0.055).min(half * 0.4);
        let arm = tall * 0.42;
        let reach = (half * 0.96 - shoulder).clamp(0.0, arm);
        let drop = (arm * arm - reach * reach).sqrt() / tall;
        // 手臂上的一點：0 是肩膀、1 是指尖
        let along = |side: f64, f: f64| at(side * (shoulder + reach * f), 0.0, 0.81 - drop * f);
        let toe = (size.y * 0.45).min(tall * 0.12);
        let mut points = [DVec3::ZERO; POINTS];
        points[0] = at(0.0, 0.0, 0.53);
        points[1] = at(0.0, 0.0, 0.63);
        points[2] = at(0.0, 0.0, 0.85);
        points[HEAD_TOP] = at(0.0, 0.0, 1.0);
        for (k, side) in [1.0, -1.0].into_iter().enumerate() {
            for (n, f) in [0.0, 0.42, 0.8].into_iter().enumerate() {
                points[3 + k * 3 + n] = along(side, f);
            }
            points[HEAD_TOP + 1 + k] = along(side, 1.0);
            points[9 + k * 3] = at(side * hip, 0.0, 0.5);
            points[10 + k * 3] = at(side * hip, 0.0, 0.27);
            points[11 + k * 3] = at(side * hip, 0.0, 0.05);
            points[HEAD_TOP + 3 + k] = at(side * hip, -toe, 0.02);
        }
        Self { points: points.map(|p| p.to_array()) }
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
