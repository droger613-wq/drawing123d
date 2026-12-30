//! 圓柱面和平面、和另一個圓柱面的接觸。

use super::region::Flat;
use super::{Contact, TOUCH, line_contact};
use crate::axis::round_face;
use crate::subpick::SolidPickTarget;
use glam::{DMat3, DVec3};

/// 兩條軸算平行的寬容度（夾角的正弦，約 0.06°）。
const PARALLEL: f64 = 1e-3;

/// 面上的一片：朝著哪個方向、占多寬、軸向範圍。
struct Strip {
    dir: DVec3,
    /// 離中間最遠的角度餘弦。
    spread: f64,
    lo: f64,
    hi: f64,
}

/// 圓柱面；圓角也是。
pub(super) struct Cylinder {
    center: DVec3,
    axis: DVec3,
    radius: f64,
    /// 實體在外側，也就是孔。
    hole: bool,
    strips: Vec<Strip>,
}

impl Cylinder {
    pub(super) fn new(t: &SolidPickTarget<'_>, face: u32, tris: &[[DVec3; 3]]) -> Option<Self> {
        let (c, z) = round_face(t.mesh, face, t.model)?;
        let axis = z.as_dvec3().normalize();
        let center = fit_center(c.as_dvec3(), axis, tris)?;
        let out = |p: DVec3| (p - center).reject_from_normalized(axis);
        let radius = tris.iter().flatten().map(|p| out(*p).length()).fold(0.0, f64::max);
        // 頂點都在圓柱面上；圓錐的半徑會變
        if radius < 1e-3 || tris.iter().flatten().any(|p| radius - out(*p).length() > 0.01 + radius * 1e-3) {
            return None;
        }
        let along = |p: &DVec3| (*p - center).dot(axis);
        let strips = tris.iter().filter_map(|t| {
            let dir = t.iter().map(|p| out(*p).normalize_or_zero()).sum::<DVec3>().try_normalize()?;
            let spread = t.iter().map(|p| out(*p).normalize_or_zero().dot(dir)).fold(1.0, f64::min);
            let lo = t.iter().map(along).fold(f64::INFINITY, f64::min);
            let hi = t.iter().map(along).fold(f64::NEG_INFINITY, f64::max);
            Some(Strip { dir, spread, lo, hi })
        });
        let strips: Vec<Strip> = strips.collect();
        let facing: f64 = tris.iter().map(|[a, b, c]| (*b - *a).cross(*c - *a).dot(out((*a + *b + *c) / 3.0))).sum();
        Some(Self { center, axis, radius, hole: facing < 0.0, strips })
    }

    /// 面朝 `dir` 那一條的軸向範圍；那個方向沒有面就是 `None`。
    fn extent(&self, dir: DVec3) -> Option<(f64, f64)> {
        let hits = self.strips.iter().filter(|s| s.dir.dot(dir) >= s.spread - 1e-4);
        hits.map(|s| (s.lo, s.hi)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// 兩個圓柱朝 `mine`、`theirs` 那一條共同的軸向範圍，以自己的軸向位置計。
    fn shared(&self, mine: DVec3, other: &Cylinder, theirs: DVec3) -> Option<(f64, f64)> {
        let (lo, hi) = self.extent(mine)?;
        let (a, b) = other.extent(theirs)?;
        let on = |t: f64| (other.center + other.axis * t - self.center).dot(self.axis);
        let (a, b) = (on(a).min(on(b)), on(a).max(on(b)));
        let (lo, hi) = (lo.max(a), hi.min(b));
        (hi - lo > 0.01).then_some((lo, hi))
    }

    fn line(&self, from: DVec3, (lo, hi): (f64, f64)) -> Contact {
        line_contact(from + self.axis * lo, from + self.axis * hi)
    }
}

/// 軸線位置用頂點重算：頂點就在圓柱面上，比三角形中心準。
fn fit_center(near: DVec3, axis: DVec3, tris: &[[DVec3; 3]]) -> Option<DVec3> {
    let (u, v) = axis.any_orthonormal_pair();
    let (mut m, mut b) = (DMat3::ZERO, DVec3::ZERO);
    for p in tris.iter().flatten() {
        let q = *p - near;
        let row = DVec3::new(q.dot(u), q.dot(v), 1.0);
        m += DMat3::from_cols(row * row.x, row * row.y, row);
        b += row * (row.x * row.x + row.y * row.y);
    }
    let s = m.inverse() * b;
    s.is_finite().then(|| near + (u * s.x + v * s.y) * 0.5)
}

/// 兩個平行的圓柱面：外切、內切，或軸插在同樣大小的孔裡。
pub(super) fn two_rounds(a: &Cylinder, b: &Cylinder) -> Option<Contact> {
    if a.axis.cross(b.axis).length() > PARALLEL || (a.hole && b.hole) {
        return None;
    }
    let (a, b) = if b.hole { (b, a) } else { (a, b) };
    let off = (b.center - a.center).reject_from_normalized(a.axis);
    let dist = off.length();
    if !a.hole {
        let gap = dist - a.radius - b.radius;
        let dir = off.try_normalize()?;
        let range = a.shared(dir, b, -dir).filter(|_| gap.abs() <= TOUCH)?;
        return Some(a.line(a.center + dir * (a.radius + gap * 0.5), range));
    }
    let gap = a.radius - b.radius - dist;
    if dist <= TOUCH && gap.abs() <= TOUCH {
        // 整圈貼著：取共同的軸線
        let range = b.strips.iter().find_map(|s| a.shared(s.dir, b, s.dir))?;
        return Some(a.line(a.center, range));
    }
    let dir = off.try_normalize()?;
    let range = a.shared(dir, b, dir).filter(|_| gap.abs() <= TOUCH)?;
    Some(a.line(a.center + dir * (a.radius - gap * 0.5), range))
}

/// 圓柱靠在平面上的線；平面有缺口時會有好幾段。
pub(super) fn on_flat(r: &Cylinder, f: &Flat) -> Vec<Contact> {
    let height = (r.center - f.point).dot(f.normal);
    if r.hole || r.axis.dot(f.normal).abs() > PARALLEL || (height - r.radius).abs() > TOUCH {
        return Vec::new();
    }
    let Some((lo, hi)) = r.extent(-f.normal) else { return Vec::new() };
    let from = r.center - f.normal * height;
    f.clip(from + r.axis * lo, from + r.axis * hi).into_iter().map(|[a, b]| line_contact(a, b)).collect()
}
