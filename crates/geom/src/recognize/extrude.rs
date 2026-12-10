//! 辨識器 3：單軸擠出輪廓件（一個外框＋任意內孔）。

use super::profile::{fit_closed_loop, signed_area, slice_mesh_at_z, FittedLoop};
use super::{basis_from_z, dot3, normal_clusters, range, Frame, Tri};
use crate::{Vec2, Vec3, WeldedMesh};

#[derive(Clone, Debug)]
pub struct ExtrudeSpec {
    pub frame: Frame,
    pub height: f64,
    pub outer: FittedLoop,
    pub holes: Vec<FittedLoop>,
}

pub fn detect_extrude(mesh: &WeldedMesh) -> Option<ExtrudeSpec> {
    let m = Tri::new(mesh)?;
    let total_area: f64 = m.tris.iter().filter_map(|t| m.normal(t)).map(|n| n.1).sum();
    if total_area.is_nan() || total_area <= 1e-6 {
        return None;
    }
    let mut axes = vec![[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
    axes.extend(normal_clusters(&m, 0.996, 32).into_iter().take(3).map(|c| c.0));
    axes.into_iter().find_map(|axis| extrude_along(&m, total_area, axis))
}

fn extrude_along(m: &Tri, total_area: f64, axis: Vec3) -> Option<ExtrudeSpec> {
    let (x, y, z) = basis_from_z(axis);
    let (z_min, z_max) = range(m.pos.iter().map(|&p| dot3(p, z)));
    let height = z_max - z_min;
    if height.is_nan() || height <= 1e-4 {
        return None;
    }
    // 面積分類：上下端蓋、中段平面、側壁、斜面（沉孔或倒角）
    let (mut bottom, mut top, mut middle, mut wall, mut slanted) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for t in &m.tris {
        let Some((n, area)) = m.normal(t) else { continue };
        let nz = dot3(n, z);
        let cz = t.iter().map(|&i| dot3(m.pos[i], z)).sum::<f64>() / 3.0 - z_min;
        if nz < -0.97 && cz < 0.03 * height {
            bottom += area;
        } else if nz > 0.97 && cz > 0.97 * height {
            top += area;
        } else if nz.abs() > 0.80 && cz >= 0.04 * height && cz <= 0.96 * height {
            middle += area;
        } else if nz.abs() < 0.08 {
            wall += area;
        } else {
            slanted += area;
        }
    }
    if bottom < 0.02 * total_area || top < 0.02 * total_area {
        return None;
    }
    // 單純擠出件只有端面和側壁，斜面代表沉孔或倒角，交給一般轉換
    if (top - bottom).abs() / f64::max(top, bottom) > 0.08
        || middle > 0.02 * top
        || (bottom + top + wall) / total_area < 0.95
        || slanted > 2e-4 * total_area
    {
        return None;
    }
    let frame = Frame { origin: [z_min * z[0], z_min * z[1], z_min * z[2]], x, y, z };
    let local = m.project(&frame);
    // 25%／50%／75% 斷面的輪廓數與面積要一致
    let at = |f: f64| slice_mesh_at_z(&local, &m.tris, f * height, m.diag);
    let (s25, s50, s75) = (at(0.25), at(0.50), at(0.75));
    if s50.is_empty() || s50.len() > 24 || s25.len() != s50.len() || s75.len() != s50.len() {
        return None;
    }
    let net = |loops: &[Vec<Vec2>]| loops.iter().map(|l| signed_area(l)).sum::<f64>();
    let (a25, a50, a75) = (net(&s25), net(&s50), net(&s75));
    if a50.is_nan() || a50 <= 1e-6 || (a25 - a50).abs() / a50 > 0.025 || (a75 - a50).abs() / a50 > 0.025 {
        return None;
    }
    let fitted: Vec<FittedLoop> = s50.iter().map(|l| fit_closed_loop(l, m.diag, false)).collect::<Option<_>>()?;
    let (mut outers, holes): (Vec<FittedLoop>, Vec<FittedLoop>) = fitted.into_iter().partition(|f| f.area() > 0.0);
    if outers.len() != 1 {
        return None;
    }
    Some(ExtrudeSpec { frame, height, outer: outers.remove(0), holes })
}
