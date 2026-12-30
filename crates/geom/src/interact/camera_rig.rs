//! 鏡頭控制球：按住的方向換成鏡頭這一幀的移動。
//!
//! 方向以鏡頭看出去的為準。移動的快慢跟著視距，看小零件和看整棟房子一樣好控制。

use super::camera::NEAREST;
use super::camera_path::CameraAt;
use crate::Vec3;
use crate::anim::math::{add, cross, len, normalize, scale3 as scale, sub};

/// 每秒移動視距的多少。
const MOVE: f64 = 0.35;
/// 第一人稱每秒走幾個自己的高度。
const WALK: f64 = 0.9;

/// 各方向按著多少，-1 到 1 再乘上速度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigPush {
    pub right: f64,
    pub up: f64,
    pub ahead: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RigView {
    /// 全域：鏡頭自由移動。
    Free { flat: bool },
    /// 第三人稱：推著看著的物件沿地面走，鏡頭等距跟著。
    Around,
    /// 第一人稱：物件自己走，鏡頭在它的眼睛上。`reach` 大約是物件的高度。
    Eyes { reach: f64 },
}

pub fn rig_step(now: &CameraAt, push: &RigPush, view: RigView, dt: f64) -> CameraAt {
    let dist = len(sub(now.pos, now.target)).max(NEAREST);
    match view {
        RigView::Free { flat } => {
            let (right, up, ahead) = axes(now);
            let by = |k: f64| k * MOVE * dist * dt;
            let slide = add(scale(right, by(push.right)), scale(up, by(push.up)));
            if !flat {
                return shift(*now, add(slide, scale(ahead, by(push.ahead))));
            }
            // 2D 往前走看不出來，改成放大
            let closer = (dist * (-push.ahead * MOVE * dt).exp()).max(NEAREST);
            let moved = shift(*now, slide);
            CameraAt { pos: sub(moved.target, scale(ahead, closer)), ..moved }
        }
        RigView::Around => shift(*now, walk(now, push, MOVE * dist * dt)),
        RigView::Eyes { reach } => shift(*now, walk(now, push, WALK * reach * dt)),
    }
}

/// 離正上方、正下方多近就分不出左右；和 [`axes`] 用同一個界線。
const POLE: f64 = 0.0142;

/// 鏡頭的（左右, 上下, 歪斜）角度。正前方平視是 0，往右、往上、往右歪是正的。
/// 平常是鏡頭繞到物件的哪一邊；第一人稱（`first`）是頭轉向哪一邊。
pub fn rig_angles(c: &CameraAt, first: bool) -> [f64; 3] {
    let v = if first { sub(c.target, c.pos) } else { sub(c.pos, c.target) };
    let (mut x, mut y) = (v[0], v[1]);
    if x.hypot(y) <= len(v) * POLE {
        let (_, ahead) = level(c);
        (x, y) = if first { (ahead[0], ahead[1]) } else { (-ahead[0], -ahead[1]) };
    }
    let around = if first { x.atan2(y) } else { x.atan2(-y) };
    [around.to_degrees(), v[2].atan2(v[0].hypot(v[1])).to_degrees(), half_turn(c.roll)]
}

/// 轉到這些角度，遠近不變。
pub fn rig_aim(c: &CameraAt, first: bool, [around, over, lean]: [f64; 3]) -> CameraAt {
    let r = len(sub(c.pos, c.target));
    // 正上方沒有左右可言；要保留左右就差一點點
    let most = if half_turn(around).abs() < 0.05 { 90.0 } else { 89.15 };
    let (around, over) = (around.to_radians(), over.clamp(-most, most).to_radians());
    let (side, front) = (r * over.cos() * around.sin(), r * over.cos() * around.cos());
    let roll = half_turn(lean);
    if first {
        CameraAt { target: add(c.pos, [side, front, r * over.sin()]), roll, ..*c }
    } else {
        CameraAt { pos: add(c.target, [side, -front, r * over.sin()]), roll, ..*c }
    }
}

/// 換成 -180 到 180 度之間。
pub fn half_turn(deg: f64) -> f64 {
    let d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d == -180.0 { 180.0 } else { d }
}

/// 沿地面往鏡頭看的方向走，上下直接升降。
fn walk(now: &CameraAt, push: &RigPush, by: f64) -> Vec3 {
    let (right, ahead) = level(now);
    add(add(scale(right, push.right * by), scale(ahead, push.ahead * by)), [0.0, 0.0, push.up * by])
}

fn shift(c: CameraAt, by: Vec3) -> CameraAt {
    CameraAt { pos: add(c.pos, by), target: add(c.target, by), ..c }
}

/// 畫面的（右, 上, 前），含傾斜。和 `viewport::Camera::axes` 相同。
fn axes(c: &CameraAt) -> (Vec3, Vec3, Vec3) {
    let ahead = normalize(sub(c.target, c.pos)).unwrap_or([0.0, 1.0, 0.0]);
    let level = normalize(cross(ahead, [0.0, 0.0, 1.0])).filter(|_| ahead[2].abs() <= 0.9999);
    let right = level.unwrap_or([1.0, 0.0, 0.0]);
    let up = cross(right, ahead);
    let (sin, cos) = c.roll.to_radians().sin_cos();
    (sub(scale(right, cos), scale(up, sin)), add(scale(up, cos), scale(right, sin)), ahead)
}

