//! 判斷擠出的範圍有沒有真的進到另一個實體裡；只看網格，不做布林。
use crate::{SketchRegion, Vec2};

/// 重疊不到這個深度（mm）只算貼著，不算穿過。
const TOUCH: f64 = 1e-3;

type Tri = [Vec2; 3];

/// 沿草圖法向從 0 擠到 `dist` 的範圍。
pub struct Sweep {
    tris: Vec<Tri>,
    min: Vec2,
    max: Vec2,
    from: f64,
    to: f64,
    /// 往外拔模時最多變寬多少。
    grow: f64,
}

impl Sweep {
    /// `draft` 單位是度，負值往外變寬。沒有區域時回 `None`。
    pub fn new<'a>(regions: impl IntoIterator<Item = &'a SketchRegion>, dist: f64, draft: f64) -> Option<Self> {
        let point = |p: &[f32]| [f64::from(p[0]), f64::from(p[1])];
        let tris: Vec<Tri> = regions
            .into_iter()
            .flat_map(|r| r.tris.chunks_exact(6))
            .map(|t| [point(&t[0..2]), point(&t[2..4]), point(&t[4..6])])
            .collect();
        let (min, max) = bounds(tris.iter().flatten())?;
        let grow = if draft < 0.0 { dist.abs() * (-draft).to_radians().tan() } else { 0.0 };
        Some(Self { tris, min, max, from: dist.min(0.0), to: dist.max(0.0), grow })
    }

    /// `m` 把網格座標換到草圖座標（欄優先）。
    pub fn enters(&self, positions: &[f32], indices: &[u32], m: &[f64; 16]) -> bool {
        let at = |i: &u32| {
            let i = *i as usize * 3;
            let p = positions.get(i..i + 3)?;
            let [x, y, z] = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
            Some([0, 1, 2].map(|k| m[k] * x + m[k + 4] * y + m[k + 8] * z + m[k + 12]))
        };
        let mesh: Vec<[[f64; 3]; 3]> =
            indices.chunks_exact(3).filter_map(|t| Some([at(&t[0])?, at(&t[1])?, at(&t[2])?])).collect();
        mesh.iter().any(|t| self.crosses(t)) || self.inside(&mesh)
    }

    /// 表面有一部分在範圍裡。
    fn crosses(&self, tri: &[[f64; 3]; 3]) -> bool {
        let above = clip(tri, self.from + TOUCH, 1.0);
        let part: Vec<Vec2> = clip(&above, self.to - TOUCH, -1.0).iter().map(|p| [p[0], p[1]]).collect();
        let Some((min, max)) = bounds(&part) else {
            return false;
        };
        let near = |i: usize| min[i] - self.grow < self.max[i] && max[i] + self.grow > self.min[i];
        near(0) && near(1) && self.tris.iter().any(|t| overlap(t, &part) > TOUCH - self.grow)
    }

    /// 表面都不在範圍裡，但整段範圍包在實體裡面。
    fn inside(&self, mesh: &[[[f64; 3]; 3]]) -> bool {
        let Some(t) = self.tris.iter().max_by(|a, b| area(a).total_cmp(&area(b))) else {
            return false;
        };
        let p = [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0];
        let mid = (self.from + self.to) / 2.0;
        mesh.iter().filter(|t| height_at(t, p).is_some_and(|z| z > mid)).count() % 2 == 1
    }
}

fn bounds<'a>(points: impl IntoIterator<Item = &'a Vec2>) -> Option<(Vec2, Vec2)> {
    points.into_iter().fold(None, |b, p| {
        let (min, max) = b.unwrap_or((*p, *p));
        Some(([min[0].min(p[0]), min[1].min(p[1])], [max[0].max(p[0]), max[1].max(p[1])]))
    })
}

fn area(t: &Tri) -> f64 {
    ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])).abs()
}

/// 只留下 z 在 `level` 之上（`side` 為 1）或之下（-1）的部分。
fn clip(poly: &[[f64; 3]], level: f64, side: f64) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, b) in poly.iter().enumerate() {
        let a = poly[(i + poly.len() - 1) % poly.len()];
        let (da, db) = ((a[2] - level) * side, (b[2] - level) * side);
        if (da < 0.0) != (db < 0.0) {
            let k = da / (da - db);
            out.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, level]);
        }
        if db >= 0.0 {
            out.push(*b);
        }
    }
    out
}

/// 兩個凸形重疊多深；分開時是負的距離（分離軸）。
fn overlap(a: &[Vec2], b: &[Vec2]) -> f64 {
    let mut depth = f64::INFINITY;
    for poly in [a, b] {
        for (i, q) in poly.iter().enumerate() {
            let p = poly[(i + poly.len() - 1) % poly.len()];
            let n = [q[1] - p[1], p[0] - q[0]];
            let len = n[0].hypot(n[1]);
            if len < 1e-9 {
                continue;
            }
            let span = |poly: &[Vec2]| {
                let along = poly.iter().map(|v| (v[0] * n[0] + v[1] * n[1]) / len);
                along.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            depth = depth.min((a1 - b0).min(b1 - a0));
        }
    }
    depth
}

/// 三角形在 `p` 正上方或正下方的高度；共用的邊只算給其中一個三角形。
fn height_at(t: &[[f64; 3]; 3], p: Vec2) -> Option<f64> {
    let mut inside = false;
    for i in 0..3 {
        let (a, b) = (t[i], t[(i + 2) % 3]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    let (u, v) = ([t[1][0] - t[0][0], t[1][1] - t[0][1]], [t[2][0] - t[0][0], t[2][1] - t[0][1]]);
    let det = u[0] * v[1] - u[1] * v[0];
    if !inside || det == 0.0 {
        return None;
    }
    let (x, y) = (p[0] - t[0][0], p[1] - t[0][1]);
    let (s, r) = ((x * v[1] - y * v[0]) / det, (u[0] * y - u[1] * x) / det);
    Some(t[0][2] + s * (t[1][2] - t[0][2]) + r * (t[2][2] - t[0][2]))
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
