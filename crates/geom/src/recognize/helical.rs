//! 辨識器 2：單頭螺紋扣件（螺栓、木螺絲；頭型與頂部槽型一併推定）。

use super::profile::{signed_area, slice_mesh_at_z};
use super::revolve::{axis_candidate, swap_to_xz};
use super::{dot3, median, norm3, normal_clusters, percentile, principal_2d, range, vertex_pca_axes, Frame, Tri};
use crate::{Vec2, Vec3, WeldedMesh};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadKind {
    None,
    Countersunk,
    Cylinder,
    Hex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    None,
    Slot,
    HexSocket,
    RoundSocket,
}

#[derive(Clone, Debug)]
pub struct HelicalSpec {
    pub frame: Frame,
    pub total_len: f64,
    pub head_kind: HeadKind,
    pub head_radius: f64,
    pub head_height: f64,
    pub head_rim_h: f64,
    pub head_domed: bool,
    pub hex_circum_r: f64,
    pub hex_angle_rad: f64,
    pub shank_radius: f64,
    pub major_radius: f64,
    pub minor_radius: f64,
    pub pitch: f64,
    pub lefthand: bool,
    pub phase_z0: f64,
    pub drive_kind: DriveKind,
    pub slot_width: f64,
    pub slot_depth: f64,
    pub slot_angle_deg: f64,
    pub socket_radius: f64,
    pub pointed_tip: bool,
    pub z_first_ring: f64,
    pub r_first_ring: f64,
    pub mid_tip_z: f64,
    pub mid_tip_r: f64,
    pub tip_full_z: f64,
    pub thread_start_z: f64,
    pub lead_in_end_z: f64,
    pub lead_out_start_z: f64,
    pub thread_end_z: f64,
    pub crest_half_w: f64,
    pub mid_half_w: f64,
    pub root_half_w: f64,
}

/// 依高度切分的頂點資料（局部座標）。
struct Cyl {
    z: f64,
    r: f64,
    th: f64,
    x: f64,
    y: f64,
}

fn radii(v: &[Cyl], keep: impl Fn(&Cyl) -> bool) -> Vec<f64> {
    v.iter().filter(|p| keep(p)).map(|p| p.r).collect()
}

fn candidate_frames(m: &Tri) -> Vec<Frame> {
    let pca = vertex_pca_axes(&m.pos);
    let (p_min, p_max) = range(m.pos.iter().map(|&p| dot3(p, pca[0])));
    let pca_len = p_max - p_min;
    let mut frames: Vec<Frame> = Vec::new();
    let mut used: Vec<Vec3> = Vec::new();
    let push_axis = |dir: Vec3, frames: &mut Vec<Frame>, used: &mut Vec<Vec3>| {
        let n = norm3(dir);
        if used.iter().any(|&u| dot3(u, n).abs() > 0.999) {
            return;
        }
        if let Some(c) = axis_candidate(&m.pos, n) {
            used.push(n);
            frames.push(c.frame);
        }
    };

    // 1. 與世界軸極吻合時，保留正交的水平方位角
    for axis in [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]] {
        if dot3(pca[0], axis).abs() < 0.995 {
            continue;
        }
        let Some(c) = axis_candidate(&m.pos, axis) else { continue };
        if c.total_len <= 0.98 * pca_len {
            continue;
        }
        let local = m.project(&c.frame);
        let len = c.total_len;
        let top: Vec<&Vec3> = local.iter().filter(|p| p[2] > len - 0.02 * len).collect();
        let bottom: Vec<&Vec3> = local.iter().filter(|p| p[2] < 0.005 * len).collect();
        if top.is_empty() || bottom.is_empty() {
            continue;
        }
        let center = |v: &[&Vec3], k: usize| {
            let (lo, hi) = range(v.iter().map(|p| p[k]));
            0.5 * (lo + hi)
        };
        let dx = center(&top, 0) - center(&bottom, 0);
        let dy = center(&top, 1) - center(&bottom, 1);
        if dx.hypot(dy) / len < 2e-3 {
            used.push(c.frame.z);
            frames.push(c.frame);
        }
    }

    // 2. 平頭／平底端蓋法向（可對準短粗六角頭螺栓）
    for (dir, _) in normal_clusters(m, 0.998, 48).into_iter().take(3) {
        if dot3(dir, pca[0]).abs() > 0.80 {
            push_axis(dir, &mut frames, &mut used);
        }
    }

    // 3. PCA 主軸，並用中段芯軸回歸校正
    if let Some(rough) = axis_candidate(&m.pos, pca[0]) {
        let local = m.project(&rough.frame);
        let len = rough.total_len;
        let (mut sz, mut sx, mut sy) = (Vec::new(), Vec::new(), Vec::new());
        for s in 0..8 {
            let z0 = (0.15 + 0.50 * (f64::from(s) / 8.0)) * len;
            let z1 = z0 + 0.08 * len;
            let layer: Vec<&Vec3> = local.iter().filter(|p| p[2] >= z0 && p[2] <= z1).collect();
            if layer.len() >= 8 {
                let (x0, x1) = range(layer.iter().map(|p| p[0]));
                let (y0, y1) = range(layer.iter().map(|p| p[1]));
                sz.push(0.5 * (z0 + z1));
                sx.push(0.5 * (x0 + x1));
                sy.push(0.5 * (y0 + y1));
            }
        }
        if sz.len() >= 4 {
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            let (mz, mx, my) = (mean(&sz), mean(&sx), mean(&sy));
            let (mut sxx, mut szx, mut szy) = (0.0, 0.0, 0.0);
            for i in 0..sz.len() {
                let dz = sz[i] - mz;
                sxx += dz * dz;
                szx += dz * (sx[i] - mx);
                szy += dz * (sy[i] - my);
            }
            if sxx > 1e-6 {
                let d = norm3([szx / sxx, szy / sxx, 1.0]);
                let f = rough.frame;
                let world: Vec3 = std::array::from_fn(|c| d[0] * f.x[c] + d[1] * f.y[c] + d[2] * f.z[c]);
                push_axis(world, &mut frames, &mut used);
            }
        }
        push_axis(pca[0], &mut frames, &mut used);
    }
    frames
}

