//! 鏡頭控制球：按住的方向換成鏡頭這一幀的移動。
//!
//! 方向以鏡頭看出去的為準。移動的快慢跟著視距，看小零件和看整棟房子一樣好控制。

use super::camera::NEAREST;
use super::camera_path::CameraAt;
use crate::Vec3;
use crate::anim::math::{add, cross, dot, len, normalize, scale3 as scale, sub};

/// 每秒移動視距的多少、傾斜幾度。
const MOVE: f64 = 0.35;
const ROLL: f64 = 40.0;
/// 每秒轉幾弧度；仰角到正上方就分不出左右，所以有上限。
const TURN: f64 = 0.7;
const STEEPEST: f64 = 1.553;
/// 第一人稱每秒走幾個自己的高度。
const WALK: f64 = 0.9;

/// 各方向按著多少，-1 到 1 再乘上速度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigPush {
    pub right: f64,
    pub up: f64,
    pub ahead: f64,
    /// 往右歪。
    pub roll: f64,
    /// 鏡頭繞到右邊、繞到上面；第一人稱是往右看、往上看。
    pub turn: f64,
    pub tilt: f64,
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
    let next = CameraAt { roll: now.roll + push.roll * ROLL * dt, ..*now };
    let moved = travel(now, next, dist, push, view, dt);
    if push.turn == 0.0 && push.tilt == 0.0 {
        return moved;
    }
    let (turn, tilt) = (push.turn * TURN * dt, push.tilt * TURN * dt);
    if matches!(view, RigView::Eyes { .. }) {
        return CameraAt { target: add(moved.pos, swing(&moved, sub(moved.target, moved.pos), -turn, tilt)), ..moved };
    }
    CameraAt { pos: add(moved.target, swing(&moved, sub(moved.pos, moved.target), turn, tilt)), ..moved }
}

/// `v` 沿水平與上下轉一點，長度不變。`c` 是上下直看時分辨方向用的鏡頭。
fn swing(c: &CameraAt, v: Vec3, turn: f64, tilt: f64) -> Vec3 {
    let (r, flat) = (len(v), v[0].hypot(v[1]));
    let flat_way = if flat > r * 1e-6 {
        [v[0], v[1]]
    } else {
        // 直著往上或往下看：以畫面的上方當前方
        let (_, [x, y, _]) = level(c);
        let k = if dot(v, sub(c.target, c.pos)) < 0.0 { -1.0 } else { 1.0 };
        [x * k, y * k]
    };
    let az = flat_way[1].atan2(flat_way[0]) + turn;
    let pitch = v[2].atan2(flat);
    let most = STEEPEST.max(pitch.abs());
    let pitch = (pitch + tilt).clamp(-most, most);
    [r * pitch.cos() * az.cos(), r * pitch.cos() * az.sin(), r * pitch.sin()]
}

fn travel(now: &CameraAt, next: CameraAt, dist: f64, push: &RigPush, view: RigView, dt: f64) -> CameraAt {
    match view {
        RigView::Free { flat } => {
            let (right, up, ahead) = axes(now);
            let by = |k: f64| k * MOVE * dist * dt;
            let slide = add(scale(right, by(push.right)), scale(up, by(push.up)));
            if !flat {
                return shift(next, add(slide, scale(ahead, by(push.ahead))));
            }
            // 2D 往前走看不出來，改成放大
            let closer = (dist * (-push.ahead * MOVE * dt).exp()).max(NEAREST);
            let moved = shift(next, slide);
            CameraAt { pos: sub(moved.target, scale(ahead, closer)), ..moved }
        }
        RigView::Around => shift(next, walk(now, push, MOVE * dist * dt)),
        RigView::Eyes { reach } => shift(next, walk(now, push, WALK * reach * dt)),
    }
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
    fn curved_arrows_go_around_what_is_looked_at_and_stop_at_the_top() {
        let push = RigPush { turn: 1.0, tilt: 1.0, roll: -1.0, ..Default::default() };
        for view in [RigView::Free { flat: false }, RigView::Around] {
            let c = hold(START, push, view);
            assert!((len(c.pos) - 100.0).abs() < 1e-6 && c.pos[0] > 10.0 && c.pos[2] > 10.0, "{c:?}");
            assert!(close(c.target, [0.0; 3]) && (c.roll + ROLL).abs() < 1e-9);
            let top = (0..5).fold(START, |c, _| hold(c, push, view));
            assert!(top.pos[2] < 99.99 && top.pos[2] > 99.9, "{top:?}");
        }
        let above = CameraAt { pos: [0.0, 0.0, 100.0], ..START };
        let ahead = hold(above, RigPush { tilt: 1.0, ..Default::default() }, RigView::Eyes { reach: 20.0 });
        assert!(ahead.target[1] > 10.0 && ahead.target[0].abs() < 1e-6, "低頭看著地面再抬頭，看向前方：{ahead:?}");
        let down = hold(above, RigPush { tilt: -1.0, ..Default::default() }, RigView::Around);
        assert!(down.pos[1] < -10.0 && down.pos[0].abs() < 1e-6, "從正上方往下轉，回到前面：{down:?}");
        // 第一人稱在原地轉頭
        let looked = hold(START, push, RigView::Eyes { reach: 20.0 });
        assert!(close(looked.pos, START.pos) && looked.target[0] > 10.0 && looked.target[2] > 10.0, "{looked:?}");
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
