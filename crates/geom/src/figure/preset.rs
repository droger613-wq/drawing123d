//! 幫人形做動作：把幾個時間點的姿勢變成軌道，以及內建的站、走、揮手等動作。
//!
//! 姿勢用角度寫，從立正（手臂垂下）算起，所以人物原本張開手或垂下手都通用。

use super::{Body, Channel, Motion, Rig, Role, Track};
use crate::{Transform, Vec3};
use glam::{DQuat, DVec3};

/// 一個時間點的姿勢。
#[derive(Clone, Debug, Default)]
pub struct Key {
    pub secs: f64,
    /// 骨頭繞 X、Y、Z 軸轉幾度（跟著上一層）；沒寫的和立正一樣。
    /// 往前是 X 的負值（手臂、大腿）；左手往外抬是 Y 的負值，右手是正值。
    pub turns: Vec<(Role, Vec3)>,
    /// 腳留在原地：身體跟著往下、往後。沒有時只讓腳踩在地上。
    pub still: bool,
}

/// 內建動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Stand,
    Walk,
    Run,
    Wave,
    Nod,
    Reach,
    PickUp,
    Sit,
}

impl Preset {
    pub const ALL: [Self; 8] =
        [Self::Stand, Self::Walk, Self::Run, Self::Wave, Self::Nod, Self::Reach, Self::PickUp, Self::Sit];