pub fn detect_helical(mesh: &WeldedMesh) -> Option<HelicalSpec> {
    let m = Tri::new(mesh)?;
    candidate_frames(&m).into_iter().find_map(|f| detect_in_frame(&m, f))
}

/// 螺紋主區段的高度範圍（避開光桿與頭部）。
fn thread_band(v: &[Cyl], len: f64) -> (f64, f64) {
    const SLICES: usize = 24;
    let edge = |s: usize| (0.05 + 0.87 * s as f64 / SLICES as f64) * len;
    let diffs: Vec<f64> = (0..SLICES)
        .map(|s| {
            let rs = radii(v, |p| p.z >= edge(s) && p.z < edge(s + 1));
            if rs.len() >= 6 { percentile(&rs, 98.0) - percentile(&rs, 10.0) } else { 0.0 }
        })
        .collect();
    let non_zero: Vec<f64> = diffs.iter().copied().filter(|&d| d > 0.0).collect();
    let reference = percentile(&non_zero, 75.0);
    let (mut best_start, mut best_len, mut start, mut run) = (0, 0, 0, 0);
    for (s, &d) in diffs.iter().enumerate() {
        if reference > 0.0 && d > 0.35 * reference && d < 2.2 * reference {
            if run == 0 {
                start = s;
            }
            run += 1;
            if run > best_len {
                (best_len, best_start) = (run, start);
            }
        } else {
            run = 0;
        }
    }
    if best_len >= 3 { (edge(best_start), edge(best_start + best_len)) } else { (0.15 * len, 0.75 * len) }
}

struct Helix {
    pitch: f64,
    lefthand: bool,
    phase_z0: f64,
}

