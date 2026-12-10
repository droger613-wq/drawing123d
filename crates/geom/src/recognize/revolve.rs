//! 辨識器 1：旋轉體（含球、錐、階梯軸、通孔件，可帶一字槽）。

use super::profile::{clip_half_plane_x, fit_circle, fit_closed_loop, signed_area, slice_mesh_at_z, FittedLoop};
use super::{basis_from_z, median, principal_2d, range, vertex_pca_axes, Frame, Tri};
use crate::{Vec2, Vec3, WeldedMesh};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct SlotSpec {
    pub width: f64,
    pub depth: f64,
    pub angle_deg: f64,
}

#[derive(Clone, Debug)]
pub struct RevolveSpec {
    pub frame: Frame,
    pub total_len: f64,
    /// 子午線斷面：x＝半徑、y＝高度。
    pub meridian: FittedLoop,
    pub slot: Option<SlotSpec>,
}

pub(crate) struct AxisCandidate {
    pub frame: Frame,
    pub total_len: f64,
    pub max_r: f64,
}

/// 以 `axis` 為軸建立局部座標：原點在底端中心，較大的一端朝 +Z。
pub(crate) fn axis_candidate(pos: &[Vec3], axis: Vec3) -> Option<AxisCandidate> {
    let (bx, by, bz) = basis_from_z(axis);
    let basis = Frame { origin: [0.0; 3], x: bx, y: by, z: bz };
    let local: Vec<Vec3> = pos.iter().map(|&p| basis.to_local(p)).collect();
    let (z_min, z_max) = range(local.iter().map(|p| p[2]));
    let span = z_max - z_min;
    if span.is_nan() || span <= 1e-4 {
        return None;
    }
    // 中段分層估計幾何中心
    let (mut cxs, mut cys) = (Vec::new(), Vec::new());
    for s in 0..7 {
        let lo = z_min + (0.2 + f64::from(s) * 0.08) * span;
        let hi = lo + 0.08 * span;
        let layer: Vec<&Vec3> = local.iter().filter(|p| p[2] >= lo && p[2] <= hi).collect();
        if layer.len() >= 4 {
            let (x0, x1) = range(layer.iter().map(|p| p[0]));
            let (y0, y1) = range(layer.iter().map(|p| p[1]));
            cxs.push(0.5 * (x0 + x1));
            cys.push(0.5 * (y0 + y1));
        }
    }
    let (cx, cy) = (median(&cxs), median(&cys));

    let (mut top_r, mut bot_r, mut max_r) = (0.0_f64, 0.0_f64, 0.0_f64);
    for p in &local {
        let r = (p[0] - cx).hypot(p[1] - cy);
        max_r = max_r.max(r);
        if p[2] > z_max - 0.12 * span {
            top_r = top_r.max(r);
        }
        if p[2] < z_min + 0.12 * span {
            bot_r = bot_r.max(r);
        }
    }
    if max_r.is_nan() || max_r <= 1e-4 {
        return None;
    }
    let x = bx;
    let (mut y, mut z, mut z_origin, mut cy_final) = (by, bz, z_min, cy);
    if bot_r > top_r * 1.05 {
        // 右手翻轉 180°（y、z 反向）
        y = [-by[0], -by[1], -by[2]];
        z = [-bz[0], -bz[1], -bz[2]];
        z_origin = -z_max;
        cy_final = -cy;
    }
    let origin: Vec3 = std::array::from_fn(|c| cx * x[c] + cy_final * y[c] + z_origin * z[c]);
    Some(AxisCandidate { frame: Frame { origin, x, y, z }, total_len: span, max_r })
}

/// (x, y, z) → (x, z, −y)：讓 Y＝0 剖面變成 Z＝0 切片。
pub(crate) fn swap_to_xz(local: &[Vec3]) -> Vec<Vec3> {
    local.iter().map(|p| [p[0], p[2], -p[1]]).collect()
}

