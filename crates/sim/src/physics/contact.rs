//! 接觸判斷：哪些真的碰到，以及「碰撞後動態」與「撞地改向」在哪一步觸發。

use super::{PhysBody, PhysBodyKind, SimWorld, vec_m};
use parry3d_f64::query;
use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::{Collider, ColliderHandle, ContactPair};
use rapier3d_f64::math::{Pose, Vector};

/// 距離在這以內算貼著（m）。
pub(super) const TOUCH_GAP: f64 = 0.0005;
/// 引擎會先算接觸的最遠距離（m），多留一點。
pub(super) const REACH: f64 = 0.03;

/// 等著被碰的物件步進前的姿態、速度與角速度。
pub(super) type Waiting = Option<(Pose, Vector, Vector)>;

impl SimWorld {
    /// 引擎連還差約 20 mm 的都先列成接觸，記的距離也不一定是最新的；
    /// 從旁邊掠過時甚至會先推一下。要真的碰到才算。`dt` 是一步的秒數。
    pub(super) fn really_touching(&self, pair: &ContactPair, dt: f64) -> bool {
        if !pair.has_any_active_contact() {
            return false;
        }
        let set = &self.collider_set;
        let (Some(a), Some(b)) = (set.get(pair.collider1), set.get(pair.collider2)) else {
            return false;
        };
        if pair.total_impulse_magnitude() <= 0.0 {
            return query::distance(a.position(), a.shape(), b.position(), b.shape())
                .is_ok_and(|d| d.distance <= TOUCH_GAP);
        }
        // 地面是無限大的平面，沒有從旁邊掠過的情況
        if a.shape().as_halfspace().is_some() || b.shape().as_halfspace().is_some() {
            return true;
        }
        // 被擋下的速度一步能走多遠；遠超過現在的距離就是真的撞到，只是已經彈開或轉走
        let body = |c: &Collider| c.parent().and_then(|h| self.rb_set.get(h));
        let light = |c: &Collider| body(c).filter(|rb| rb.is_dynamic()).map_or(0.0, |rb| 1.0 / rb.mass());
        let blocked = pair.total_impulse_magnitude() * (light(a) + light(b)) * dt;
        if blocked > REACH {
            return true;
        }
        let Ok(Some(c)) = query::contact(a.position(), a.shape(), b.position(), b.shape(), REACH) else {
            return false;
        };
        if blocked > 2.0 * c.dist {
            return true;
        }
        // 碰到後彈開的，這一步最多只會離開這麼遠
        let speed = |c: &Collider, at: Vector| {
            body(c).map_or(Vector::ZERO, |rb| rb.velocity_at_point(at))
        };
        let apart = (speed(b, c.point2) - speed(a, c.point1)).dot(c.normal1);
        c.dist <= TOUCH_GAP + 1.5 * apart.max(0.0) * dt
    }

    /// 還在等著被碰的物件，步進前的狀態。
    pub(super) fn waiting(&self, bodies: &[PhysBody], handles: &[RigidBodyHandle], awake: &[bool]) -> Vec<Waiting> {
        let still = |i: usize| bodies[i].kind == PhysBodyKind::WakeOnHit && !awake[i];
        let state = |i: usize| {
            let rb = &self.rb_set[handles[i]];
            (*rb.position(), rb.linvel(), rb.angvel())
        };
        (0..bodies.len()).map(|i| still(i).then(|| state(i))).collect()
    }

