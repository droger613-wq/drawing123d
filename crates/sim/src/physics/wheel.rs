//! 認出輪子：繞軸一圈的外形，外緣可倒角或圓角，中心可有軸孔。
//! 認出來就改用真正的圓柱，不然小平面與拆解出來的碎塊會卡住、滾不動。
//! 瀏覽器版不必重做：匯出檔帶的是這裡認好的圓柱。

use super::{MM, PhysBody, PhysBodyKind, PhysJoint, SimWorld, body_density, solid};
use crate::{MeshShape, ShapeMode};
use glam::DVec3;
use parry3d_f64::query;
use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::{Collider, ColliderHandle, SharedShape};
use rapier3d_f64::math::{Pose, Rotation, Vector};

/// 頂點離理想表面不到半徑的這個比例。
const SURFACE: f64 = 2e-3;
/// 外緣至少這麼多個不同角度才算圓；六角、十二角柱維持原樣。
const SIDES: usize = 21;
/// 軸孔半徑最多佔這麼多；更大的當成環，裡面要放得進東西。
const HOLE: f64 = 0.5;
/// 網格體積（補回軸孔）至少佔圓柱這麼多；排除有輻條、側面挖很多的。
const FILL: f64 = 0.9;

/// 一個認出來的輪子，物件自己的座標（公尺）。
pub(super) struct Wheel {
    at: Vector,
    axis: Vector,
    radius: f64,
    half: f64,
    /// 外緣倒角／圓角的大小。
    border: f64,
    /// 軸孔半徑；沒有孔是 0。
    pub(super) hole: f64,
    /// 網格的實際體積。
    volume: f64,
}

impl Wheel {
    fn pose(&self) -> Pose {
        Pose::from_parts(self.at, Rotation::from_rotation_arc(Vector::Y, self.axis))
    }

    pub(super) fn shape(&self) -> SharedShape {
        let c = self.border;
        let round = if c > 0.0 {
            SharedShape::round_cylinder(self.half - c, self.radius - c, c)
        } else {
            SharedShape::cylinder(self.half, self.radius)
        };
        SharedShape::compound(vec![(self.pose(), round)])
    }

    fn fit(&self) -> Fit {
        let whole = SharedShape::cylinder(self.half, self.radius);
        let volume = std::f64::consts::PI * self.radius * self.radius * self.half * 2.0;
        Fit { shape: self.shape(), weigh_as: SharedShape::compound(vec![(self.pose(), whole)]), density: self.volume / volume }
    }
}

/// `scale` 含 mm 換 m。
pub(super) fn find(mesh: &MeshShape, scale: DVec3) -> Option<Wheel> {
    let hull = mesh.clone().with_mode(ShapeMode::Hull).shape(scale).ok()?;
    let props = hull.mass_properties(1.0);
    let center = DVec3::new(props.local_com.x, props.local_com.y, props.local_com.z);
    let points: Vec<DVec3> = mesh.positions.iter().map(|p| DVec3::from_array(*p) * scale - center).collect();
    let volume = solid::volume(mesh) * (scale.x * scale.y * scale.z).abs();
    let convex = (props.mass() - volume).abs() <= props.mass() * solid::CONVEX_TOLERANCE;
    let mut tried: Vec<DVec3> = Vec::new();
    for t in &mesh.indices {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let Some(n) = (b - a).cross(c - a).try_normalize() else { continue };
        // 端面的法線就是軸；同一個方向只試一次
        if tried.iter().any(|m| m.dot(n).abs() > 0.99999) {
            continue;
        }
        tried.push(n);
        let Some([radius, half, border, hole]) = profile(&points, n, convex) else { continue };
        let filled = volume + std::f64::consts::PI * hole * hole * half * 2.0;
        if filled < std::f64::consts::PI * radius * radius * half * 2.0 * FILL {
            return None;
        }
        let v = |p: DVec3| Vector::new(p.x, p.y, p.z);
        return Some(Wheel { at: v(center), axis: v(n), radius, half, border, hole, volume });
    }
    None
}

