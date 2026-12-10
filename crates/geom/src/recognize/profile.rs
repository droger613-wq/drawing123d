//! 平面切片與 2D 輪廓擬合（圓，或直線＋圓弧鏈）。

use super::range;
use crate::{Vec2, Vec3};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug)]
pub enum ProfileSeg {
    Line { a: Vec2, b: Vec2 },
    Arc { a: Vec2, mid: Vec2, b: Vec2 },
}

/// 封閉輪廓；`area` 為帶號面積（外框逆時針為正、內孔為負）。
#[derive(Clone, Debug)]
pub enum FittedLoop {
    Circle { center: Vec2, r: f64, area: f64 },
    Chain { segs: Vec<ProfileSeg>, area: f64 },
}

impl FittedLoop {
    pub fn area(&self) -> f64 {
        match self {
            Self::Circle { area, .. } | Self::Chain { area, .. } => *area,
        }
    }
}

fn dist(a: Vec2, b: Vec2) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

pub(crate) fn signed_area(pts: &[Vec2]) -> f64 {
    let mut a = 0.0;
    for (i, p) in pts.iter().enumerate() {
        let q = pts[(i + 1) % pts.len()];
        a += p[0] * q[1] - q[0] * p[1];
    }
    0.5 * a
}

/// 以 Z＝`z_cut` 平面切出封閉 2D 迴圈；依三角形外法向定向（外框逆時針、內孔順時針）。
pub fn slice_mesh_at_z(pos: &[Vec3], tris: &[[usize; 3]], z_cut: f64, diag: f64) -> Vec<Vec<Vec2>> {
    let mut zc = z_cut;
    for attempt in 0..4 {
        if !pos.iter().any(|p| (p[2] - zc).abs() < 1e-7 * diag) {
            break;
        }
        zc += if attempt % 2 == 0 { 1.0 } else { -2.0 } * 1.37e-5 * diag;
    }

    let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
    let seg_eps = (1e-7 * diag).max(1e-8);
    for t in tris {
        let v: [Vec3; 3] = [pos[t[0]], pos[t[1]], pos[t[2]]];
        let z: [f64; 3] = [v[0][2] - zc, v[1][2] - zc, v[2][2] - zc];
        if (z[0] > 0.0) == (z[1] > 0.0) && (z[1] > 0.0) == (z[2] > 0.0) {
            continue;
        }
        // 外法向在 XY 平面的投影
        let u: Vec3 = std::array::from_fn(|c| v[1][c] - v[0][c]);
        let w: Vec3 = std::array::from_fn(|c| v[2][c] - v[0][c]);
        let nx = u[1] * w[2] - u[2] * w[1];
        let ny = u[2] * w[0] - u[0] * w[2];

        let mut hits: Vec<Vec2> = Vec::with_capacity(2);
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            if (z[i] > 0.0) != (z[j] > 0.0) {
                let s = z[i] / (z[i] - z[j]);
                hits.push([v[i][0] + s * (v[j][0] - v[i][0]), v[i][1] + s * (v[j][1] - v[i][1])]);
            }
        }
        if hits.len() != 2 {
            continue;
        }
        let (mut p, mut q) = (hits[0], hits[1]);
        if dist(p, q) <= seg_eps {
            continue;
        }
        // 讓外法向朝行進方向的右側
        if (q[0] - p[0]) * ny - (q[1] - p[1]) * nx > 0.0 {
            std::mem::swap(&mut p, &mut q);
        }
        segs.push((p, q));
    }
    if segs.len() < 3 {
        return Vec::new();
    }
    chain_segments(&segs, (1e-5 * diag).max(1e-6))
}

fn chain_segments(segs: &[(Vec2, Vec2)], tol: f64) -> Vec<Vec<Vec2>> {
    let key = |p: Vec2| ((p[0] / tol + 0.5).floor() as i64, (p[1] / tol + 0.5).floor() as i64);
    let mut buckets: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        buckets.entry(key(s.0)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let find_next = |pt: Vec2, used: &[bool]| -> Option<usize> {
        let (qx, qy) = key(pt);
        let mut best = None;
        let mut best_d = tol * 6.0;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &i in buckets.get(&(qx.saturating_add(dx), qy.saturating_add(dy))).into_iter().flatten() {
                    let d = dist(pt, segs[i].0);
                    if !used[i] && d < best_d {
                        best_d = d;
                        best = Some(i);
                    }
                }
            }
        }
        if best.is_some() {
            return best;
        }
        // 保底搜尋
        let mut best_d = tol * 25.0;
        for (i, s) in segs.iter().enumerate() {
            let d = dist(pt, s.0);
            if !used[i] && d < best_d {
                best_d = d;
                best = Some(i);
            }
        }
        best
    };

    let mut loops = Vec::new();
    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut lp = vec![segs[start].0, segs[start].1];
        let mut closed = false;
        for _ in 0..segs.len() {
            let tail = lp[lp.len() - 1];
            if lp.len() >= 3 && dist(tail, lp[0]) <= tol * 12.0 {
                lp.pop();
                closed = true;
                break;
            }
            let Some(next) = find_next(tail, &used) else { break };
            used[next] = true;
            lp.push(segs[next].1);
        }
        if closed && lp.len() >= 3 {
            loops.push(lp);
        }
    }
    loops
}

