//! 偏差熱力圖的計算：實體表面到原網格的距離（上色用），以及原網格到實體的距離（找漏做的部分）。
//! 只吃網格資料，不碰 App 與介面。

use geom::recognize::surface_distances;
use geom::{DisplayMesh, WeldedMesh};
use glam::{DMat4, DVec3};

/// 細分後三角形數量上限。
const MAX_PATCHES: usize = 30_000;
/// 細分邊長＝實體外框對角線 ÷ 此值。
const DIVISIONS: f64 = 80.0;
/// 反向比對最多取樣的網格頂點數。
const MAX_REFERENCE_SAMPLES: usize = 3_000;

/// 上色用的小三角形（世界座標）與它到原網格的距離（mm）。
pub(crate) struct Patch {
    pub tri: [DVec3; 3],
    pub dist: f64,
}

pub(crate) struct Deviation {
    pub patches: Vec<Patch>,
    /// 實體到網格：面積加權平均與最大值（mm）。
    pub mean: f64,
    pub max: f64,
    /// 網格到實體：95 百分位與最大值（mm）。
    pub missing_p95: f64,
    pub missing_max: f64,
}

#[derive(PartialEq, Eq, Debug)]
pub(crate) enum DeviationError {
    /// 資料空的或壞掉。
    Invalid,
    /// 兩者的外框沒有重疊，比了沒有意義。
    Apart,
}

fn area(t: &[DVec3; 3]) -> f64 {
    (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5
}

impl Deviation {
    /// 距離在 `tolerance` 以內的面積比例（0–1）。
    pub(crate) fn within(&self, tolerance: f64) -> f64 {
        let (mut ok, mut all) = (0.0, 0.0);
        for p in &self.patches {
            let a = area(&p.tri);
            all += a;
            if p.dist <= tolerance {
                ok += a;
            }
        }
        if all > 0.0 { ok / all } else { 0.0 }
    }
}

fn world_tris(mesh: &DisplayMesh, world: &DMat4) -> Vec<[DVec3; 3]> {
    let vert = |i: u32| {
        let p = mesh.positions.get(i as usize * 3..i as usize * 3 + 3)?;
        Some(world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))))
    };
    mesh.indices
        .chunks_exact(3)
        .filter_map(|t| Some([vert(t[0])?, vert(t[1])?, vert(t[2])?]))
        .collect()
}

/// 反覆對半切最長邊，直到每條邊不超過 `edge`；超過數量上限回傳 `None`。
fn subdivide(tris: &[[DVec3; 3]], edge: f64) -> Option<Vec<[DVec3; 3]>> {
    let mut out = Vec::new();
    let mut stack: Vec<[DVec3; 3]> = tris.to_vec();
    while let Some(t) = stack.pop() {
        if out.len() + stack.len() >= MAX_PATCHES {
            return None;
        }
        let len = |i: usize| t[i].distance(t[(i + 1) % 3]);
        let i = (0..3).max_by(|&a, &b| len(a).total_cmp(&len(b))).unwrap_or(0);
        if len(i) <= edge {
            out.push(t);
            continue;
        }
        let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
        let m = (a + b) * 0.5;
        stack.push([a, m, c]);
        stack.push([m, b, c]);
    }
    Some(out)
}

fn bounds(points: impl Iterator<Item = DVec3>) -> (DVec3, DVec3) {
    points.fold((DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)), |(lo, hi), p| (lo.min(p), hi.max(p)))
}

fn welded(points: impl Iterator<Item = DVec3>, indices: Vec<u32>) -> WeldedMesh {
    let positions = points.flat_map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect();
    WeldedMesh { positions, indices }
}

/// `reference` 是原網格（局部座標＋世界矩陣），`targets` 是要比對的實體顯示網格。
pub(crate) fn compare(
    reference: &WeldedMesh,
    world: &DMat4,
    targets: &[(&DisplayMesh, DMat4)],
) -> Result<Deviation, DeviationError> {
    let points: Vec<DVec3> = reference
        .positions
        .chunks_exact(3)
        .map(|p| world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))))
        .collect();
    let source: Vec<[DVec3; 3]> = targets.iter().flat_map(|(m, w)| world_tris(m, w)).collect();
    if points.is_empty() || source.is_empty() {
        return Err(DeviationError::Invalid);
    }
    let (rlo, rhi) = bounds(points.iter().copied());
    let (tlo, thi) = bounds(source.iter().flatten().copied());
    let slack = DVec3::splat((rhi - rlo).length() * 0.05);
    if (tlo - slack).cmpgt(rhi).any() || (thi + slack).cmplt(rlo).any() {
        return Err(DeviationError::Apart);
    }

    let mut edge = ((thi - tlo).length() / DIVISIONS).max(1e-3);
    let tris = loop {
        match subdivide(&source, edge) {
            Some(t) => break t,
            // 原本的三角形就超過上限時不再細分
            None if source.len() >= MAX_PATCHES => break source.clone(),
            None => edge *= 1.5,
        }
    };

    let reference_mesh = welded(points.iter().copied(), reference.indices.clone());
    let mut samples: Vec<[f64; 3]> = tris.iter().map(|t| ((t[0] + t[1] + t[2]) / 3.0).to_array()).collect();
    // 尖角上的偏差重心量不到，最大值另外把原始頂點算進來
    samples.extend(source.iter().flatten().map(|p| p.to_array()));
    let dist = surface_distances(&samples, &reference_mesh).ok_or(DeviationError::Invalid)?;
    let max = dist.iter().copied().fold(0.0, f64::max);
    let patches: Vec<Patch> = tris.into_iter().zip(&dist).map(|(tri, &dist)| Patch { tri, dist }).collect();
    let (sum, total) = patches.iter().fold((0.0, 0.0), |(s, t), p| (s + area(&p.tri) * p.dist, t + area(&p.tri)));
    let mean = if total > 0.0 { sum / total } else { 0.0 };

    let count = u32::try_from(source.len() * 3).map_err(|_| DeviationError::Invalid)?;
    let target_mesh = welded(source.iter().flatten().copied(), (0..count).collect());
    let step = points.len().div_ceil(MAX_REFERENCE_SAMPLES).max(1);
    let back: Vec<[f64; 3]> = points.iter().step_by(step).map(|p| p.to_array()).collect();
    let mut back = surface_distances(&back, &target_mesh).ok_or(DeviationError::Invalid)?;
    back.sort_by(f64::total_cmp);
    let missing_max = back.last().copied().unwrap_or(0.0);
    let missing_p95 = back.get((back.len() * 95 / 100).min(back.len().saturating_sub(1))).copied().unwrap_or(0.0);

    Ok(Deviation { patches, mean, max, missing_p95, missing_max })
}
