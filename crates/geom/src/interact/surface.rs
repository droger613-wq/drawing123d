//! 三角形面上的最近點與平滑法向。

use crate::Vec3;
use crate::anim::math;
use std::collections::HashMap;

/// 相鄰三角形夾角小於此值時法向平滑相接，圓柱、球面走起來才不會一格一格轉。
const CREASE_DEG: f64 = 40.0;
/// 拖拉時不跳到法向幾乎相反的另一側（薄板的背面）。
const SAME_SIDE: f64 = -0.3;

#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub point: Vec3,
    pub normal: Vec3,
}

#[derive(Debug)]
struct Tri {
    p: [Vec3; 3],
    /// 三個角的平滑法向。
    n: [Vec3; 3],
    face: Vec3,
    center: Vec3,
    radius: f64,
}

#[derive(Debug)]
pub(super) struct Surface {
    tris: Vec<Tri>,
    /// 外框對角線長度。
    pub size: f64,
}

fn key(p: Vec3) -> [i64; 3] {
    p.map(|v| (v * 1000.0).round() as i64)
}

impl Surface {
    pub fn new(points: &[Vec3], tris: &[[u32; 3]]) -> Self {
        let mut out: Vec<Tri> = Vec::with_capacity(tris.len());
        // 每個角的面法向（以面積加權）
        let mut around: HashMap<[i64; 3], Vec<(Vec3, f64)>> = HashMap::new();
        for t in tris {
            let Some(p) = corners(points, t) else { continue };
            let area = math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0]));
            let Some(face) = math::normalize(area) else { continue };
            for c in p {
                around.entry(key(c)).or_default().push((face, math::len(area)));
            }
            let center = math::scale3(math::add(math::add(p[0], p[1]), p[2]), 1.0 / 3.0);
            let radius = p.iter().map(|c| math::dist(*c, center)).fold(0.0, f64::max);
            out.push(Tri { p, n: [face; 3], face, center, radius });
        }
        let limit = CREASE_DEG.to_radians().cos();
        for t in &mut out {
            t.n = t.p.map(|c| {
                let near = around[&key(c)].iter().filter(|(n, _)| math::dot(*n, t.face) > limit);
                let sum = near.fold([0.0; 3], |s, (n, w)| math::add(s, math::scale3(*n, *w)));
                math::normalize(sum).unwrap_or(t.face)
            });
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for c in out.iter().flat_map(|t| t.p) {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        let size = if out.is_empty() { 0.0 } else { math::dist(lo, hi) };
        Self { tris: out, size }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    /// 面上離 `p` 最近的點；給 `side` 時略過法向幾乎相反的三角形。
    pub fn nearest(&self, p: Vec3, side: Option<Vec3>) -> Option<Hit> {
        let mut best = f64::INFINITY;
        let mut hit = None;
        for t in &self.tris {
            if math::dist(p, t.center) - t.radius >= best || side.is_some_and(|s| math::dot(s, t.face) < SAME_SIDE) {
                continue;
            }
            let w = closest(p, &t.p);
            let point = blend(&t.p, w);
            let gap = math::dist(p, point);
            if gap < best - 1e-9 {
                best = gap;
                hit = Some(Hit { point, normal: math::normalize(blend(&t.n, w)).unwrap_or(t.face) });
            }
        }
        hit
    }
}

fn corners(points: &[Vec3], t: &[u32; 3]) -> Option<[Vec3; 3]> {
    let at = |i: u32| points.get(i as usize).copied();
    Some([at(t[0])?, at(t[1])?, at(t[2])?])
}

fn blend(v: &[Vec3; 3], w: [f64; 3]) -> Vec3 {
    std::array::from_fn(|k| v[0][k] * w[0] + v[1][k] * w[1] + v[2][k] * w[2])
}

/// 三角形上離 `p` 最近的點，以三個角的權重表示。
fn closest(p: Vec3, t: &[Vec3; 3]) -> [f64; 3] {
    let (ab, ac) = (math::sub(t[1], t[0]), math::sub(t[2], t[0]));
    let to = |c: Vec3| (math::dot(ab, math::sub(p, c)), math::dot(ac, math::sub(p, c)));
    let (d1, d2) = to(t[0]);
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let (d3, d4) = to(t[1]);
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let (d5, d6) = to(t[2]);
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 >= d3 && d5 >= d6 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let k = 1.0 / (va + vb + vc);
    [1.0 - (vb + vc) * k, vb * k, vc * k]
}
