//! 網格智慧特徵辨識（移植自 V16 `core/meshRecognize.ts` 與 `geom/meshPlan.ts`，純數學、不依賴幾何核心）。
//! 依序嘗試：旋轉體 → 螺旋扣件 → 單軸擠出輪廓；偵測成功只代表可以「試著重建」，
//! 重建結果還要通過 [`validate_reconstruction`] 守門員才採用。

mod candidates;
mod extrude;
mod gate;
mod helical;
mod plan;
mod profile;
mod revolve;

pub use candidates::curved_candidates;
pub use extrude::{detect_extrude, ExtrudeSpec};
pub use gate::{max_vertex_distance, validate_reconstruction, Accepted};
pub use helical::{detect_helical, DriveKind, HeadKind, HelicalSpec};
pub use plan::{plan_rebuild, RebuildKind, RebuildPlan};
pub use profile::{fit_closed_loop, slice_mesh_at_z, FittedLoop, ProfileSeg};
pub use revolve::{detect_revolve, RevolveSpec, SlotSpec};

use crate::{Vec2, Vec3, WeldedMesh};

pub(crate) fn dot3(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross3(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn sub3(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn len3(v: Vec3) -> f64 {
    dot3(v, v).sqrt()
}

pub(crate) fn norm3(v: Vec3) -> Vec3 {
    let l = len3(v);
    let l = if l > 0.0 { l } else { 1.0 };
    [v[0] / l, v[1] / l, v[2] / l]
}

pub(crate) fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let idx = (p / 100.0) * (s.len() - 1) as f64;
    let (lo, hi) = (idx.floor() as usize, idx.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (idx - lo as f64)
}

pub(crate) fn median(values: &[f64]) -> f64 {
    percentile(values, 50.0)
}

/// 軸向最小、最大值（空集合回傳（+∞, −∞））。
pub(crate) fn range(values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    values.into_iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// 右手剛體座標系：局部 → 原網格座標。
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

impl Frame {
    pub fn to_local(&self, p: Vec3) -> Vec3 {
        let d = sub3(p, self.origin);
        [dot3(d, self.x), dot3(d, self.y), dot3(d, self.z)]
    }

    /// column-major 4x4（把局部建構的實體轉回原網格座標）。
    pub fn to_world_matrix(&self) -> [f64; 16] {
        let (x, y, z, o) = (self.x, self.y, self.z, self.origin);
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2], 1.0]
    }
}

/// 偵測用的雙精度網格。
pub(crate) struct Tri {
    pub pos: Vec<Vec3>,
    pub tris: Vec<[usize; 3]>,
    pub volume: f64,
    pub min: Vec3,
    pub max: Vec3,
    pub diag: f64,
}

impl Tri {
    /// 空網格或索引超出範圍回傳 `None`。
    pub(crate) fn new(m: &WeldedMesh) -> Option<Self> {
        let pos: Vec<Vec3> = m.positions.chunks_exact(3).map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]).collect();
        let tris: Vec<[usize; 3]> = m.indices.chunks_exact(3).map(|t| [t[0] as usize, t[1] as usize, t[2] as usize]).collect();
        if tris.is_empty() || tris.iter().flatten().any(|&i| i >= pos.len()) || pos.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in &pos {
            for c in 0..3 {
                min[c] = min[c].min(p[c]);
                max[c] = max[c].max(p[c]);
            }
        }
        let volume = (tris.iter().map(|t| dot3(pos[t[0]], cross3(pos[t[1]], pos[t[2]]))).sum::<f64>() / 6.0).abs();
        let diag = len3(sub3(max, min));
        Some(Self { pos, tris, volume, min, max, diag: if diag > 0.0 { diag } else { 1.0 } })
    }

    pub(crate) fn project(&self, frame: &Frame) -> Vec<Vec3> {
        self.pos.iter().map(|&p| frame.to_local(p)).collect()
    }

    /// 三角形的單位法向與面積；退化三角形回傳 `None`。
    pub(crate) fn normal(&self, t: &[usize; 3]) -> Option<(Vec3, f64)> {
        let a = self.pos[t[0]];
        let n = cross3(sub3(self.pos[t[1]], a), sub3(self.pos[t[2]], a));
        let l = len3(n);
        (l >= 1e-12).then(|| ([n[0] / l, n[1] / l, n[2] / l], 0.5 * l))
    }
}

/// 法向正規化到上半球，讓兩端端蓋歸為同一方向。
pub(crate) fn upper_hemisphere(n: Vec3) -> Vec3 {
    if n[2] < 0.0 || (n[2].abs() < 1e-6 && (n[1] < 0.0 || (n[1].abs() < 1e-6 && n[0] < 0.0))) {
        [-n[0], -n[1], -n[2]]
    } else {
        n
    }
}