/// 由螺峰點的相位對高度做線性回歸，確認是單頭螺旋。
fn fit_helix(v: &[Cyl], len: f64, mid: (f64, f64), major: f64, tooth: f64) -> Option<Helix> {
    let mut crests: Vec<(f64, f64)> = v.iter().filter(|p| p.z >= mid.0 && p.z <= mid.1 && p.r > major - 0.09 * tooth).map(|p| (p.z, p.th)).collect();
    if crests.len() < 24 {
        return None;
    }
    crests.sort_by(|a, b| a.0.total_cmp(&b.0));
    // 偏心度：避免把齒輪、滾花當成單頭螺紋
    let window = (0.08 * major).max(len * 0.005);
    let mut ecc = Vec::new();
    let mut z0 = mid.0;
    while z0 < mid.1 {
        let (mut sx, mut sy, mut n) = (0.0, 0.0, 0);
        for c in crests.iter().filter(|c| c.0 >= z0 && c.0 < z0 + window) {
            sx += c.1.cos();
            sy += c.1.sin();
            n += 1;
        }
        if n >= 3 {
            ecc.push(f64::hypot(sx, sy) / f64::from(n));
        }
        z0 += window;
    }
    if ecc.len() < 4 || median(&ecc) < 0.50 {
        return None;
    }
    // 相位展開後回歸 θ(z) = slope·z + intercept
    let mut unwrapped = vec![crests[0].1];
    for i in 1..crests.len() {
        let mut d = crests[i].1 - crests[i - 1].1;
        while d > PI {
            d -= TAU;
        }
        while d < -PI {
            d += TAU;
        }
        unwrapped.push(unwrapped[i - 1] + d);
    }
    let n = crests.len() as f64;
    let mz = crests.iter().map(|c| c.0).sum::<f64>() / n;
    let mth = unwrapped.iter().sum::<f64>() / n;
    let (mut szz, mut szth, mut sthth) = (0.0, 0.0, 0.0);
    for (c, &t) in crests.iter().zip(&unwrapped) {
        let (dz, dt) = (c.0 - mz, t - mth);
        szz += dz * dz;
        szth += dz * dt;
        sthth += dt * dt;
    }
    if !(szz > 1e-6 && sthth > 1e-6) {
        return None;
    }
    let slope = szth / szz;
    let intercept = mth - slope * mz;
    if (szth * szth) / (szz * sthth) < 0.95 {
        return None;
    }
    let pitch = TAU / slope.abs();
    if 0.5 * len / pitch < 2.2 {
        return None;
    }
    let turn = ((slope * len * 0.35 + intercept) / TAU + 0.5).floor();
    Some(Helix { pitch, lefthand: slope < 0.0, phase_z0: (TAU * turn - intercept) / slope })
}

struct Head {
    kind: HeadKind,
    radius: f64,
    bottom_z: f64,
    height: f64,
    rim_h: f64,
    domed: bool,
    hex_circum_r: f64,
    hex_angle: f64,
    shank_radius: f64,
}

/// 以 36 條射線量低處斷面外框，分辨六角／圓柱／沉頭。
fn classify_head(m: &Tri, local: &[Vec3], v: &[Cyl], len: f64, head: &mut Head) {
    head.kind = HeadKind::Countersunk;
    let mut outer: Option<Vec<Vec2>> = None;
    let mut max_area = 0.0;
    for lp in slice_mesh_at_z(local, &m.tris, head.bottom_z + 0.20 * head.height, m.diag) {
        let a = signed_area(&lp);
        if a > max_area {
            max_area = a;
            outer = Some(lp);
        }
    }
    let Some(outer) = outer else { return };
    let mut rays = [0.0_f64; 36];
    for (b, ray) in rays.iter_mut().enumerate() {
        let (uy, ux) = (b as f64 * TAU / 36.0).sin_cos();
        for (i, &a) in outer.iter().enumerate() {
            let next = outer[(i + 1) % outer.len()];
            let (dx, dy) = (next[0] - a[0], next[1] - a[1]);
            let det = ux * dy - uy * dx;
            if det.abs() < 1e-9 {
                continue;
            }
            let t = (a[0] * dy - a[1] * dx) / det;
            let s = (a[0] * uy - a[1] * ux) / det;
            if (-1e-5..=1.0 + 1e-5).contains(&s) && t > *ray {
                *ray = t;
            }
        }
        if *ray <= 0.0 {
            return;
        }
    }
    let (r_min, r_max) = range(rays);
    let (mut sum, mut c6, mut s6) = (0.0, 0.0, 0.0);
    for (b, &r) in rays.iter().enumerate() {
        let angle = b as f64 * TAU / 36.0;
        sum += r;
        c6 += r * (6.0 * angle).cos();
        s6 += r * (6.0 * angle).sin();
    }
    if r_max < head.radius * 0.84 {
        return;
    }
    if (0.82..=0.91).contains(&(r_min / r_max)) && f64::hypot(c6, s6) / sum > 0.020 {
        head.kind = HeadKind::Hex;
        head.hex_circum_r = r_max;
        head.hex_angle = s6.atan2(c6) / 6.0;
    } else {
        head.kind = HeadKind::Cylinder;
        let rim = radii(v, |p| p.z > len - 0.12 * head.height);
        head.domed = rim.len() >= 4 && percentile(&rim, 98.0) < head.radius * 0.92;
    }
}