    /// 碰撞喚醒：步進後檢查真的碰到的。碰撞後動態物件被動態／
    /// 運動學物件、或已被喚醒（或正在移動）的同類物件碰到時啟用
    /// 重力並疊加初始速度；只碰固定地面／牆不喚醒，靜置不醒來。
    /// 連鎖反應在下一步生效（本步新喚醒者下一步才算喚醒者）。
    /// 沒碰到卻被引擎推了一下的，退回步進前（`before`）繼續等。
    /// 回傳本步新喚醒者（反彈方向在喚醒這一步生效，見 Scene::tick）。
    pub(super) fn wake_contacts(
        &mut self,
        bodies: &[PhysBody],
        handles: &[RigidBodyHandle],
        colliders: &[ColliderHandle],
        awake: &mut [bool],
        before: &[Waiting],
        dt: f64,
    ) -> Vec<bool> {
        let mut nudged = vec![false; bodies.len()];
        let mut wake_now = vec![false; bodies.len()];
        for pair in self.narrow_phase.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let (Some(i), Some(j)) = (
                colliders.iter().position(|c| *c == pair.collider1),
                colliders.iter().position(|c| *c == pair.collider2),
            ) else {
                continue;
            };
            for (me, other) in [(i, j), (j, i)] {
                if bodies[me].kind != PhysBodyKind::WakeOnHit || awake[me] {
                    continue;
                }
                let hit = match bodies[other].kind {
                    PhysBodyKind::Dynamic | PhysBodyKind::Kinematic => true,
                    PhysBodyKind::WakeOnHit => {
                        awake[other] || {
                            let v = self.rb_set[handles[other]].linvel();
                            v.x * v.x + v.y * v.y + v.z * v.z > 0.0001 // 10 mm/s
                        }
                    }
                    PhysBodyKind::Fixed => false,
                };
                if hit && self.really_touching(pair, dt) {
                    wake_now[me] = true;
                } else if hit && pair.total_impulse_magnitude() > 0.0 {
                    nudged[me] = true;
                }
            }
        }
        for (i, wake) in wake_now.iter().enumerate() {
            if !wake {
                if let (true, Some((pose, linvel, angvel))) = (nudged[i], before[i]) {
                    let rb = &mut self.rb_set[handles[i]];
                    rb.set_position(pose, true);
                    rb.set_linvel(linvel, true);
                    rb.set_angvel(angvel, true);
                }
                continue;
            }
            awake[i] = true;
            let b = &bodies[i];
            let rb = &mut self.rb_set[handles[i]];
            rb.set_gravity_scale(1.0, true);
            if b.linvel.iter().any(|v| *v != 0.0) {
                let v = rb.linvel() + vec_m(b.linvel);
                rb.set_linvel(v, true);
            }
            if b.angvel.iter().any(|v| *v != 0.0) {
                let w = rb.angvel()
                    + Vector::new(b.angvel[0], b.angvel[1], b.angvel[2]);
                rb.set_angvel(w, true);
            }
        }
        wake_now
    }

    /// 這一步剛碰到地面的物件；只看有反彈方向的，其他的用不到。
    /// `was` 是上一步的狀態，呼叫後更新。碰到之後要離開到引擎不再列為
    /// 接觸才算分開：滾動、小彈跳時不重複觸發，免得在地面上被反覆發射。
    pub(super) fn ground_hits(
        &self,
        colliders: &[ColliderHandle],
        bounce_dirs: &[Option<Vector>],
        ground: Option<ColliderHandle>,
        was: &mut [bool],
        dt: f64,
    ) -> Vec<bool> {
        let mut now = vec![false; colliders.len()];
        if let Some(ground) = ground {
            for pair in self.narrow_phase.contact_pairs().filter(|p| p.has_any_active_contact()) {
                let other = match (pair.collider1 == ground, pair.collider2 == ground) {
                    (true, _) => pair.collider2,
                    (_, true) => pair.collider1,
                    _ => continue,
                };
                if let Some(i) = colliders.iter().position(|c| *c == other) {
                    now[i] = bounce_dirs[i].is_some() && (was[i] || self.really_touching(pair, dt));
                }
            }
        }
        let hits = now.iter().zip(was.iter()).map(|(n, w)| *n && !*w).collect();
        was.copy_from_slice(&now);
        hits
    }
}

#[cfg(test)]
#[path = "contact_tests.rs"]
mod tests;