/// 沿地面的（右, 前）；從正上方看時，前方是畫面的上方。
fn level(c: &CameraAt) -> (Vec3, Vec3) {
    let ([rx, ry, _], ..) = axes(&CameraAt { roll: 0.0, ..*c });
    ([rx, ry, 0.0], [-ry, rx, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: CameraAt = CameraAt { pos: [0.0, -100.0, 0.0], target: [0.0; 3], roll: 0.0 };

    /// 按住一秒。
    fn hold(from: CameraAt, push: RigPush, view: RigView) -> CameraAt {
        (0..60).fold(from, |c, _| rig_step(&c, &push, view, 1.0 / 60.0))
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
    }

    #[test]
    fn free_arrows_move_the_camera_the_way_it_looks() {
        let free = RigView::Free { flat: false };
        let go = |push| hold(START, push, free);
        let right = go(RigPush { right: 1.0, ..Default::default() });
        assert!(close(right.pos, [35.0, -100.0, 0.0]) && close(right.target, [35.0, 0.0, 0.0]), "{right:?}");
        assert!(close(go(RigPush { up: 1.0, ..Default::default() }).pos, [0.0, -100.0, 35.0]));
        let ahead = go(RigPush { ahead: 1.0, ..Default::default() });
        assert!(close(ahead.pos, [0.0, -65.0, 0.0]) && close(ahead.target, [0.0, 35.0, 0.0]), "{ahead:?}");
        // 往右歪 90 度之後，畫面的右邊是世界的下方
        let tilted = hold(CameraAt { roll: 90.0, ..START }, RigPush { right: 1.0, ..Default::default() }, free);
        assert!(close(tilted.pos, [0.0, -100.0, -35.0]), "{tilted:?}");
        // 2D 往前是放大，看著的位置不變
        let flat = hold(START, RigPush { ahead: 1.0, ..Default::default() }, RigView::Free { flat: true });
        assert!(flat.pos[1] > -75.0 && close(flat.target, [0.0; 3]), "{flat:?}");
    }

    #[test]
    fn typed_angles_turn_around_the_object_or_the_head() {
        assert_eq!(rig_angles(&START, false), [0.0, 0.0, 0.0], "正前方");
        let right = rig_aim(&START, false, [90.0, 0.0, 10.0]);
        assert!(close(right.pos, [100.0, 0.0, 0.0]) && close(right.target, START.target) && right.roll == 10.0, "{right:?}");
        let look = rig_aim(&START, true, [90.0, 0.0, 0.0]);
        assert!(close(look.pos, START.pos) && close(look.target, [100.0, -100.0, 0.0]), "轉頭看右邊：{look:?}");
        for first in [false, true] {
            for want in [[30.0, 45.0, -20.0], [-120.0, -60.0, 0.0], [180.0, 10.0, 180.0], [0.0, 90.0, 0.0]] {
                let got = rig_angles(&rig_aim(&START, first, want), first);
                assert!(close(got, want), "{want:?} -> {got:?}");
            }
            let top = rig_angles(&rig_aim(&START, first, [45.0, 90.0, 0.0]), first);
            assert!((top[0] - 45.0).abs() < 1e-6 && top[1] > 89.0, "從上面看也留著左右：{top:?}");
        }
        assert_eq!([half_turn(270.0), half_turn(-190.0), half_turn(-180.0)], [-90.0, 170.0, 180.0]);
    }

    #[test]
    fn third_person_pushes_the_object_along_the_ground_with_the_camera_behind_it() {
        // 從左後上方看
        let c = CameraAt { pos: [-60.0, -60.0, 80.0], roll: 25.0, ..START };
        let dist = len(sub(c.pos, c.target));
        let by = MOVE * dist * std::f64::consts::FRAC_1_SQRT_2;
        let go = |push| hold(c, push, RigView::Around);
        let ahead = go(RigPush { ahead: 1.0, ..Default::default() });
        assert!(close(ahead.target, [by, by, 0.0]), "往畫面裡面走，不會升降：{ahead:?}");
        assert!(close(sub(ahead.pos, ahead.target), sub(c.pos, c.target)), "鏡頭等距跟著，不是拉近");
        assert!(close(go(RigPush { right: 1.0, ..Default::default() }).target, [by, -by, 0.0]));
        assert!(close(go(RigPush { up: 1.0, ..Default::default() }).target, [0.0, 0.0, MOVE * dist]));
        // 正上方往下看，前是畫面的上方
        let top = CameraAt { pos: [0.0, 0.0, 100.0], ..START };
        let up = hold(top, RigPush { ahead: 1.0, ..Default::default() }, RigView::Around);
        assert!(close(up.target, [0.0, 35.0, 0.0]) && close(up.pos, [0.0, 35.0, 100.0]), "{up:?}");
    }

    #[test]
    fn first_person_walks_level_wherever_it_looks() {
        let view = RigView::Eyes { reach: 20.0 };
        // 往右上方看，走的時候仍然沿著地面，看的方向不變
        let c = CameraAt { target: [10.0, -90.0, 10.0], ..START };
        let walked = hold(c, RigPush { ahead: 1.0, ..Default::default() }, view);
        let by = 18.0 * std::f64::consts::FRAC_1_SQRT_2;
        assert!(close(walked.pos, [by, by - 100.0, 0.0]), "{walked:?}");
        assert!(close(sub(walked.target, walked.pos), sub(c.target, c.pos)), "{walked:?}");
        let side = hold(START, RigPush { right: 1.0, ..Default::default() }, view);
        assert!(close(side.pos, [18.0, -100.0, 0.0]), "{side:?}");
    }
}