/// 以 `axis` 為軸時的 [半徑, 半寬, 倒角, 孔半徑]；不是輪子回 `None`。
fn profile(points: &[DVec3], axis: DVec3, convex: bool) -> Option<[f64; 4]> {
    // 每一點：離軸多遠、沿軸多遠、角度
    let side = axis.any_orthonormal_vector();
    let other = axis.cross(side);
    let polar: Vec<[f64; 3]> = points
        .iter()
        .map(|p| [p.reject_from_normalized(axis).length(), p.dot(axis).abs(), p.dot(other).atan2(p.dot(side))])
        .collect();
    let most = |f: &dyn Fn(&[f64; 3]) -> Option<f64>| polar.iter().filter_map(f).fold(0.0, f64::max);
    let radius = most(&|p| Some(p[0]));
    let half = most(&|p| Some(p[1]));
    let near = radius * SURFACE;
    if radius <= 0.0 || half <= near {
        return None;
    }
    // 端面與側面離理想邊緣多遠；`tol` 內算在面上
    let border_at = |tol: f64| {
        let cut_out = radius - most(&|p| (p[1] >= half - tol).then_some(p[0]));
        let cut_in = half - most(&|p| (p[0] >= radius - tol).then_some(p[1]));
        if cut_out <= near && cut_in <= near {
            return Some(0.0);
        }
        ((cut_out - cut_in).abs() <= cut_out.max(cut_in) * 0.1 + near).then_some((cut_out + cut_in) / 2.0)
    };
    let surface = |p: &[f64; 3], border: f64| {
        let (dr, da) = (p[0] - (radius - border), p[1] - (half - border));
        let d = if dr > 0.0 && da > 0.0 { dr.hypot(da) } else { dr.max(da) };
        (d - border).abs() <= near
    };
    let fits = |border: &f64| {
        *border <= radius.min(half) * 0.5 && polar.iter().filter(|p| p[0] > radius * HOLE).all(|p| surface(p, *border))
    };
    // 圓角邊緣的頂點很密，放寬了會把最靠邊的幾圈當成端面、量得太小，所以先用嚴的
    let border = [near * 0.005, near].into_iter().filter_map(border_at).find(fits)?;
    let hole = if convex { 0.0 } else { most(&|p| (p[0] <= radius * HOLE).then_some(p[0])) };
    let mut angles: Vec<i64> = polar
        .iter()
        .filter(|p| p[0] >= radius - near && p[1] >= half - border - near)
        .map(|p| (p[2] * 1000.0).round() as i64)
        .collect();
    angles.sort_unstable();
    angles.dedup();
    (angles.len() >= SIDES && (convex || hole > 0.0)).then_some([radius, half, border, hole])
}

/// 一個物件改用的輪子外形。重量分布照外圍的大圓柱算
/// （引擎算圓角圓柱只看裡面那一層，輪子會滾太遠），密度再乘 `density` 讓總重照舊。
#[derive(Clone)]
pub(super) struct Fit {
    pub(super) shape: SharedShape,
    weigh_as: SharedShape,
    pub(super) density: f64,
}

impl Fit {
    pub(super) fn weigh(&self, c: &mut Collider, density: f64) {
        c.set_mass_properties(self.weigh_as.mass_properties(density * self.density));
    }
}

impl SimWorld {
    /// 每個物件建好、關節接好之後呼叫：倒角或有軸孔的輪子換成圓柱。
    /// 孔裡一開始就有別的東西（軸、插銷）的不換，不然會互相彈開。
    pub(super) fn fit_wheels(
        &mut self,
        bodies: &[PhysBody],
        joints: &[PhysJoint],
        parts: &[(RigidBodyHandle, ColliderHandle, DVec3)],
    ) -> Vec<Option<Fit>> {
        let mut out = Vec::with_capacity(bodies.len());
        for (i, b) in bodies.iter().enumerate() {
            let (handle, collider, scale) = parts[i];
            let found = (b.shape.mode != ShapeMode::Hull).then(|| find(&b.shape, scale * MM)).flatten();
            let wheel = found.filter(|w| (w.border > 0.0 || w.hole > 0.0) && !self.occupied(w, i, joints, parts));
            let fit = wheel.map(|w| w.fit());
            // 固定的網格要等改成會動時才換
            let now = b.kind != PhysBodyKind::Fixed || b.shape.mode == ShapeMode::Convex;
            if let Some(f) = fit.as_ref().filter(|_| now) {
                let c = &mut self.collider_set[collider];
                c.set_shape(f.shape.clone());
                if let Ok(d) = body_density(i, b, scale)
                    && d > 0.0
                {
                    f.weigh(c, d);
                }
                self.rb_set[handle].recompute_mass_properties_from_colliders(&self.collider_set);
            }
            out.push(fit);
        }
        out
    }

    /// 軸孔裡有沒有別的物件；用不碰撞的關節接著的不算。
    fn occupied(&self, w: &Wheel, me: usize, joints: &[PhysJoint], parts: &[(RigidBodyHandle, ColliderHandle, DVec3)]) -> bool {
        if w.hole <= 0.0 {
            return false;
        }
        let at = *self.collider_set[parts[me].1].position() * Pose::from_parts(w.at, Rotation::from_rotation_arc(Vector::Y, w.axis));
        let hole = SharedShape::cylinder(w.half, w.hole * 0.95);
        let joined = |j: usize| {
            let pair = |p: &PhysJoint| (p.a == me && p.b == Some(j)) || (p.a == j && p.b == Some(me));
            joints.iter().any(|p| !p.contacts_enabled && pair(p))
        };
        parts.iter().enumerate().any(|(j, (_, c, _))| {
            let other = &self.collider_set[*c];
            j != me && !joined(j) && query::intersection_test(&at, &*hole, other.position(), other.shape()).is_ok_and(|r| r.intersecting)
        })
    }
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