/// 面積加權的法向聚類，依面積由大到小。
pub(crate) fn normal_clusters(m: &Tri, same: f64, limit: usize) -> Vec<(Vec3, f64)> {
    let mut clusters: Vec<(Vec3, f64)> = Vec::new();
    for t in &m.tris {
        let Some((n, area)) = m.normal(t) else { continue };
        let n = upper_hemisphere(n);
        match clusters.iter().position(|c| dot3(c.0, n).abs() > same) {
            Some(i) => clusters[i].1 += area,
            None if clusters.len() < limit => clusters.push((n, area)),
            None => {}
        }
    }
    clusters.sort_by(|a, b| b.1.total_cmp(&a.1));
    clusters
}

/// 由 Z 軸方向建立右手座標系基底（回傳 x、y、z）。
pub(crate) fn basis_from_z(z_axis: Vec3) -> (Vec3, Vec3, Vec3) {
    let z = norm3(z_axis);
    let reference = if z[0].abs() < 0.8 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let y = norm3(cross3(z, reference));
    let x = norm3(cross3(y, z));
    (x, y, z)
}

/// 3x3 對稱矩陣 Jacobi 特徵分解，依特徵值由大到小回傳右手基底。
#[allow(clippy::needless_range_loop)]
fn jacobi_eigen3(mut a: [[f64; 3]; 3]) -> [Vec3; 3] {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..30 {
        let (mut p, mut q, mut mx) = (0, 1, a[0][1].abs());
        if a[0][2].abs() > mx {
            (p, q, mx) = (0, 2, a[0][2].abs());
        }
        if a[1][2].abs() > mx {
            (p, q, mx) = (1, 2, a[1][2].abs());
        }
        if mx < 1e-14 {
            break;
        }
        let (app, aqq, apq) = (a[p][p], a[q][q], a[p][q]);
        let tau = (aqq - app) / (2.0 * apq);
        let t = if tau >= 0.0 { 1.0 / (tau + (1.0 + tau * tau).sqrt()) } else { -1.0 / (-tau + (1.0 + tau * tau).sqrt()) };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for r in 0..3 {
            if r != p && r != q {
                let (arp, arq) = (a[r][p], a[r][q]);
                a[r][p] = c * arp - s * arq;
                a[p][r] = a[r][p];
                a[r][q] = s * arp + c * arq;
                a[q][r] = a[r][q];
            }
            let (vrp, vrq) = (v[r][p], v[r][q]);
            v[r][p] = c * vrp - s * vrq;
            v[r][q] = s * vrp + c * vrq;
        }
    }
    let mut pairs: Vec<(f64, Vec3)> = (0..3).map(|i| (a[i][i], norm3([v[0][i], v[1][i], v[2][i]]))).collect();
    pairs.sort_by(|u, w| w.0.total_cmp(&u.0));
    let (v0, v1) = (pairs[0].1, pairs[1].1);
    [v0, v1, norm3(cross3(v0, v1))]
}

pub(crate) fn vertex_pca_axes(pos: &[Vec3]) -> [Vec3; 3] {
    let n = pos.len().max(1) as f64;
    let mean: Vec3 = std::array::from_fn(|c| pos.iter().map(|p| p[c]).sum::<f64>() / n);
    let mut cov = [[0.0; 3]; 3];
    for p in pos {
        let d = sub3(*p, mean);
        for (i, row) in cov.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v += d[i] * d[j];
            }
        }
    }
    jacobi_eigen3(cov)
}

/// 2D 點群主方向：回傳（單位長軸方向、長軸跨距、垂直跨距）。
pub(crate) fn principal_2d(pts: &[Vec2]) -> (Vec2, f64, f64) {
    let n = pts.len().max(1) as f64;
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n;
    let (mut cxx, mut cxy, mut cyy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (dx, dy) = (p[0] - mx, p[1] - my);
        cxx += dx * dx;
        cxy += dx * dy;
        cyy += dy * dy;
    }
    let theta = 0.5 * f64::atan2(2.0 * cxy, cxx - cyy);
    let dir = [theta.cos(), theta.sin()];
    let perp = [-dir[1], dir[0]];
    let (l0, l1) = range(pts.iter().map(|p| (p[0] - mx) * dir[0] + (p[1] - my) * dir[1]));
    let (p0, p1) = range(pts.iter().map(|p| (p[0] - mx) * perp[0] + (p[1] - my) * perp[1]));
    if p1 - p0 > l1 - l0 {
        (perp, p1 - p0, l1 - l0)
    } else {
        (dir, l1 - l0, p1 - p0)
    }
}

#[cfg(test)]
mod tests;
