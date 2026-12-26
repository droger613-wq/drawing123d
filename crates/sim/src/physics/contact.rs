//! 接觸判斷：哪些真的碰到，以及「碰撞後動態」與「撞地改向」在哪一步觸發。

use super::{PhysBody, PhysBodyKind, SimWorld, vec_m};
use parry3d_f64::query;
use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::{ColliderHandle, ContactPair};
use rapier3d_f64::math::Vector;

/// 距離在這以內算貼著（m）。
const TOUCH_GAP: f64 = 0.0005;

impl SimWorld {
    /// 引擎連還差約 20 mm 的都先列成接觸，記的距離也不一定是最新的；
    /// 有互相施力，或實際量到貼著，才算碰到。
    pub(super) fn really_touching(&self, pair: &ContactPair) -> bool {
        if !pair.has_any_active_contact() {
            return false;
        }
        if pair.total_impulse_magnitude() > 0.0 {
            return true;
        }
        let set = &self.collider_set;
        let (Some(a), Some(b)) = (set.get(pair.collider1), set.get(pair.collider2)) else {
            return false;
        };
        query::distance(a.position(), a.shape(), b.position(), b.shape()).is_ok_and(|d| d.distance <= TOUCH_GAP)
    }

    /// 碰撞喚醒：步進後檢查真的碰到的。碰撞後動態物件被動態／
    /// 運動學物件、或已被喚醒（或正在移動）的同類物件碰到時啟用
    /// 重力並疊加初始速度；只碰固定地面／牆不喚醒，靜置不醒來。
    /// 連鎖反應在下一步生效（本步新喚醒者下一步才算喚醒者）。
    /// 回傳本步新喚醒者（反彈方向在喚醒這一步生效，見 run）。
    pub(super) fn wake_contacts(
        &mut self,
        bodies: &[PhysBody],
        handles: &[RigidBodyHandle],
        colliders: &[ColliderHandle],
        awake: &mut [bool],
    ) -> Vec<bool> {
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
                if hit && self.really_touching(pair) {
                    wake_now[me] = true;
                }
            }
        }
        for (i, wake) in wake_now.iter().enumerate() {
            if !wake {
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
                    now[i] = bounce_dirs[i].is_some() && (was[i] || self.really_touching(pair));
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