fn find_head(m: &Tri, local: &[Vec3], v: &[Cyl], len: f64, band_hi: f64, major: f64, minor: f64) -> Head {
    let top = radii(v, |p| p.z > 0.92 * len);
    let radius = if top.is_empty() { major } else { percentile(&top, 99.8) };
    let mut head = Head { kind: HeadKind::None, radius, bottom_z: len, height: 0.0, rim_h: 0.0, domed: false, hex_circum_r: radius, hex_angle: 0.0, shank_radius: minor };
    if radius <= major * 1.08 {
        return head;
    }
    let rim_bottom = v.iter().filter(|p| p.z > 0.82 * len && p.r > radius * 0.985).map(|p| p.z).reduce(f64::min).unwrap_or(0.988 * len);
    head.rim_h = len - rim_bottom;
    let neck_lo = (band_hi - 0.05 * len).max(0.55 * len);
    let neck = v.iter().filter(|p| p.z > neck_lo && p.z < rim_bottom - 0.05 && p.r <= minor * 1.15).map(|p| p.z).reduce(f64::max);
    match neck {
        Some(z) if z > 0.0 && rim_bottom - z > 0.5 => head.bottom_z = z,
        Some(z) if z > 0.0 => {
            head.bottom_z = rim_bottom;
            head.rim_h = 0.0;
        }
        _ => {
            // 往下掃薄層，直到外徑回落到螺紋大徑附近
            head.bottom_z = 0.85 * len;
            let step = (len / 200.0).max(0.2);
            let mut zc = rim_bottom - step;
            while zc > 0.65 * len {
                let layer = radii(v, |p| p.z >= zc - step && p.z <= zc + step);
                if layer.len() >= 4 && percentile(&layer, 98.0) <= major * 1.06 {
                    head.bottom_z = zc;
                    break;
                }
                zc -= step;
            }
        }
    }
    head.height = len - head.bottom_z;
    let shank = radii(v, |p| p.z > head.bottom_z - 0.03 * len && p.z <= head.bottom_z + 0.05 && p.r <= major * 1.05);
    if shank.len() >= 5 {
        head.shank_radius = median(&shank);
    }
    classify_head(m, local, v, len, &mut head);
    head
}

#[derive(Default)]
struct Drive {
    slot_width: f64,
    depth: f64,
    angle_deg: f64,
    socket_radius: f64,
}

fn find_drive(v: &[Cyl], len: f64, head: &Head) -> (DriveKind, Drive) {
    let mut drive = Drive::default();
    let limit = if head.kind == HeadKind::Hex { head.hex_circum_r * 0.78 } else { head.radius * 0.88 };
    let inner: Vec<&Cyl> = v.iter().filter(|p| p.z > head.bottom_z + 0.15 && p.z < len - 0.08 * head.height.max(1.0) && p.r < limit).collect();
    if inner.len() < 4 {
        return (DriveKind::None, drive);
    }
    let floor = range(inner.iter().map(|p| p.z)).0.min(len);
    drive.depth = len - floor;
    let bottom: Vec<Vec2> = inner.iter().filter(|p| p.z < floor + 0.30).map(|p| [p.x, p.y]).collect();
    if bottom.len() < 2 {
        return (DriveKind::None, drive);
    }
    let (dir, long, perp) = principal_2d(&bottom);
    if long > 1.75 * perp && perp > 0.1 {
        drive.slot_width = perp;
        drive.angle_deg = dir[1].atan2(dir[0]).to_degrees();
        return (DriveKind::Slot, drive);
    }
    let rs: Vec<f64> = bottom.iter().map(|p| p[0].hypot(p[1])).collect();
    drive.socket_radius = percentile(&rs, 98.0);
    if drive.socket_radius <= 0.2 {
        return (DriveKind::None, drive);
    }
    let hex = rs.len() >= 6 && percentile(&rs, 10.0) / drive.socket_radius < 0.92;
    (if hex { DriveKind::HexSocket } else { DriveKind::RoundSocket }, drive)
}

struct Tip {
    pointed: bool,
    z_first_ring: f64,
    r_first_ring: f64,
    mid_z: f64,
    mid_r: f64,
    full_z: f64,
}