/// Sutherland–Hodgman 半平面裁剪：保留 x ≥ `x_min`。
pub(crate) fn clip_half_plane_x(pts: &[Vec2], x_min: f64) -> Vec<Vec2> {
    if pts.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, &a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        let in_a = a[0] >= x_min - 1e-6;
        let in_b = b[0] >= x_min - 1e-6;
        if in_a != in_b {
            let d = b[0] - a[0];
            let t = (x_min - a[0]) / if d != 0.0 { d } else { 1e-12 };
            out.push([x_min, a[1] + t * (b[1] - a[1])]);
        }
        if in_b {
            out.push(if b[0] < x_min { [x_min, b[1]] } else { b });
        }
    }
    out
}

pub(crate) struct CircleFit {
    pub cx: f64,
    pub cy: f64,
    pub r: f64,
    pub max_err: f64,
    /// 點分布涵蓋的圓心角（弧度）。
    pub span: f64,
}

/// Kåsa 最小平方圓擬合（至少 6 點）。
pub(crate) fn fit_circle(pts: &[Vec2]) -> Option<CircleFit> {
    let n = pts.len();
    if n < 6 {
        return None;
    }
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n as f64;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n as f64;
    let (mut suu, mut suv, mut svv, mut suuu, mut suvv, mut svvv, mut svuu) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let (u, v) = (p[0] - mx, p[1] - my);
        let (u2, v2) = (u * u, v * v);
        suu += u2;
        suv += u * v;
        svv += v2;
        suuu += u * u2;
        suvv += u * v2;
        svvv += v * v2;
        svuu += v * u2;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-12 {
        return None;
    }
    let b1 = 0.5 * (suuu + suvv);
    let b2 = 0.5 * (svvv + svuu);
    let uc = (b1 * svv - b2 * suv) / det;
    let vc = (suu * b2 - suv * b1) / det;
    let (cx, cy) = (mx + uc, my + vc);
    let r = (uc * uc + vc * vc + (suu + svv) / n as f64).sqrt();
    if !(r > 1e-4 && r.is_finite()) {
        return None;
    }
    let max_err = range(pts.iter().map(|p| ((p[0] - cx).hypot(p[1] - cy) - r).abs())).1;
    let mut angles: Vec<f64> = pts.iter().map(|p| (p[1] - cy).atan2(p[0] - cx)).collect();
    angles.sort_by(f64::total_cmp);
    let mut max_gap = angles[0] + TAU - angles[n - 1];
    for w in angles.windows(2) {
        max_gap = max_gap.max(w[1] - w[0]);
    }
    Some(CircleFit { cx, cy, r, max_err, span: TAU - max_gap })
}

fn circumcircle(a: Vec2, b: Vec2, c: Vec2) -> Option<(f64, f64, f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: Vec2| p[0] * p[0] + p[1] * p[1];
    let cx = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let cy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    let r = (a[0] - cx).hypot(a[1] - cy);
    (r.is_finite() && r > 1e-4).then_some((cx, cy, r))
}

/// 去除重複點與共線中間點。
fn dedup_loop(raw: &[Vec2], eps: f64) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::new();
    for &p in raw {
        if out.last().is_none_or(|&last| dist(last, p) > eps) {
            out.push(p);
        }
    }
    while out.len() > 1 && dist(out[0], out[out.len() - 1]) <= eps {
        out.pop();
    }
    let mut changed = true;
    while changed && out.len() > 3 {
        changed = false;
        for i in 0..out.len() {
            let a = out[(i + out.len() - 1) % out.len()];
            let b = out[i];
            let c = out[(i + 1) % out.len()];
            let len = dist(a, c);
            if len < eps {
                continue;
            }
            let off = ((c[0] - a[0]) * (b[1] - a[1]) - (c[1] - a[1]) * (b[0] - a[0])).abs() / len;
            if off < eps * 0.25 && (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1]) > 0.0 {
                out.remove(i);
                changed = true;
                break;
            }
        }
    }
    out
}

