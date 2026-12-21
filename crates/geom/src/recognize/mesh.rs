//! 偵測用的雙精度三角網格與法向聚類。
//!
//! 為什麼用雙精度自有網格：辨識要算體積、法向聚類與切片，f32 渲染
//! 網格的精度不足以分辨共平面與否；Tri 從 WeldedMesh 轉出後，偵測
//! 全程不碰幾何核心，失敗就整批丟棄、不污染原模型。

use super::frame::Frame;
use super::math::{cross3, dot3, len3, sub3, upper_hemisphere};
use crate::{Vec3, WeldedMesh};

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
