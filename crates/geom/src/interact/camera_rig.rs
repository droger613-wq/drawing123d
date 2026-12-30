//! 鏡頭控制球：按住的方向換成鏡頭這一幀的移動。
//!
//! 方向以鏡頭看出去的為準。移動的快慢跟著視距，看小零件和看整棟房子一樣好控制。

use super::camera::{CameraPose, NEAREST, around};
use super::camera_path::CameraAt;
use crate::Vec3;
use crate::anim::math::{add, cross, len, normalize, scale3 as scale, sub};
use std::f64::consts::FRAC_PI_2;

/// 每秒移動視距的多少、轉幾弧度、傾斜幾度。
const MOVE: f64 = 0.35;
const TURN: f64 = 0.9;
const TILT: f64 = 0.7;
const ROLL: f64 = 40.0;
/// 第一人稱每秒走幾個自己的高度。
const WALK: f64 = 0.9;
/// 仰角上限：到正上方就分不出左右。
const STEEPEST: f64 = 1.553;

/// 各方向按著多少，-1 到 1 再乘上速度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigPush {
    pub right: f64,
    pub up: f64,
    pub ahead: f64,
    /// 往右、往上轉。
    pub turn: f64,
    pub tilt: f64,
    /// 往右歪。
    pub roll: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RigView {
    /// 全域：鏡頭自由移動，繞著畫面中心轉。
    Free { flat: bool },
    /// 第三人稱：一直看著 `center`，最近到 `nearest`。
    Around { center: Vec3, nearest: f64 },
    /// 第一人稱：在原地轉頭，沿地面走。`reach` 大約是物件的高度。
    Eyes { reach: f64 },
}

pub fn rig_step(now: &CameraAt, push: &RigPush, view: RigView, dt: f64) -> CameraAt {
    let dist = len(sub(now.pos, now.target)).max(NEAREST);
    let next = CameraAt { roll: now.roll + push.roll * ROLL * dt, ..*now };
    let (turn, tilt) = (push.turn * TURN * dt, push.tilt * TILT * dt);
    let closer = |r: f64, least: f64| (r * (-push.ahead * MOVE * dt).exp()).max(least.min(r));
    match view {
        RigView::Free { flat } => {
            let (right, up, ahead) = axes(now);
            let by = |k: f64| k * MOVE * dist * dt;
            let mut target = add(now.target, add(scale(right, by(push.right)), scale(up, by(push.up))));
            // 2D 往前走看不出來，改成放大
            let r = if flat { closer(dist, NEAREST) } else { dist };
            if !flat {
                target = add(target, scale(ahead, by(push.ahead)));
            }
            swing(next, target, r, turn, tilt)
        }
        RigView::Around { center, nearest } => {
            let r = closer(dist, nearest.max(NEAREST));
            let side = |k: f64| k * MOVE * 2.0 * dt;
            swing(next, center, r, turn + side(push.right), tilt + side(push.up))
        }
        RigView::Eyes { reach } => {
            // 從看著的位置回頭看，方位角就是看出去的方向
            let (_, az, pitch) = around(&pose(now.target, now.pos));
            let az = az.unwrap_or(FRAC_PI_2);
            let (sin, cos) = az.sin_cos();
            let step = [cos * push.ahead + sin * push.right, sin * push.ahead - cos * push.right, push.up];
            let eye = add(now.pos, scale(step, WALK * reach * dt));
            let ahead = toward(az - turn, limit(pitch, tilt));
            CameraAt { pos: eye, target: add(eye, scale(ahead, reach.max(NEAREST))), ..next }
        }
    }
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

/// 方位角與仰角的方向。
fn toward(az: f64, pitch: f64) -> Vec3 {
    [pitch.cos() * az.cos(), pitch.cos() * az.sin(), pitch.sin()]
}

/// 仰角變化；已經超過上限的只能往回。
fn limit(pitch: f64, by: f64) -> f64 {
    let most = STEEPEST.max(pitch.abs());
    (pitch + by).clamp(-most, most)
}

/// 看著 `target`、離它 `r`，再繞著它轉。
fn swing(c: CameraAt, target: Vec3, r: f64, turn: f64, tilt: f64) -> CameraAt {
    let off = if turn == 0.0 && tilt == 0.0 {
        normalize(sub(c.pos, c.target)).unwrap_or([0.0, -1.0, 0.0])
    } else {
        let (_, az, pitch) = around(&pose(c.pos, c.target));
        toward(az.unwrap_or(-FRAC_PI_2) + turn, limit(pitch, tilt))
    };
    CameraAt { pos: add(target, scale(off, r)), target, ..c }
}

fn pose(pos: Vec3, target: Vec3) -> CameraPose {
    CameraPose { pos, target, fov: 0.0, flat: false }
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
    fn turning_keeps_the_distance_and_stops_at_the_top() {
        let push = RigPush { turn: 1.0, tilt: 1.0, roll: -1.0, ..Default::default() };
        let c = hold(START, push, RigView::Free { flat: false });
        let r = len(c.pos);
        assert!((r - 100.0).abs() < 1e-6 && c.pos[0] > 10.0 && c.pos[2] > 10.0, "{c:?}");
        assert!((c.roll + ROLL).abs() < 1e-9);
        let top = (0..5).fold(START, |c, _| hold(c, push, RigView::Free { flat: false }));
        assert!(top.pos[2] < 99.99 && top.pos[2] > 99.9, "{top:?}");
    }

    #[test]
    fn third_person_always_faces_the_object() {
        let view = RigView::Around { center: [5.0, 0.0, 0.0], nearest: 60.0 };
        let c = hold(START, RigPush { right: 1.0, up: 1.0, ..Default::default() }, view);
        assert!(close(c.target, [5.0, 0.0, 0.0]) && c.pos[0] > 20.0 && c.pos[2] > 20.0, "{c:?}");
        let near = (0..5).fold(c, |c, _| hold(c, RigPush { ahead: 1.0, ..Default::default() }, view));
        let r = len(sub(near.pos, near.target));
        assert!((r - 60.0).abs() < 1e-6, "停在物件外面：{r}");
    }

    #[test]
    fn first_person_looks_around_on_the_spot_and_walks_level() {
        let view = RigView::Eyes { reach: 20.0 };
        let c = hold(START, RigPush { turn: 1.0, tilt: 0.5, ..Default::default() }, view);
        assert!(close(c.pos, START.pos), "眼睛不動");
        assert!(c.target[0] > 10.0 && c.target[2] > 5.0, "往右、往上看：{c:?}");
        let walked = hold(c, RigPush { ahead: 1.0, ..Default::default() }, view);
        assert!(walked.pos[0] > c.pos[0] + 5.0 && walked.pos[2] == c.pos[2], "沿地面走：{walked:?}");
        let side = hold(START, RigPush { right: 1.0, ..Default::default() }, view);
        assert!(close(side.pos, [18.0, -100.0, 0.0]), "{side:?}");
    }
}
