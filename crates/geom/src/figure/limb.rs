//! 手和腳：在骨架裡找到它們，彎到指定的位置，以及手上的東西怎麼拿。
//!
//! 自己裝的骨架看 [`Role`]，匯入的照常見的骨頭名稱找。座標是群組座標（Z 朝上、面朝 -Y）。

use super::{Rig, Role};
use crate::Transform;
use glam::{DMat4, DQuat, DVec3};

/// 彎腰最多幾度。
const LEAN: f64 = 65.0;
/// 蹲下時身體最多降低腿長的幾成。
const CROUCH: f64 = 0.7;

/// 一節一節連起來的三根骨頭：上臂、前臂、手，或大腿、小腿、腳。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Limb {
    root: usize,
    mid: usize,
    end: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Arm {
    limb: Limb,
    /// 拿東西的位置與手指的方向，手的座標。
    palm: DVec3,
    fingers: DVec3,
    /// 拿的東西在手的座標裡朝哪邊：長的方向、順著手臂、另一邊。
    axes: [DVec3; 3],
}

/// 一套骨架裡伸手要用到的骨頭。
#[derive(Clone, Debug, Default)]
pub(super) struct Limbs {
    /// 左手、右手。
    pub(super) arms: [Option<Arm>; 2],
    legs: Vec<Limb>,
    /// 彎腰時轉的骨頭：兩隻手臂共同的上一層。
    waist: Option<usize>,
    /// 蹲下時降低的骨頭：兩條腿共同的上一層。
    hips: Option<usize>,
}

/// 名稱是哪一邊：左是 0、右是 1。
fn side_of(name: &str) -> Option<usize> {
    let ends = |side: char| ['.', '_', '-', ' '].iter().any(|dot| name.ends_with(&[*dot, side].iter().collect::<String>()));
    if name.contains("left") || ends('l') {
        Some(0)
    } else if name.contains("right") || ends('r') {
        Some(1)
    } else {
        None
    }
}

fn has(name: &str, words: &[&str]) -> bool {
    words.iter().any(|w| name.contains(w))
}

/// 控制點和拿東西的掛點不是身體的一部分。
const HELPERS: &[&str] = &["ik", "slot", "control", "pole", "target", "twist", "roll"];
const HAND: [&[&str]; 3] = [&["upperarm", "upper_arm", "uparm", "arm"], &["forearm", "lowerarm", "lower_arm", "fore_arm"], &["hand", "wrist"]];
const FOOT: [&[&str]; 3] = [&["thigh", "upleg", "upperleg", "upper_leg"], &["shin", "calf", "lowerleg", "lower_leg", "leg"], &["foot", "ankle"]];

/// 一路往上的每一層骨頭。
fn ups(rig: &Rig, bone: usize) -> impl Iterator<Item = usize> + '_ {
    let up = |i: usize| rig.bones[i].parent.map(usize::from);
    std::iter::successors(up(bone), move |i| up(*i))
}

impl Limb {
    fn of_roles(rig: &Rig, roles: [Role; 3]) -> Option<Self> {
        let [root, mid, end] = roles.map(|r| rig.bones.iter().position(|b| b.role == Some(r)));
        Some(Self { root: root?, mid: mid?, end: end? })
    }

    /// 從最末端往上找名稱對得上的骨頭。
    fn of_names(rig: &Rig, side: usize, [root, mid, end]: [&[&str]; 3]) -> Option<Self> {
        let name = |i: usize| rig.bones[i].name.to_lowercase();
        let fits = |i: usize, words: &[&str]| has(&name(i), words) && !has(&name(i), HELPERS);
        let last = |word: &&str| (0..rig.bones.len()).find(|i| side_of(&name(*i)) == Some(side) && fits(*i, &[*word]));
        let end = end.iter().find_map(last)?;
        let mid = ups(rig, end).find(|i| fits(*i, mid))?;
        let root = ups(rig, mid).find(|i| fits(*i, root))?;
        Some(Self { root, mid, end })
    }