fn find_tip(v: &[Cyl], len: f64, minor: f64, pitch: f64) -> Tip {
    let bottom = radii(v, |p| p.z < 0.01 * len);
    let pointed = !bottom.is_empty() && range(bottom).0 < minor * 0.30;
    let mut tip = Tip { pointed, z_first_ring: 0.0, r_first_ring: minor * 0.85, mid_z: 0.0, mid_r: minor * 0.85, full_z: pitch };
    if !pointed {
        return tip;
    }
    tip.z_first_ring = v.iter().filter(|p| p.z > 0.5 && p.z < 0.08 * len).map(|p| p.z).fold(len, f64::min);
    let first = radii(v, |p| (p.z - tip.z_first_ring).abs() < 0.1);
    tip.r_first_ring = if first.is_empty() { minor * 0.45 } else { median(&first) };
    tip.full_z = 0.12 * len;
    let mut z = tip.z_first_ring;
    while z < 0.25 * len {
        let bin = radii(v, |p| p.z >= z && p.z < z + 1.0);
        if !bin.is_empty() && range(bin).0 >= minor * 0.996 {
            tip.full_z = z + 0.5;
            break;
        }
        z += 1.0;
    }
    tip.mid_z = 0.5 * (tip.z_first_ring + tip.full_z);
    let mid = radii(v, |p| p.z >= tip.mid_z - 0.8 && p.z <= tip.mid_z + 0.8);
    tip.mid_r = if mid.is_empty() { 0.5 * (tip.r_first_ring + minor) } else { range(mid).0 };
    tip
}

/// 在半徑對高度的折線上內插（`r_inc` 遞增）。
fn interp_z(r_inc: &[f64], z_dec: &[f64], r: f64) -> f64 {
    let last = r_inc.len() - 1;
    if r <= r_inc[0] {
        return z_dec[0];
    }
    if r >= r_inc[last] {
        return z_dec[last];
    }
    for i in 0..last {
        if r >= r_inc[i] && r <= r_inc[i + 1] {
            let t = (r - r_inc[i]) / (r_inc[i + 1] - r_inc[i]).max(1e-9);
            return z_dec[i] + t * (z_dec[i + 1] - z_dec[i]);
        }
    }
    z_dec[last]
}

