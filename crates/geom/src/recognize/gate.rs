//! 精準度守門員：重建結果要與原網格在體積、外框、雙向表面距離上都夠接近才採用。

use super::{cross3, dot3, percentile, sub3, Tri};
use crate::{DisplayMesh, Vec3, WeldedMesh};
use std::collections::HashMap;

/// 通過守門員的誤差量。
#[derive(Clone, Copy, Debug)]
pub struct Accepted {
    pub rel_volume_error: f64,
    /// 外框最大差距／原網格對角線。
    pub bbox_error: f64,
    /// 雙向 95% 表面距離（mm）。
    pub d95: f64,
}

const VOLUME_LIMIT: f64 = 0.028;
const BBOX_LIMIT: f64 = 0.028;
const SAMPLES: usize = 320;
const GRID: i64 = 16;

fn point_triangle_dist_sq(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let sq = |v: Vec3| dot3(v, v);
    let (ab, ac, ap) = (sub3(b, a), sub3(c, a), sub3(p, a));
    let (d1, d2) = (dot3(ab, ap), dot3(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return sq(ap);
    }
    let bp = sub3(p, b);
    let (d3, d4) = (dot3(ab, bp), dot3(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return sq(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return sq(std::array::from_fn(|i| ap[i] - v * ab[i]));
    }
    let cp = sub3(p, c);
    let (d5, d6) = (dot3(ab, cp), dot3(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return sq(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return sq(std::array::from_fn(|i| ap[i] - w * ac[i]));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / (d4 - d3 + (d5 - d6));
        return sq(std::array::from_fn(|i| bp[i] - w * (c[i] - b[i])));
    }
    let denom = va + vb + vc;
    if denom == 0.0 {
        // 退化三角形
        return sq(ap).min(sq(bp)).min(sq(cp)).max(0.0);
    }
    let (v, w) = (vb / denom, vc / denom);
    let n = cross3(ab, ac);
    if dot3(n, n) == 0.0 {
        return sq(ap);
    }
    sq(std::array::from_fn(|i| ap[i] - ab[i] * v - ac[i] * w))
}

/// 取一部分頂點與三角形重心當樣本點。
fn sample_points(m: &Tri) -> Vec<Vec3> {
    let half = SAMPLES / 2;
    let mut pts: Vec<Vec3> = m.pos.iter().step_by((m.pos.len() / half).max(1)).take(half).copied().collect();
    let step = (m.tris.len() / (SAMPLES - pts.len())).max(1);
    let room = SAMPLES - pts.len();
    pts.extend(m.tris.iter().step_by(step).take(room).map(|t| std::array::from_fn::<f64, 3, _>(|c| (m.pos[t[0]][c] + m.pos[t[1]][c] + m.pos[t[2]][c]) / 3.0)));
    pts
}

/// 以均勻格加速，計算樣本點到目標網格表面的距離列表。
fn point_distances(pts: &[Vec3], target: &Tri) -> Vec<f64> {
    if pts.is_empty() {
        return Vec::new();
    }
    let pad = 1e-3;
    let size: Vec3 = std::array::from_fn(|c| (target.max[c] - target.min[c]).max(1e-4) + 2.0 * pad);
    let cell = |v: f64, c: usize| ((((v - (target.min[c] - pad)) / size[c]) * GRID as f64).floor() as i64).clamp(0, GRID - 1);
    let id = |x: i64, y: i64, z: i64| (x * GRID + y) * GRID + z;
    let corners = |t: &[usize; 3]| [target.pos[t[0]], target.pos[t[1]], target.pos[t[2]]];

    let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, t) in target.tris.iter().enumerate() {
        let v = corners(t);
        let lo: [i64; 3] = std::array::from_fn(|c| cell(v[0][c].min(v[1][c]).min(v[2][c]), c));
        let hi: [i64; 3] = std::array::from_fn(|c| cell(v[0][c].max(v[1][c]).max(v[2][c]), c));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    cells.entry(id(x, y, z)).or_default().push(i);
                }
            }
        }
    }

    let min_step = size[0].min(size[1]).min(size[2]) / GRID as f64;
    let mut seen = vec![0usize; target.tris.len()];
    pts.iter()
        .enumerate()
        .map(|(n, &p)| {
            let g: [i64; 3] = std::array::from_fn(|c| cell(p[c], c));
            let mut best = f64::INFINITY;
            let measure = |i: usize| {
                let v = corners(&target.tris[i]);
                point_triangle_dist_sq(p, v[0], v[1], v[2])
            };
            for rad in 0..=3 {
                let span = |c: usize| (g[c] - rad).max(0)..=(g[c] + rad).min(GRID - 1);
                for x in span(0) {
                    for y in span(1) {
                        for z in span(2) {
                            for &i in cells.get(&id(x, y, z)).into_iter().flatten() {
                                if seen[i] != n + 1 {
                                    seen[i] = n + 1;
                                    best = best.min(measure(i));
                                }
                            }
                        }
                    }
                }
                if best <= (rad as f64 * min_step).powi(2) {
                    break;
                }
            }
            if !best.is_finite() {
                best = (0..target.tris.len()).map(measure).fold(f64::INFINITY, f64::min);
            }
            best.sqrt()
        })
        .collect()
}

/// 樣本點到目標網格表面距離的第 95 百分位。
fn distance_p95(pts: &[Vec3], target: &Tri) -> f64 {
    let distances = point_distances(pts, target);
    if distances.is_empty() {
        return f64::INFINITY;
    }
    percentile(&distances, 95.0)
}

/// 各點到 `surface` 表面的最短距離（mm），順序同 `points`。網格空的或資料無效回傳 `None`。
pub fn surface_distances(points: &[Vec3], surface: &WeldedMesh) -> Option<Vec<f64>> {
    Some(point_distances(points, &Tri::new(surface)?))
}

/// 原網格所有頂點到結果網格表面的最大距離（mm）。
pub fn max_vertex_distance(source: &WeldedMesh, rebuilt: &DisplayMesh) -> Option<f64> {
    let src = Tri::new(source)?;
    let dst = Tri::new(&WeldedMesh { positions: rebuilt.positions.clone(), indices: rebuilt.indices.clone() })?;
    let distances = point_distances(&src.pos, &dst);
    distances.into_iter().fold(None, |acc, d| Some(acc.map_or(d, |a| a.max(d))))
}

/// 守門員（門檻同 V16）：單一實體、體積誤差 ≤ 2.8%、外框誤差 ≤ 2.8% 對角線、
/// 雙向 95% 表面距離 ≤ max(0.18 mm, 1.8% 對角線)。不通過回傳原因。
pub fn validate_reconstruction(input: &WeldedMesh, rebuilt: &DisplayMesh, solids: u32, faces: usize) -> Result<Accepted, String> {
    // 球面與環面整件只有一個面
    if solids != 1 || faces < 1 {
        return Err("重建結果不是單一有效實體".into());
    }
    let source = Tri::new(input).filter(|s| s.volume > 1e-6).ok_or("原網格體積無效")?;
    let output = Tri::new(&WeldedMesh { positions: rebuilt.positions.clone(), indices: rebuilt.indices.clone() }).ok_or("重建結果沒有可檢查的網格")?;

    let rel_volume_error = (rebuilt.volume.abs() - source.volume).abs() / source.volume;
    if rel_volume_error.is_nan() || rel_volume_error > VOLUME_LIMIT {
        return Err(format!("體積誤差 {:.2}% 超過門檻", rel_volume_error * 100.0));
    }
    let mut worst = 0.0_f64;
    for c in 0..3 {
        worst = worst.max((rebuilt.bbox.min[c] - source.min[c]).abs()).max((rebuilt.bbox.max[c] - source.max[c]).abs());
    }
    let bbox_error = worst / source.diag;
    if bbox_error.is_nan() || bbox_error > BBOX_LIMIT {
        return Err(format!("外框誤差 {:.2}% 超過門檻", bbox_error * 100.0));
    }
    let d95 = distance_p95(&sample_points(&source), &output).max(distance_p95(&sample_points(&output), &source));
    let limit = (0.018 * source.diag).max(0.18);
    if d95.is_nan() || d95 > limit {
        return Err(format!("表面 95% 距離誤差 {d95:.3} mm 超過 {limit:.3} mm"));
    }
    Ok(Accepted { rel_volume_error, bbox_error, d95 })
}
