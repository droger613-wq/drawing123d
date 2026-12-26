//! 從旁邊掠過的不互相推。對應 `tools/glb-viewer/src/passing.js`；改一邊要一起改另一邊。
//!
//! 引擎會先算還差約 20 mm 的接觸，邊角對邊角時把路過的也當成迎面撞上。
//! 每一步前先看照現在的動法會不會碰到，不會的那一對這一步不施力。

use super::contact::{REACH, TOUCH_GAP};
use super::SimWorld;
use parry3d_f64::query::{self, ShapeCastOptions};
use rapier3d_f64::dynamics::RigidBody;
use rapier3d_f64::geometry::{Collider, ColliderHandle, ContactPair, SolverFlags};
use rapier3d_f64::math::{Pose, Rotation, Vector};
use rapier3d_f64::pipeline::{PairFilterContext, PhysicsHooks};
use std::collections::HashSet;

/// 一步裡相對移動不到這麼多（m）的不必看，推不動。
const SLOW: f64 = 0.00005;
/// 轉動時每移動這麼多（m）看一次。
const STRIDE: f64 = 0.003;

/// 這一步不施力的每一對；給引擎在算接觸時查。
pub(super) struct Passing(HashSet<(ColliderHandle, ColliderHandle)>);

impl PhysicsHooks for Passing {
    fn filter_contact_pair(&self, c: &PairFilterContext) -> Option<SolverFlags> {
        let skip = self.0.contains(&(c.collider1, c.collider2)) || self.0.contains(&(c.collider2, c.collider1));
        Some(if skip { SolverFlags::empty() } else { SolverFlags::default() })
    }
}

/// 這一步的動法：速度已加上重力。
struct Motion<'a> {
    rb: &'a RigidBody,
    linvel: Vector,
    angvel: Vector,
}

impl<'a> Motion<'a> {
    fn new(rb: &'a RigidBody, gravity: Vector, dt: f64) -> Self {
        if rb.is_fixed() {
            return Self { rb, linvel: Vector::ZERO, angvel: Vector::ZERO };
        }
        let fall = if rb.is_dynamic() { gravity * (rb.gravity_scale() * dt) } else { Vector::ZERO };
        Self { rb, linvel: rb.linvel() + fall, angvel: rb.angvel() }
    }

    fn at(&self, point: Vector) -> Vector {
        self.linvel + self.angvel.cross(point - self.rb.center_of_mass())
    }

    /// 走 `t` 秒後的姿態；繞重心轉。
    fn after(&self, t: f64) -> Pose {
        let now = self.rb.position();
        let com = self.rb.center_of_mass();
        let turn = Rotation::from_scaled_axis(self.angvel * t);
        Pose::from_parts(com + self.linvel * t + turn * (now.translation - com), turn * now.rotation)
    }
}

impl SimWorld {
    pub(super) fn passing(&self, gravity: Vector, dt: f64) -> Passing {
        let pairs = self.narrow_phase.contact_pairs();
        Passing(pairs.filter(|p| self.passes(p, gravity, dt)).map(|p| (p.collider1, p.collider2)).collect())
    }

    fn passes(&self, pair: &ContactPair, gravity: Vector, dt: f64) -> bool {
        let body = |h: ColliderHandle| -> Option<(&Collider, &RigidBody)> {
            let c = self.collider_set.get(h)?;
            Some((c, self.rb_set.get(c.parent()?)?))
        };
        let (Some((a, one)), Some((b, two))) = (body(pair.collider1), body(pair.collider2)) else {
            return false;
        };
        // 地面是無限大的平面，沒有從旁邊掠過的情況
        if a.shape().as_halfspace().is_some() || b.shape().as_halfspace().is_some() {
            return false;
        }
        let still = |rb: &RigidBody| rb.is_fixed() || rb.is_sleeping();
        if still(one) && still(two) {
            return false;
        }
        let Ok(Some(c)) = query::contact(a.position(), a.shape(), b.position(), b.shape(), REACH) else {
            return false;
        };
        let (one, two) = (Motion::new(one, gravity, dt), Motion::new(two, gravity, dt));
        let (v, w) = (one.at(c.point1), two.at(c.point2));
        let moved = (v - w).length() * dt;
        if c.dist <= TOUCH_GAP || moved < SLOW {
            return false;
        }
        if one.angvel == Vector::ZERO && two.angvel == Vector::ZERO {
            let options = ShapeCastOptions { target_distance: TOUCH_GAP, max_time_of_impact: dt, ..Default::default() };
            let hit = query::cast_shapes(a.position(), v, a.shape(), b.position(), w, b.shape(), options);
            return matches!(hit, Ok(None));
        }
        // 轉動時各點速度不同，沿路取幾個位置看
        let count = (moved / STRIDE).ceil().min(6.0) as usize;
        (1..=count).all(|k| {
            let t = dt * k as f64 / count as f64;
            let (p, q) = (one.after(t), two.after(t));
            query::distance(&p, a.shape(), &q, b.shape()).is_ok_and(|d| d.distance > TOUCH_GAP)
        })
    }
}

#[cfg(test)]
#[path = "passing_tests.rs"]
mod tests;