fn detect_top_slot(local: &[Vec3], total_len: f64, head_r: f64, z_min: f64) -> Option<SlotSpec> {
    let inner: Vec<&Vec3> = local.iter().filter(|p| p[2] > z_min && p[2] < total_len - 0.1 && p[0].hypot(p[1]) < head_r * 0.88).collect();
    if inner.len() < 4 {
        return None;
    }
    let floor = range(inner.iter().map(|p| p[2])).0.min(total_len);
    let bottom: Vec<Vec2> = local
        .iter()
        .filter(|p| p[2] >= floor - 0.05 && p[2] <= floor + 0.30 && p[0].hypot(p[1]) < head_r * 0.88)
        .map(|p| [p[0], p[1]])
        .collect();
    let sample = if bottom.len() >= 4 { bottom } else { inner.iter().map(|p| [p[0], p[1]]).collect() };
    let (dir, long, perp) = principal_2d(&sample);
    if long <= 1.75 * perp || perp <= 0.1 {
        return None;
    }
    Some(SlotSpec { width: perp, depth: total_len - floor, angle_deg: dir[1].atan2(dir[0]).to_degrees() })
}

pub fn detect_revolve(mesh: &WeldedMesh) -> Option<RevolveSpec> {
    let m = Tri::new(mesh)?;
    let pca = vertex_pca_axes(&m.pos);
    [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], pca[0], pca[1], pca[2]].into_iter().find_map(|axis| revolve_about(&m, axis))
}

fn revolve_about(m: &Tri, axis: Vec3) -> Option<RevolveSpec> {
    let AxisCandidate { mut frame, total_len, max_r } = axis_candidate(&m.pos, axis)?;
    let local = m.project(&frame);
    let round = |lp: &[Vec2], off: (f64, f64), err: (f64, f64)| {
        fit_circle(lp).is_some_and(|c| c.cx.hypot(c.cy) <= off.0.max(off.1 * max_r) && c.max_err <= err.0.max(err.1 * max_r))
    };
    // 12 個等距切片：每層都要是以軸為中心的圓
    let (mut valid, mut circular) = (0, 0);
    for s in 0..12 {
        let zc = (0.06 + 0.88 * f64::from(s) / 11.0) * total_len;
        let loops = slice_mesh_at_z(&local, &m.tris, zc, m.diag);
        if loops.is_empty() || loops.len() > 3 {
            continue;
        }
        valid += 1;
        if loops.iter().all(|lp| fit_circle(lp).is_some_and(|c| c.span >= 320.0 * PI / 180.0) && round(lp, (0.06, 0.025), (0.05, 0.025))) {
            circular += 1;
        }
    }
    if valid < 9 || circular < valid - 1 {
        return None;
    }
    // 只容許頂部切槽造成的一層不圓；中段必須全圓
    if circular < valid {
        let mid = slice_mesh_at_z(&local, &m.tris, 0.5 * total_len, m.diag);
        if mid.is_empty() || !mid.iter().all(|lp| round(lp, (0.05, 0.02), (0.04, 0.02))) {
            return None;
        }
    }

    let slot = detect_top_slot(&local, total_len, max_r, total_len * 0.80);
    // 有一字槽時，子午線切面轉到與槽垂直
    if let Some(slot) = slot {
        let (s, c) = (slot.angle_deg + 90.0).to_radians().sin_cos();
        let (fx, fy) = (frame.x, frame.y);
        frame.x = std::array::from_fn(|i| fx[i] * c + fy[i] * s);
        frame.y = std::array::from_fn(|i| -fx[i] * s + fy[i] * c);
    }
    let section = swap_to_xz(&m.project(&frame));
    let mut meridians = Vec::new();
    for lp in slice_mesh_at_z(&section, &m.tris, 0.0, m.diag) {
        if range(lp.iter().map(|p| p[0])).1 <= 1e-3 {
            continue; // 只在 −X 側的對稱片段
        }
        let clipped = clip_half_plane_x(&lp, 0.0);
        if clipped.len() >= 3 && signed_area(&clipped).abs() > 1e-4 * max_r * total_len {
            meridians.push(clipped);
        }
    }
    if meridians.len() != 1 {
        return None;
    }
    let poly = &meridians[0];
    let on_axis = poly.iter().any(|p| p[0].abs() < 1e-4);
    let meridian = fit_closed_loop(poly, total_len + max_r, on_axis)?;
    Some(RevolveSpec { frame, total_len, meridian, slot })
}