    /// 把末端彎到 `goal`；`tip` 是末端的位置，跟著中間那根骨頭動。`bend` 是手肘或膝蓋要朝哪邊。
    fn bend(self, rig: &Rig, pose: &mut [Transform], tip: DVec3, goal: DVec3, bend: DVec3) {
        let placed = rig.placed(pose);
        let (a, b) = (at(&placed[self.root]), at(&placed[self.mid]));
        let (up, low) = ((b - a).length(), (tip - b).length());
        let way = (goal - a).normalize_or(DVec3::NEG_Z);
        let far = (goal - a).length().clamp((up - low).abs() + 1e-6, (up + low - 1e-6).max((up - low).abs() + 1e-6));
        if up < 1e-6 || low < 1e-6 {
            return;
        }
        let side = (bend - way * bend.dot(way)).normalize_or(way.any_orthonormal_vector());
        let along = ((up * up + far * far - low * low) / (2.0 * far)).clamp(-up, up);
        let knee = a + way * along + side * (up * up - along * along).max(0.0).sqrt();
        let first = arc(b - a, knee - a);
        let second = arc(first * (tip - b), a + way * far - knee);
        turn(rig, pose, &placed, self.root, first);
        turn(rig, pose, &rig.placed(pose), self.mid, second);
    }
}

fn at(m: &DMat4) -> DVec3 {
    m.w_axis.truncate()
}

fn arc(from: DVec3, to: DVec3) -> DQuat {
    let (from, to) = (from.normalize_or_zero(), to.normalize_or_zero());
    if from == DVec3::ZERO || to == DVec3::ZERO { DQuat::IDENTITY } else { DQuat::from_rotation_arc(from, to) }
}

pub(super) fn spin(m: &DMat4) -> DQuat {
    m.to_scale_rotation_translation().1.normalize()
}

/// 骨頭在群組座標裡再轉 `by`。
fn turn(rig: &Rig, pose: &mut [Transform], placed: &[DMat4], bone: usize, by: DQuat) {
    let up = rig.bones[bone].parent.map_or(DQuat::IDENTITY, |p| spin(&placed[usize::from(p)]));
    let own = DQuat::from_array(pose[bone].q).normalize();
    pose[bone].q = (up.inverse() * by * up * own).normalize().to_array();
}

impl Arm {
    fn new(rig: &Rig, limb: Limb, side: usize, rest: &[DMat4]) -> Self {
        let hand = &rest[limb.end];
        let slot = rig.bones.iter().position(|b| {
            let name = b.name.to_lowercase();
            side_of(&name) == Some(side) && has(&name, &["handslot", "hand_slot", "weapon", "grip"])
        });
        let fore = at(hand) - at(&rest[limb.mid]);
        let tip = rig.bones[limb.end].tip.map(|t| hand.transform_point3(t.into()));
        let fingers = tip.map_or(fore, |t| t - at(hand)).normalize_or(DVec3::NEG_Z);
        let palm = match (slot, tip) {
            (Some(slot), _) => at(&rest[slot]),
            (_, Some(tip)) => at(hand).lerp(tip, 0.55),
            _ => at(hand) + fingers * fore.length() * 0.25,
        };
        // 手臂垂下時，拿的東西朝前
        let front = arc(fingers, DVec3::NEG_Z).inverse() * DVec3::NEG_Y;
        let into = spin(hand).inverse();
        let axes = [front, fingers, front.cross(fingers)].map(|v| into * v);
        Self { limb, palm: hand.inverse().transform_point3(palm), fingers: into * fingers, axes }
    }

    pub(super) fn hand(&self) -> usize {
        self.limb.end
    }

    pub(super) fn palm(&self) -> DVec3 {
        self.palm
    }

    pub(super) fn axes(&self) -> [DVec3; 3] {
        self.axes
    }

    /// 空手碰東西時用的那一點：手掌再往指尖一點。
    pub(super) fn touch(&self) -> DVec3 {
        self.palm + self.fingers * self.palm.length() * 0.5
    }
}

