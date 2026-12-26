//! 圓球與圓柱的滾動。對應 `tools/glb-viewer/src/rolling.js`；改一邊要一起改另一邊。
//!
//! 滾動阻力：引擎沒有，不加的話圓球在平地上永遠不會停。
//! 重算接觸：物件只動一點點時引擎沿用舊的接觸點，圓柱會被落後的接觸點越推越快。
//! 圓柱繞自己的軸轉多少外形都一樣，每步把外形轉開一點，引擎就會重算。
//! 瀏覽器版是單精度，另外多一條「能量不能變多」。

use super::SimWorld;
use rapier3d_f64::dynamics::{RigidBody, RigidBodyHandle};
use rapier3d_f64::geometry::{ColliderHandle, SharedShape};
use rapier3d_f64::math::{Pose, Rotation, Vector};

/// 滾動阻力係數；坡度比這個還小時停得住。
const RESIST: f64 = 0.005;
/// 每步來回轉開這麼多（弧度）；超過引擎沿用接觸點的 1 度。
const TURN: f64 = 0.02;
/// 表面滾動比這個慢（m/s）就不必重算，才停得下來。
const CREEP: f64 = 0.002;

/// 整個就是一顆圓球或一根圓柱的物件。
#[derive(Clone, Copy)]
struct Roller {
    at: Vector,
    radius: f64,
    /// 物件自己座標裡的軸；圓球沒有。
    axis: Option<Vector>,
}

fn roller(shape: &SharedShape) -> Option<Roller> {
    let [(pose, part)] = shape.as_compound()?.shapes() else { return None };
    if let Some(b) = part.as_ball() {
        return Some(Roller { at: pose.translation, radius: b.radius, axis: None });
    }
    let c = part.as_cylinder()?;
    Some(Roller { at: pose.translation, radius: c.radius, axis: Some(pose.rotation * Vector::Y) })
}

impl SimWorld {
    fn rollers(&self) -> Vec<(RigidBodyHandle, ColliderHandle, Roller)> {
        let moving = |rb: &RigidBody| rb.is_dynamic() && !rb.is_sleeping();
        let found = self.collider_set.iter().filter_map(|(h, c)| {
            let parent = c.parent()?;
            let round = roller(c.shared_shape())?;
            moving(self.rb_set.get(parent)?).then_some((parent, h, round))
        });
        found.collect()
    }

    /// 步進前：把圓柱的外形轉開一點。
    pub(super) fn turn_cylinders(&mut self) {
        self.turned = !self.turned;
        let turn = if self.turned { TURN } else { -TURN };
        for (parent, h, Roller { at, radius, axis }) in self.rollers() {
            let (Some(axis), rb) = (axis, &self.rb_set[parent]) else { continue };
            let q = rb.position().rotation;
            if (rb.angvel().dot(q * axis) * radius).abs() < CREEP {
                continue;
            }
            let spun = 2.0 * Vector::new(q.x, q.y, q.z).dot(axis).atan2(q.w);
            let back = Rotation::from_axis_angle(axis, turn - spun);
            self.collider_set[h].set_position_wrt_parent(Pose::from_parts(at - back * at, back));
        }
    }

    /// 步進後：碰著東西的慢下來。
    pub(super) fn slow_rolling(&mut self, gravity: Vector, dt: f64) {
        for (parent, h, Roller { radius, axis, .. }) in self.rollers() {
            if !self.narrow_phase.contact_pairs_with(h).any(|p| p.total_impulse_magnitude() > 0.0) {
                continue;
            }
            let rb = &mut self.rb_set[parent];
            let w = rb.angvel();
            // 轉動慣量：圓球 2/5、圓柱 1/2 乘 m·r²
            let (spin, share) = match axis.map(|a| rb.position().rotation * a) {
                Some(n) => (n * w.dot(n), 0.5),
                None => (w, 0.4),
            };
            let speed = spin.length();
            if speed == 0.0 {
                continue;
            }
            let lost = RESIST * gravity.length() * rb.gravity_scale() * dt / (share * radius);
            rb.set_angvel(w - spin * (lost / speed).min(1.0), false);
        }
    }
}

#[cfg(test)]
#[path = "rolling_tests.rs"]
pub(super) mod tests;