fn detect_in_frame(m: &Tri, frame: Frame) -> Option<HelicalSpec> {
    let local = m.project(&frame);
    let v: Vec<Cyl> = local.iter().map(|p| Cyl { z: p[2], r: p[0].hypot(p[1]), th: p[1].atan2(p[0]), x: p[0], y: p[1] }).collect();
    let len = v.iter().fold(0.0_f64, |l, p| l.max(p.z));

    let (band_lo, band_hi) = thread_band(&v, len);
    let mid = (band_lo + 0.2 * (band_hi - band_lo), band_hi - 0.2 * (band_hi - band_lo));
    let mid_r = radii(&v, |p| p.z >= mid.0 && p.z <= mid.1);
    if mid_r.len() < 30 {
        return None;
    }
    let major = percentile(&mid_r, 99.8);
    let minor = percentile(&mid_r, 5.0);
    let tooth = major - minor;
    if !(len > 2.2 * major && tooth > 0.05 * major) {
        return None;
    }
    let Helix { pitch, lefthand, mut phase_z0 } = fit_helix(&v, len, mid, major, tooth)?;
    let head = find_head(m, &local, &v, len, band_hi, major, minor);
    let (drive_kind, drive) = find_drive(&v, len, &head);
    let tip = find_tip(&v, len, minor, pitch);
    let pointed = tip.pointed;
    let bottom_z = head.bottom_z;

    // 螺紋漸入漸出區間
    let step = (pitch * 0.25).clamp(0.5, 2.0);
    let mut windows: Vec<(f64, f64, f64)> = Vec::new(); // (z, 最大半徑, 最小半徑)
    let mut wz = 0.5;
    while wz < bottom_z {
        let (lo, hi) = range(radii(&v, |p| p.z >= wz - step * 0.5 && p.z < wz + step * 0.5));
        windows.push(if hi >= lo { (wz, hi, lo) } else { (wz, 0.0, 0.0) });
        wz += step;
    }
    let active: Vec<f64> = windows.iter().filter(|w| w.1 - w.2 > tooth * 0.08).map(|w| w.0).collect();
    let full: Vec<f64> = windows.iter().filter(|w| w.1 >= major * 0.99).map(|w| w.0).collect();

    let mut thread_start = if pointed { tip.z_first_ring + 1.1 } else { pitch * 0.5 };
    let mut lead_in_end = if pointed { tip.full_z } else { pitch * 1.2 };
    let mut lead_out_start = bottom_z - pitch;
    let mut thread_end = bottom_z - step;
    if active.len() >= 2 && full.len() >= 2 {
        thread_start = (active[0] - 0.5 * step).max(if pointed { tip.z_first_ring + 1.1 } else { 0.2 * pitch });
        lead_in_end = full[0] + 0.5 * step;
        lead_out_start = full[full.len() - 1] + 0.2 * step;
        thread_end = (active[active.len() - 1] + 0.65 * step).min(bottom_z - if pointed { 3.5 } else { 0.3 * pitch });
    }

    // XZ 剖面取牙型（齒頂、中腰、齒根半寬）
    let mut crest_half = 0.0;
    let mut mid_half = pitch * 0.12;
    let mut root_half = pitch * 0.35;
    let section: Vec<Vec2> = slice_mesh_at_z(&swap_to_xz(&local), &m.tris, 0.0, m.diag).into_iter().flatten().collect();
    let teeth: Vec<Vec2> = section.into_iter().filter(|p| p[0] > minor * 0.97 && (p[1] - phase_z0).abs() < pitch * 0.49).collect();
    let (c0, c1) = range(teeth.iter().filter(|p| p[0] > major - 0.12 * tooth).map(|p| p[1]));
    if c1 >= c0 {
        phase_z0 = 0.5 * (c0 + c1);
    }
    let mut upper: Vec<Vec2> = teeth.into_iter().filter(|p| p[1] >= phase_z0 - 1e-4).collect();
    upper.sort_by(|a, b| a[1].total_cmp(&b[1])); // z 遞增 ⇒ r 遞減
    if upper.len() >= 3 {
        let r_inc: Vec<f64> = upper.iter().rev().map(|p| p[0]).collect();
        let z_dec: Vec<f64> = upper.iter().rev().map(|p| p[1]).collect();
        let at = |r: f64| interp_z(&r_inc, &z_dec, r);
        let top = at(major - 0.03 * tooth);
        if top - phase_z0 > 0.03 * pitch {
            crest_half = top - phase_z0;
        }
        mid_half = (crest_half + 0.01 * pitch).max(at(0.5 * (major + minor)) - phase_z0);
        root_half = (pitch * 0.46).min((mid_half + 0.02 * pitch).max(at(minor + 0.02) - phase_z0 + 0.06));
    }

    if !pointed {
        thread_start = thread_start.max(0.35);
        if lead_in_end <= thread_start + 0.2 {
            lead_in_end = (thread_start + pitch * 0.35).min(lead_out_start - 0.2);
        }
        thread_end = thread_end.min(bottom_z - 0.25);
        if lead_out_start >= thread_end - 0.2 {
            lead_out_start = (thread_end - pitch * 0.35).max(lead_in_end + 0.2);
        }
    }
    if thread_end.is_nan() || thread_end <= thread_start + pitch {
        return None;
    }

    Some(HelicalSpec {
        frame,
        total_len: len,
        head_kind: head.kind,
        head_radius: head.radius,
        head_height: head.height,
        head_rim_h: head.rim_h,
        head_domed: head.domed,
        hex_circum_r: head.hex_circum_r,
        hex_angle_rad: head.hex_angle,
        shank_radius: head.shank_radius,
        major_radius: major,
        minor_radius: minor,
        pitch,
        lefthand,
        phase_z0,
        drive_kind,
        slot_width: drive.slot_width,
        slot_depth: drive.depth,
        slot_angle_deg: drive.angle_deg,
        socket_radius: drive.socket_radius,
        pointed_tip: pointed,
        z_first_ring: tip.z_first_ring,
        r_first_ring: tip.r_first_ring,
        mid_tip_z: tip.mid_z,
        mid_tip_r: tip.mid_r,
        tip_full_z: tip.full_z,
        thread_start_z: thread_start,
        lead_in_end_z: lead_in_end,
        lead_out_start_z: lead_out_start,
        thread_end_z: thread_end,
        crest_half_w: crest_half,
        mid_half_w: mid_half,
        root_half_w: root_half,
    })
}
