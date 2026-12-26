//! 圓球與圓柱的滾動。對應 `tools/glb-viewer/src/rolling.js`；改一邊要一起改另一邊。
//!
//! 滾動阻力：引擎沒有，不加的話圓球在平地上永遠不會停。
//! 重算接觸：物件只動一點點時引擎沿用舊的接觸點，圓柱會被落後的接觸點越推越快。
//! 圓柱繞自己的軸轉多少外形都一樣，每步把外形轉開一點，引擎就會重算。
//! 慢到不重算時、瀏覽器版單精度的誤差仍會推它，所以碰著不動的東西時能量不能變多。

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
    /// 圓柱在物件自己座標裡的軸與半長；圓球沒有。
    axis: Option<Vector>,
    half: f64,
}

/// 動能加位能（每公斤的兩倍）；前一個只有動能。
fn energy(rb: &RigidBody, round: &Roller, axis: Vector, gravity: Vector) -> (f64, f64) {
    let (v, w) = (rb.linvel(), rb.angvel());
    let spin = w.dot(rb.position().rotation * axis);
    let square = round.radius * round.radius;
    let across = square / 4.0 + round.half * round.half / 3.0;
    let moving = v.length_squared() + square / 2.0 * spin * spin + across * (w.length_squared() - spin * spin).max(0.0);
    (moving, moving - 2.0 * gravity.dot(rb.center_of_mass()))
}

/// 步進前的能量。
pub(super) type Energies = Vec<(RigidBodyHandle, ColliderHandle, f64)>;

fn roller(shape: &SharedShape) -> Option<Roller> {
    let [(pose, part)] = shape.as_compound()?.shapes() else { return None };
    if let Some(b) = part.as_ball() {
        return Some(Roller { at: pose.translation, radius: b.radius, axis: None, half: 0.0 });
    }
    let (c, border) = match part.as_round_cylinder() {
        Some(r) => (&r.inner_shape, r.border_radius),
        None => (part.as_cylinder()?, 0.0),
    };
    Some(Roller { at: pose.translation, radius: c.radius + border, axis: Some(pose.rotation * Vector::Y), half: c.half_height + border })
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
        for (parent, h, Roller { at, radius, axis, .. }) in self.rollers() {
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

    pub(super) fn energies(&self, gravity: Vector) -> Energies {
        let each = |(parent, h, r): (RigidBodyHandle, ColliderHandle, Roller)| {
            Some((parent, h, energy(&self.rb_set[parent], &r, r.axis?, gravity).1))
        };
        self.rollers().into_iter().filter_map(each).collect()
    }

    /// 碰著的全是固定不動的東西，也沒有接關節。
    fn only_on_fixed(&self, parent: RigidBodyHandle, h: ColliderHandle) -> bool {
        let fixed = |c: ColliderHandle| {
            self.collider_set[c].parent().is_none_or(|p| self.rb_set[p].is_fixed())
        };
        let mut pushed = self.narrow_phase.contact_pairs_with(h).filter(|p| p.total_impulse_magnitude() > 0.0).peekable();
        pushed.peek().is_some()
            && pushed.all(|p| fixed(if p.collider1 == h { p.collider2 } else { p.collider1 }))
            && self.impulse_joints.attached_joints(parent).next().is_none()
    }

    /// 步進後：圓柱的能量不能憑空變多。
    pub(super) fn keep_energy(&mut self, before: &Energies, gravity: Vector) {
        for &(parent, h, was) in before {
            let Some(round) = roller(self.collider_set[h].shared_shape()) else { continue };
            let Some(axis) = round.axis else { continue };
            let (moving, all) = energy(&self.rb_set[parent], &round, axis, gravity);
            if all <= was || moving <= 0.0 || !self.only_on_fixed(parent, h) {
                continue;
            }
            let k = (1.0 - (all - was) / moving).max(0.0).sqrt();
            let rb = &mut self.rb_set[parent];
            let (v, w) = (rb.linvel() * k, rb.angvel() * k);
            rb.set_linvel(v, false);
            rb.set_angvel(w, false);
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
