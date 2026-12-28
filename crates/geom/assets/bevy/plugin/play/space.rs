//! 座標換算：Drawing123D 用 mm、Z 朝上，Bevy 用公尺、Y 朝上。

use bevy::prelude::*;
use geom::Vec3 as Point;
use geom::anim::math::{self, M4};

pub(super) fn from_mm(p: Point) -> Vec3 {
    direction(p) / 1000.0
}

pub(super) fn to_mm(p: Vec3) -> Point {
    to_direction(p).map(|v| v * 1000.0)
}

fn direction(v: Point) -> Vec3 {
    Vec3::new(v[0] as f32, v[2] as f32, -v[1] as f32)
}

pub(super) fn to_direction(v: Vec3) -> Point {
    [f64::from(v.x), -f64::from(v.z), f64::from(v.y)]
}

/// [`from_matrix`] 反過來。
pub(super) fn to_matrix(t: &Transform) -> M4 {
    let m = t.to_matrix();
    let axis = |v: Vec4| to_direction(v.truncate());
    let (x, y, z) = (axis(m.x_axis), axis(m.z_axis).map(|v| -v), axis(m.y_axis));
    let at = to_mm(m.w_axis.truncate());
    [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, at[0], at[1], at[2], 1.0]
}

/// 上一層座標裡的矩陣。
pub(super) fn from_matrix(m: &M4) -> Transform {
    let axis = |c| direction(math::column(m, c)).extend(0.0);
    let at = from_mm(math::origin(m)).extend(1.0);
    Transform::from_matrix(Mat4::from_cols(axis(0), axis(2), -axis(1), at))
}