/// 一段開放折線 → 圓弧；不符合回傳 `None`。
fn try_arc(pts: &[Vec2], scale: f64) -> Option<ProfileSeg> {
    let m = pts.len() - 1;
    let (p0, sample, pm) = (pts[0], pts[m / 2], pts[m]);
    let (cx, cy, r) = circumcircle(p0, sample, pm)?;
    if r >= 50.0 * scale {
        return None;
    }
    let angle = |p: Vec2| (p[1] - cy).atan2(p[0] - cx);
    let norm = |d: f64| d.rem_euclid(TAU);
    let a0 = angle(p0);
    let (d_mid, d_end) = (norm(angle(sample) - a0), norm(angle(pm) - a0));
    let ccw = d_mid < d_end;
    let sweep = if ccw { d_end } else { TAU - d_end };
    if !(12.0 * PI / 180.0..=200.0 * PI / 180.0).contains(&sweep) {
        return None;
    }
    let tol = (0.003 * scale).max(0.02);
    let mut previous = 0.0;
    for (i, &p) in pts.iter().enumerate().skip(1) {
        if ((p[0] - cx).hypot(p[1] - cy) - r).abs() > tol {
            return None;
        }
        let progress = if i == m {
            sweep
        } else if ccw {
            norm(angle(p) - a0)
        } else {
            norm(a0 - angle(p))
        };
        if progress < previous - 0.05 || progress > sweep + 0.05 {
            return None;
        }
        previous = progress;
    }
    let mid_angle = a0 + if ccw { 0.5 * sweep } else { -0.5 * sweep };
    Some(ProfileSeg::Arc { a: p0, mid: [cx + r * mid_angle.cos(), cy + r * mid_angle.sin()], b: pm })
}

fn fit_chain(pts: &[Vec2], scale: f64, keep_axis_line: bool, out: &mut Vec<ProfileSeg>) {
    if pts.len() < 2 {
        return;
    }
    let m = pts.len() - 1;
    let (p0, pm) = (pts[0], pts[m]);
    let chord = dist(p0, pm);
    if chord < 1e-6 {
        return;
    }
    // 僅當整條鏈的所有點都貼在軸上時才直接視為軸線段，避免兩端在軸上的圓弧（如球體半圓）被誤折成直線
    if m == 1 || (keep_axis_line && pts.iter().all(|p| p[0].abs() < 1e-4)) {
        out.push(ProfileSeg::Line { a: p0, b: pm });
        return;
    }
    // 1. 直線
    let (mut max_dist, mut max_idx) = (0.0, 1);
    for (i, p) in pts.iter().enumerate().take(m).skip(1) {
        let d = ((pm[0] - p0[0]) * (p[1] - p0[1]) - (pm[1] - p0[1]) * (p[0] - p0[0])).abs() / chord;
        if d > max_dist {
            (max_dist, max_idx) = (d, i);
        }
    }
    if max_dist <= (0.0025 * scale).max(0.015) {
        out.push(ProfileSeg::Line { a: p0, b: pm });
        return;
    }
    // 2. 圓弧
    if m >= 3
        && let Some(arc) = try_arc(pts, scale)
    {
        out.push(arc);
        return;
    }
    // 3. 在最大偏離點切分
    fit_chain(&pts[..=max_idx], scale, keep_axis_line, out);
    fit_chain(&pts[max_idx..], scale, keep_axis_line, out);
}

/// 封閉多邊形擬合為「圓」或「直線＋圓弧鏈」。`snap_x_axis` 用於旋轉體子午線（x≈0 貼到軸上）。
pub fn fit_closed_loop(raw: &[Vec2], scale: f64, snap_x_axis: bool) -> Option<FittedLoop> {
    let area = signed_area(raw);
    if area.abs() < 1e-6 * scale * scale {
        return None;
    }
    let eps = (1e-5 * scale).max(1e-5);
    // 貼軸容差要大於去重容差，否則軸上端點可能只剩略偏離軸的鄰點，轉出極窄的壞面
    let axis_tol = (2.0 * eps).max(1e-4);
    let snapped: Vec<Vec2> = raw.iter().map(|&[x, y]| [if snap_x_axis && x.abs() < axis_tol { 0.0 } else { x }, y]).collect();
    let pts = dedup_loop(&snapped, eps);
    let n = pts.len();
    if n < 3 {
        return None;
    }
    // 整圓
    if !snap_x_axis
        && n >= 8
        && let Some(c) = fit_circle(&pts)
        && c.span >= 320.0 * PI / 180.0
        && c.max_err <= (0.008 * c.r).max(0.03)
    {
        return Some(FittedLoop::Circle { center: [c.cx, c.cy], r: c.r, area });
    }
    // 轉角（> 22°）
    let cos_turn = (22.0 * PI / 180.0).cos();
    let mut corners: Vec<usize> = (0..n)
        .filter(|&i| {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (l1, l2) = (dist(a, b), dist(b, c));
            l1 >= 1e-9 && l2 >= 1e-9 && ((b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1])) / (l1 * l2) < cos_turn
        })
        .collect();
    if corners.len() < 2 {
        let mid = n / 2;
        match corners.first() {
            None => corners.extend([0, mid]),
            Some(&c) => corners.push((c + mid) % n),
        }
    }
    corners.sort_unstable();

    let mut segs = Vec::new();
    for (k, &i0) in corners.iter().enumerate() {
        let i1 = corners[(k + 1) % corners.len()];
        let mut chain = Vec::new();
        let mut i = i0;
        for _ in 0..=n {
            chain.push(pts[i]);
            if i == i1 {
                break;
            }
            i = (i + 1) % n;
        }
        fit_chain(&chain, scale, snap_x_axis, &mut segs);
    }
    (segs.len() >= 2).then_some(FittedLoop::Chain { segs, area })
}