    pub fn name(self) -> &'static str {
        match self {
            Self::Stand => "stand",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Wave => "wave",
            Self::Nod => "nod",
            Self::Reach => "reach",
            Self::PickUp => "pick_up",
            Self::Sit => "sit",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn keys(self) -> Vec<Key> {
        match self {
            Self::Stand => stand(),
            Self::Walk => stride(1.0, [-26.0, 22.0], [6.0, 18.0], 48.0, [22.0, -14.0], 2.0),
            Self::Run => stride(0.64, [-48.0, 32.0], [22.0, 40.0], 95.0, [42.0, -85.0], 12.0),
            Self::Wave => wave(),
            Self::Nod => nod(),
            Self::Reach => reach(),
            Self::PickUp => pick_up(),
            Self::Sit => sit(),
        }
    }
}

const DOWN: DVec3 = DVec3::NEG_Z;
/// 垂下的手臂離身體幾度。
const OUT: f64 = 8.0;

fn key(secs: f64, turns: &[(Role, Vec3)]) -> Key {
    let mut turns = turns.to_vec();
    for (arm, out) in [(Role::LeftUpperArm, -OUT), (Role::RightUpperArm, OUT)] {
        if !turns.iter().any(|(r, _)| *r == arm) {
            turns.push((arm, [0.0, out, 0.0]));
        }
    }
    Key { secs, turns, still: false }
}

fn stand() -> Vec<Key> {
    let breath = |v: f64| [(Role::Chest, [v, 0.0, 0.0]), (Role::Head, [-v, 0.0, 0.0])];
    vec![key(0.0, &breath(0.0)), key(1.2, &breath(2.5)), key(2.4, &breath(0.0))]
}

/// 左右腳輪流往前的一圈：大腿往前與往後、膝蓋前腳與後腳、抬起的腳彎多少、手臂擺動與手肘、身體前傾。
fn stride(secs: f64, thigh: [f64; 2], shin: [f64; 2], lift: f64, arm: [f64; 2], lean: f64) -> Vec<Key> {
    use Role::*;
    let mix = |a: [f64; 2], b: [f64; 2], f: f64| [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
    // 踩著地的腳：前、正下方、後；另一隻腳：後、抬起來經過、往前跨時膝蓋還彎著、前
    let (front, under, back) = ([thigh[0], shin[0]], [0.0, shin[0]], [thigh[1], shin[1]]);
    let (lifted, over) = ([thigh[0] * 0.5, lift], [thigh[0] - 10.0, shin[0] + lift * 0.5]);
    let late = 0.52;
    let half = [
        (0.0, front, back, arm[0]),
        (0.25, under, lifted, 0.0),
        (0.25 * (1.0 + late), mix(under, back, late), over, -arm[0] * late),
    ];
    let one = |(at, stand, swing, arms): (f64, [f64; 2], [f64; 2], f64), left: bool| {
        let sides = |l: bool| if l { [LeftThigh, LeftShin, LeftFoot] } else { [RightThigh, RightShin, RightFoot] };
        let ([t1, s1, f1], [t2, s2, f2]) = (sides(left), sides(!left));
        let x = |r: Role, v: f64| (r, [v, 0.0, 0.0]);
        let arms = if left { arms } else { -arms };
        let toe = |leg: [f64; 2]| -(leg[0] + leg[1]) * 0.7;
        key(secs * at, &[
            x(t1, stand[0]), x(s1, stand[1]), x(f1, toe(stand)),
            x(t2, swing[0]), x(s2, swing[1]), x(f2, toe(swing)),
            (LeftUpperArm, [arms, -OUT, 0.0]), x(LeftForearm, arm[1]),
            (RightUpperArm, [-arms, OUT, 0.0]), x(RightForearm, arm[1]),
            x(Chest, lean), x(Head, -lean),
        ])
    };
    let left = half.map(|k| one(k, true));
    let right = half.map(|k| one((k.0 + 0.5, k.1, k.2, k.3), false));
    left.into_iter().chain(right).chain([one((1.0, front, back, arm[0]), true)]).collect()
}

fn wave() -> Vec<Key> {
    use Role::*;
    let up = |secs: f64, side: f64| key(secs, &[(RightUpperArm, [0.0, 125.0, 0.0]), (RightForearm, [0.0, 35.0 + side, 0.0])]);
    vec![key(0.0, &[]), up(0.4, 0.0), up(0.7, 28.0), up(1.0, -28.0), up(1.3, 28.0), up(1.6, 0.0), key(2.0, &[])]
}

fn nod() -> Vec<Key> {
    let head = |secs: f64, v: f64| key(secs, &[(Role::Head, [v, 0.0, 0.0])]);
    vec![head(0.0, 0.0), head(0.25, 20.0), head(0.5, 0.0), head(0.75, 20.0), head(1.1, 0.0)]
}

fn reach() -> Vec<Key> {
    use Role::*;
    let arm = |secs: f64, up: f64, bend: f64| {
        key(secs, &[(RightUpperArm, [up, OUT * 0.5, 0.0]), (RightForearm, [bend, 0.0, 0.0]), (Chest, [-up * 0.08, 0.0, 0.0])])
    };
    vec![key(0.0, &[]), arm(0.35, -40.0, -55.0), arm(0.7, -80.0, -5.0), arm(1.5, -80.0, -5.0), arm(1.85, -40.0, -55.0), key(2.2, &[])]
}

/// 兩腿一起彎；腳掌保持平的。
fn bent(secs: f64, thigh: f64, shin: f64, rest: &[(Role, Vec3)]) -> Key {
    use Role::*;
    let mut turns = rest.to_vec();
    for [t, s, f] in [[LeftThigh, LeftShin, LeftFoot], [RightThigh, RightShin, RightFoot]] {
        turns.extend([(t, [-thigh, 0.0, 0.0]), (s, [shin, 0.0, 0.0]), (f, [thigh - shin, 0.0, 0.0])]);
    }
    Key { still: true, ..key(secs, &turns) }
}

fn pick_up() -> Vec<Key> {
    use Role::*;
    let low = [
        (Chest, [35.0, 0.0, 0.0]),
        (Head, [-20.0, 0.0, 0.0]),
        (LeftUpperArm, [-65.0, 0.0, 0.0]),
        (RightUpperArm, [-65.0, 0.0, 0.0]),
    ];
    let hold = [
        (LeftUpperArm, [-25.0, -4.0, 0.0]),
        (RightUpperArm, [-25.0, 4.0, 0.0]),
        (LeftForearm, [-65.0, 0.0, 0.0]),
        (RightForearm, [-65.0, 0.0, 0.0]),
    ];
    vec![bent(0.0, 0.0, 0.0, &[]), bent(0.8, 85.0, 125.0, &low), bent(1.2, 85.0, 125.0, &low), bent(2.0, 0.0, 0.0, &hold)]
}

fn sit() -> Vec<Key> {
    use Role::*;
    let hands = [
        (LeftUpperArm, [-30.0, -4.0, 0.0]),
        (RightUpperArm, [-30.0, 4.0, 0.0]),
        (LeftForearm, [-50.0, 0.0, 0.0]),
        (RightForearm, [-50.0, 0.0, 0.0]),
    ];
    vec![bent(0.0, 0.0, 0.0, &[]), bent(0.9, 88.0, 88.0, &hands), bent(1.6, 88.0, 88.0, &hands)]
}

/// 手臂原本的方向轉到垂下的方向；其他骨頭不轉。
fn hang(body: &Body, role: Role) -> DQuat {
    use Role::*;
    if !matches!(role, LeftUpperArm | LeftForearm | LeftHand | RightUpperArm | RightForearm | RightHand) {
        return DQuat::IDENTITY;
    }
    let (_, a, b) = body.segments()[role as usize];
    let along = (b - a).normalize_or_zero();
    if along == DVec3::ZERO { DQuat::IDENTITY } else { DQuat::from_rotation_arc(along, DOWN) }
}

fn turned(deg: Vec3) -> DQuat {
    let [x, y, z] = deg.map(f64::to_radians);
    DQuat::from_rotation_z(z) * DQuat::from_rotation_y(y) * DQuat::from_rotation_x(x)
}

/// 照角度擺好的每根骨頭；`rig` 要是 [`Body::rig`] 做的。
fn posed(rig: &Rig, body: &Body, key: &Key) -> Vec<Transform> {
    let mut pose = rig.rest();
    for (i, role) in Role::ALL.into_iter().enumerate() {
        let deg = key.turns.iter().find(|(r, _)| *r == role).map_or([0.0; 3], |(_, d)| *d);
        let up = rig.bones[i].parent.map_or(DQuat::IDENTITY, |p| hang(body, Role::ALL[usize::from(p)]));
        pose[i].q = (up.inverse() * turned(deg) * hang(body, role)).normalize().to_array();
    }
    let still = rig.placed(&rig.rest());
    let now = rig.placed(&pose);
    let foot = |r: Role| {
        let i = r as usize;
        let tip = rig.bones[i].tip.map_or(DVec3::ZERO, DVec3::from);
        // 腳跟和腳尖較低的那一點踩在地上
        let low = |m: &glam::DMat4| m.w_axis.z.min(m.transform_point3(tip).z);
        (low(&still[i]) - low(&now[i]), still[i].w_axis.y - now[i].w_axis.y)
    };
    let (left, right) = (foot(Role::LeftFoot), foot(Role::RightFoot));
    // 身體上下移，讓較低的那隻腳剛好碰地
    pose[0].p[2] += left.0.max(right.0);
    if key.still {
        pose[0].p[1] += (left.1 + right.1) * 0.5;
    }
    pose
}

/// 幾個時間點的姿勢變成一段動作；和靜止姿勢一樣的骨頭不寫。
pub fn motion_from_poses(rig: &Rig, id: String, name: String, secs: f64, poses: &[(f64, Vec<Transform>)]) -> Motion {
    let times: Vec<f32> = poses.iter().map(|(t, _)| *t as f32).collect();
    let mut tracks = Vec::new();
    for (i, bone) in rig.bones.iter().enumerate() {
        let mut add = |channel: Channel, get: &dyn Fn(&Transform) -> Vec<f64>| {
            let rest = get(&bone.rest);
            let all: Vec<Vec<f64>> = poses.iter().map(|(_, p)| get(&p[i])).collect();
            if all.iter().flatten().zip(rest.iter().cycle()).any(|(a, b)| (a - b).abs() > 1e-6) {
                let values = all.iter().flatten().map(|v| *v as f32).collect();
                tracks.push(Track { bone: i as u16, channel, step: false, times: times.clone(), values });
            }
        };
        add(Channel::Move, &|t| t.p.to_vec());
        add(Channel::Turn, &|t| t.q.to_vec());
        add(Channel::Scale, &|t| t.s.to_vec());
    }
    Motion::new(id, name, secs, &tracks)
}

impl Rig {
    /// 用角度寫的姿勢做一段動作；長度到最後一個時間點。只有 [`Body::rig`] 做的骨架可以。
    pub fn motion_from_keys(&self, name: String, keys: &[Key]) -> Result<Motion, String> {
        let body = Body::of(self).ok_or("這個人物不是人形骨架，不能做動作")?;
        let ordered = keys.windows(2).all(|w| w[0].secs < w[1].secs) && keys.iter().all(|k| k.secs.is_finite() && k.secs >= 0.0);
        if keys.is_empty() || !ordered {
            return Err("動作的時間要由小到大".into());
        }
        let poses: Vec<_> = keys.iter().map(|k| (k.secs, posed(self, &body, k))).collect();
        Ok(motion_from_poses(self, self.next_motion_id(), name, keys[keys.len() - 1].secs, &poses))
    }

    /// 關節位置改過後，移動的軌道跟著換到新的位置。
    pub fn refit(&mut self, old: &Self) {
        for m in &mut self.motions {
            let Ok(mut tracks) = m.tracks() else { continue };
            for t in tracks.iter_mut().filter(|t| t.channel == Channel::Move) {
                let i = usize::from(t.bone);
                let (Some(a), Some(b)) = (old.bones.get(i), self.bones.get(i)) else { continue };
                let by: [f64; 3] = std::array::from_fn(|k| b.rest.p[k] - a.rest.p[k]);
                t.values.chunks_exact_mut(3).for_each(|v| (0..3).for_each(|k| v[k] += by[k] as f32));
            }
            *m = Motion::new(m.id.clone(), m.name.clone(), m.secs, &tracks);
        }
    }
}

#[cfg(test)]
#[path = "preset_tests.rs"]
mod tests;