impl Limbs {
    pub(super) fn of(rig: &Rig) -> Self {
        use Role::*;
        let rest = rig.placed(&rig.rest());
        let arms = [[LeftUpperArm, LeftForearm, LeftHand], [RightUpperArm, RightForearm, RightHand]];
        let legs = [[LeftThigh, LeftShin, LeftFoot], [RightThigh, RightShin, RightFoot]];
        let find = |roles: [[Role; 3]; 2], names| [0, 1].map(|side| Limb::of_roles(rig, roles[side]).or_else(|| Limb::of_names(rig, side, names)));
        let (arms, legs) = (find(arms, HAND), find(legs, FOOT));
        let shared = |[a, b]: [Option<Limb>; 2]| {
            let other: Vec<usize> = ups(rig, b?.root).collect();
            ups(rig, a?.root).find(|i| other.contains(i))
        };
        let (waist, hips) = (shared(arms), shared(legs));
        let arms = [0, 1].map(|side| arms[side].map(|l| Arm::new(rig, l, side, &rest)));
        Self { arms, legs: legs.into_iter().flatten().collect(), waist, hips }
    }

    /// 手臂連身體往目標伸 `effort` 成；`touch` 是手要碰到目標的那一點（手的座標）。回傳離目標還差多少。
    fn stretch(&self, rig: &Rig, pose: &mut [Transform], arm: &Arm, touch: DVec3, goal: DVec3, effort: f64) -> f64 {
        let start = rig.placed(pose);
        let feet: Vec<DVec3> = self.legs.iter().map(|l| at(&start[l.end])).collect();
        let ground = feet.iter().map(|p| p.z).reduce(f64::min).unwrap_or(0.0);
        let shoulder = at(&start[arm.limb.root]);
        // 目標越低越要彎下去
        let low = ((shoulder.z - goal.z) / (shoulder.z - ground).max(1e-6)).clamp(0.0, 1.0);
        if let Some(hips) = self.hips.filter(|_| self.legs.len() == 2 && low * effort > 0.0) {
            let l = self.legs[0];
            let leg = (at(&start[l.root]) - at(&start[l.mid])).length() + (at(&start[l.mid]) - at(&start[l.end])).length();
            let up = rig.bones[hips].parent.map_or(DMat4::IDENTITY, |p| start[usize::from(p)]);
            let down = up.inverse().transform_vector3(DVec3::NEG_Z * leg * CROUCH * low * effort);
            pose[hips].p = (DVec3::from(pose[hips].p) + down).to_array();
            for (l, foot) in self.legs.iter().zip(&feet) {
                let tip = at(&rig.placed(pose)[l.end]);
                let sole = spin(&start[l.end]);
                l.bend(rig, pose, tip, *foot, DVec3::NEG_Y);
                let now = rig.placed(pose);
                // 腳掌保持平的
                turn(rig, pose, &now, l.end, sole * spin(&now[l.end]).inverse());
            }
        }
        if let Some(waist) = self.waist {
            let now = rig.placed(pose);
            let way = (goal - at(&now[arm.limb.root])).with_z(0.0).normalize_or(DVec3::NEG_Y);
            let deg = LEAN * effort * low.max(0.3);
            turn(rig, pose, &now, waist, DQuat::from_axis_angle(DVec3::Z.cross(way), deg.to_radians()));
        }
        let now = rig.placed(pose);
        let tip = now[arm.limb.end].transform_point3(touch);
        // 手肘朝下、稍微往外往後
        let out = at(&now[arm.limb.root]).x - self.waist.map_or(0.0, |w| at(&now[w]).x);
        arm.limb.bend(rig, pose, tip, goal, DVec3::new(0.4 * out.signum(), 0.3, -1.0));
        rig.placed(pose)[arm.limb.end].transform_point3(touch).distance(goal)
    }

    /// 伸手碰到 `goal` 的姿勢；構不到時彎腰、蹲下，只用剛好需要的程度。第二個是真的碰得到。
    pub(super) fn reach(&self, rig: &Rig, pose: &[Transform], arm: &Arm, touch: DVec3, goal: DVec3) -> (Vec<Transform>, bool) {
        let near = 1e-4 * (1.0 + goal.length());
        let attempt = |effort: f64| {
            let mut out = pose.to_vec();
            let miss = self.stretch(rig, &mut out, arm, touch, goal, effort);
            (out, miss < near)
        };
        let easy = attempt(0.0);
        if easy.1 {
            return easy;
        }
        let mut best = attempt(1.0);
        if !best.1 {
            return best;
        }
        let (mut short, mut enough) = (0.0, 1.0);
        for _ in 0..12 {
            let middle = (short + enough) * 0.5;
            let now = attempt(middle);
            if now.1 {
                (enough, best) = (middle, now);
            } else {
                short = middle;
            }
        }
        best
    }
}
