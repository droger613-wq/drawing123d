//! 非長方形屋頂幾何：屋簷外擴輪廓、凸多邊形四面斜、正交凹多邊形分塊四面斜與裁剪。

use super::roof::{OVER, RIM, Roof, RoofKind, prism};
use super::wall::crosses;
use super::{closed_lines, interior_point, operand};
use crate::sketch::{point_in_poly_2d, signed_area_2d};
use crate::{BoolOp, Geom, Operand, ProfileRef, Vec2};
use glam::{DMat4, DVec2, DVec3, DVec4};

const MAX_MITER: f64 = 4.0;
const ORTHO_MAX_GRID: usize = 20;

/// 判斷逆時針輪廓是否為對齊座標軸且尺寸相符的長方形。
pub(super) fn is_rect(pts: &[Vec2], w: f64, d: f64) -> bool {
    if pts.len() != 4 {
        return false;
    }
    let area = signed_area_2d(pts).abs();
    if (area - w * d).abs() > 1.0 {
        return false;
    }
    let (hw, hd) = (w * 0.5, d * 0.5);
    pts.iter().all(|&[x, y]| ((x.abs() - hw).abs() < 1.0) && ((y.abs() - hd).abs() < 1.0))
}

fn is_convex_ccw(pts: &[Vec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let p = |i: usize| DVec2::from_array(pts[i % n]);
    (0..n).all(|i| (p(i + 1) - p(i)).perp_dot(p(i + 2) - p(i + 1)) >= -1e-6)
}

/// CCW 多邊形等距偏移（正值往外、負值往內）；若退化或自交則回傳 `None`。
fn offset_ccw(pts: &[Vec2], dist: f64) -> Option<Vec<Vec2>> {
    let n = pts.len();
    if n < 3 || !dist.is_finite() {
        return None;
    }
    if dist.abs() < 1e-6 {
        return Some(pts.to_vec());
    }
    let p = |i: usize| DVec2::from_array(pts[i % n]);
    let seg_dir = |i: usize| (p(i + 1) - p(i)).normalize_or_zero();
    let outward = |i: usize| {
        let d = seg_dir(i);
        DVec2::new(d.y, -d.x)
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let (na, nb) = (outward(prev), outward(i));
        let m = (na + nb).normalize_or(na);
        let denom = m.dot(na);
        if denom.abs() < 1e-6 {
            out.push((p(i) + na * dist).to_array());
        } else {
            let scale = (dist / denom).clamp(-dist.abs() * MAX_MITER, dist.abs() * MAX_MITER);
            out.push((p(i) + m * scale).to_array());
        }
    }
    for i in 0..n {
        let old = seg_dir(i);
        let moved = DVec2::from_array(out[(i + 1) % n]) - DVec2::from_array(out[i]);
        if moved.dot(old) <= 1e-3 {
            return None;
        }
    }
    if crosses(&[out.clone()]) || signed_area_2d(&out) <= 1.0 {
        return None;
    }
    Some(out)
}

fn ccw(pts: &[Vec2]) -> Vec<Vec2> {
    let mut out = pts.to_vec();
    if signed_area_2d(&out) < 0.0 {
        out.reverse();
    }
    out
}

/// 計算屋簷外擴後的外框；遇到內凹自交時二分縮小安全外擴距離。
pub(super) fn overhang_poly(pts: &[Vec2], over: f64) -> Vec<Vec2> {
    let pts = ccw(pts);
    if over <= 1e-6 {
        return pts;
    }
    if let Some(full) = offset_ccw(&pts, over) {
        return full;
    }
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    let mut best = pts.clone();
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        if let Some(cand) = offset_ccw(&pts, over * mid) {
            best = cand;
            lo = mid;
        } else {
            hi = mid;
        }
    }
    best
}

fn extrude_poly(pts: &[Vec2], z0: f64, z1: f64) -> Option<Operand> {
    let point = interior_point(pts)?;
    let geom = Geom::Extrude { profile: ProfileRef { entities: closed_lines("rp", pts), point }, dist: z1 - z0, draft: 0.0 };
    Some(operand(geom, DMat4::from_translation(DVec3::Z * z0)))
}

fn extrude_ring(outer: &[Vec2], inner: &[Vec2], z0: f64, z1: f64) -> Option<Operand> {
    let a = DVec2::from_array(outer[0]);
    let b = DVec2::from_array(outer[1]);
    let dir = (b - a).normalize_or_zero();
    let inward = DVec2::new(-dir.y, dir.x);
    let mid_out = (a + b) * 0.5;
    let ia = DVec2::from_array(inner[0]);
    let ib = DVec2::from_array(inner[1]);
    let dist_in = (ia - a).dot(inward).max((ib - b).dot(inward)).abs();
    let point = (mid_out + inward * (dist_in * 0.5)).to_array();
    if !point_in_poly_2d(point, outer) || point_in_poly_2d(point, inner) {
        return None;
    }
    let mut ents = closed_lines("ro", outer);
    ents.extend(closed_lines("ri", inner));
    let geom = Geom::Extrude { profile: ProfileRef { entities: ents, point }, dist: z1 - z0, draft: 0.0 };
    Some(operand(geom, DMat4::from_translation(DVec3::Z * z0)))
}

/// 沿凸多邊形每條外邊建立向內上斜的半空間楔塊，取交集即得任意凸多邊形四面斜體積。
fn convex_hip_solid(pts: &[Vec2], slope: f64, over: f64, inner: bool, rise: f64, span: f64) -> Option<Operand> {
    let n = pts.len();
    let low = -over * slope;
    let reach = span * 2.0 + 4.0 * over + 4.0 * OVER / slope;
    let eave_out = if inner { over + OVER / slope } else { over + RIM };
    let mut groups = Vec::with_capacity(n);
    for i in 0..n {
        let a = DVec2::from_array(pts[i]);
        let b = DVec2::from_array(pts[(i + 1) % n]);
        let dir = (b - a).normalize_or_zero();
        if dir.length_squared() < 0.5 {
            continue;
        }
        let inward = DVec2::new(-dir.y, dir.x);
        // 斷面 X 為往內距離（從屋簷外緣起算）、Y 為高度
        let x0 = -eave_out;
        let x1 = reach;
        let (prof, pt): (Vec<Vec2>, Vec2) = if inner {
            let y_bot = low - OVER;
            let y_top_1 = y_bot + (x1 - x0) * slope;
            (vec![[x0, y_bot], [x1, y_bot], [x1, y_top_1]], [(x0 + 2.0 * x1) / 3.0, (2.0 * y_bot + y_top_1) / 3.0])
        } else {
            let y_bot = low;
            let y_top_0 = low + rise - RIM * slope;
            let y_top_1 = y_top_0 + (x1 - x0) * slope;
            (
                vec![[x0, y_bot], [x1, y_bot], [x1, y_top_1], [x0, y_top_0]],
                [(x0 + x1) * 0.5, (y_bot + (y_top_0 + y_top_1) * 0.5) * 0.5],
            )
        };
        let geom = Geom::Extrude { profile: ProfileRef { entities: closed_lines("hw", &prof), point: pt }, dist: reach * 2.0, draft: 0.0 };
        let origin = a - dir * reach;
        let m = DMat4::from_cols(
            inward.extend(0.0).extend(0.0),
            DVec4::Z,
            dir.extend(0.0).extend(0.0),
            origin.extend(0.0).extend(1.0),
        );
        groups.push(vec![operand(geom, m)]);
    }
    if groups.is_empty() {
        return None;
    }
    Some(operand(Geom::Bool { op: BoolOp::Common, groups }, DMat4::IDENTITY))
}

fn rect_hip_meet(w: f64, d: f64, slope: f64, rise: f64, over: f64, inner: bool) -> Operand {
    let low = -over * slope;
    let long = w.max(d) * 2.0 + 4.0 * over + 4.0 * OVER / slope;
    let shape = |size: f64| {
        if inner {
            let x = size / 2.0 + over + OVER / slope;
            vec![[-x, low - OVER], [x, low - OVER], [0.0, x * slope + low - OVER]]
        } else {
            let x = size / 2.0 + over + RIM;
            let (edge, peak) = (low + rise - RIM * slope, (x - RIM) * slope + low + rise);
            vec![[-x, low], [x, low], [x, edge], [0.0, peak], [-x, edge]]
        }
    };
    let quarter = DMat4::from_rotation_z(-std::f64::consts::FRAC_PI_2);
    let a = prism(&shape(d), long, -long / 2.0);
    let b = prism(&shape(w), long, -long / 2.0);
    let b = operand(b.geom, quarter * DMat4::from_cols_array(&b.m));
    operand(Geom::Bool { op: BoolOp::Common, groups: vec![vec![a], vec![b]] }, DMat4::IDENTITY)
}

fn dedup_sorted(mut vals: Vec<f64>) -> Vec<f64> {
    vals.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::with_capacity(vals.len());
    for v in vals {
        if out.last().is_none_or(|&last| (v - last).abs() > 1e-2) {
            out.push(v);
        }
    }
    out
}

/// 正交凹多邊形以極大內部矩形覆蓋（L/T/+ 得 2 塊、U 得 3 塊），回傳 `(中心, 寬, 深)`。
fn ortho_cover(pts: &[Vec2]) -> Option<Vec<(DVec2, f64, f64)>> {
    let n = pts.len();
    let aligned = (0..n).all(|i| {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        (a[0] - b[0]).abs() < 1e-2 || (a[1] - b[1]).abs() < 1e-2
    });
    if !aligned {
        return None;
    }
    let xs = dedup_sorted(pts.iter().map(|p| p[0]).collect());
    let ys = dedup_sorted(pts.iter().map(|p| p[1]).collect());
    let (nx, ny) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
    if nx == 0 || ny == 0 || nx > ORTHO_MAX_GRID || ny > ORTHO_MAX_GRID {
        return None;
    }
    let inside = (0..ny)
        .map(|j| {
            let cy = (ys[j] + ys[j + 1]) * 0.5;
            (0..nx).map(|i| point_in_poly_2d([(xs[i] + xs[i + 1]) * 0.5, cy], pts)).collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut covered = vec![vec![false; nx]; ny];
    let mut rects = Vec::new();
    loop {
        let mut best: Option<(usize, usize, usize, usize, usize, f64)> = None;
        for y0 in 0..ny {
            for x0 in 0..nx {
                if !inside[y0][x0] {
                    continue;
                }
                for y1 in y0..ny {
                    for x1 in x0..nx {
                        if !(y0..=y1).all(|y| (x0..=x1).all(|x| inside[y][x])) {
                            break;
                        }
                        let new_cells: usize = (y0..=y1)
                            .map(|y| (x0..=x1).filter(|&x| !covered[y][x]).count())
                            .sum();
                        if new_cells == 0 {
                            continue;
                        }
                        let area = (xs[x1 + 1] - xs[x0]) * (ys[y1 + 1] - ys[y0]);
                        let pick = best.is_none_or(|(_, _, _, _, bn, ba)| new_cells > bn || (new_cells == bn && area > ba));
                        if pick {
                            best = Some((x0, y0, x1, y1, new_cells, area));
                        }
                    }
                }
            }
        }
        let Some((x0, y0, x1, y1, _, _)) = best else { break };
        for row in &mut covered[y0..=y1] {
            for cell in &mut row[x0..=x1] {
                *cell = true;
            }
        }
        let (w, d) = (xs[x1 + 1] - xs[x0], ys[y1 + 1] - ys[y0]);
        let c = DVec2::new((xs[x0] + xs[x1 + 1]) * 0.5, (ys[y0] + ys[y1 + 1]) * 0.5);
        rects.push((c, w, d));
    }
    (!rects.is_empty()).then_some(rects)
}

fn poly_hip_geom(r: &Roof, outline: &[Vec2], p_over: &[Vec2]) -> Result<Geom, String> {
    let (s, v, o) = (r.slope(), r.rise(), r.over);
    let low = -o * s;
    let top = r.top() + OVER;
    if is_convex_ccw(outline) {
        let span = r.w.max(r.d);
        let outer = convex_hip_solid(outline, s, o, false, v, span).ok_or("屋頂輪廓無法建立四面斜屋頂")?;
        let inner = convex_hip_solid(outline, s, o, true, v, span).ok_or("屋頂輪廓無法建立四面斜屋頂")?;
        return Ok(Geom::Bool { op: BoolOp::Cut, groups: vec![vec![outer], vec![inner]] });
    }
    let Some(clip) = extrude_poly(p_over, low - OVER, top) else {
        return Ok(r.hip());
    };
    if let Some(rects) = ortho_cover(outline) {
        let mut outers = Vec::with_capacity(rects.len());
        let mut inners = Vec::with_capacity(rects.len());
        for (c, rw, rd) in rects {
            let tr = DMat4::from_translation(c.extend(0.0));
            let o_op = rect_hip_meet(rw, rd, s, v, o, false);
            let i_op = rect_hip_meet(rw, rd, s, v, o, true);
            outers.push(vec![operand(o_op.geom, tr * DMat4::from_cols_array(&o_op.m))]);
            inners.push(vec![operand(i_op.geom, tr * DMat4::from_cols_array(&i_op.m))]);
        }
        let outer_all = operand(Geom::Bool { op: BoolOp::Union, groups: outers }, DMat4::IDENTITY);
        let inner_all = operand(Geom::Bool { op: BoolOp::Union, groups: inners }, DMat4::IDENTITY);
        let cut = operand(Geom::Bool { op: BoolOp::Cut, groups: vec![vec![outer_all], vec![inner_all]] }, DMat4::IDENTITY);
        return Ok(Geom::Bool { op: BoolOp::Common, groups: vec![vec![cut], vec![clip]] });
    }
    let raw = operand(r.hip(), DMat4::IDENTITY);
    Ok(Geom::Bool { op: BoolOp::Common, groups: vec![vec![raw], vec![clip]] })
}

pub(super) fn poly_geom(r: &Roof) -> Result<Geom, String> {
    let outline = ccw(&r.outline);
    let p_over = overhang_poly(&outline, r.over);
    if r.kind == RoofKind::Hip {
        return poly_hip_geom(r, &outline, &p_over);
    }
    let long = r.w + 2.0 * r.over + 2.0 * OVER;
    let low = -r.over * r.slope() - OVER;
    let top = r.top() + OVER;
    let board = prism(&r.board(), long, -long * 0.5);
    let Some(clip) = extrude_poly(&p_over, low, top) else {
        return Err("屋頂輪廓無法產生屋頂板".into());
    };
    let roof_board = operand(Geom::Bool { op: BoolOp::Common, groups: vec![vec![board], vec![clip]] }, DMat4::IDENTITY);
    if r.gable <= 0.0 {
        return Ok(roof_board.geom);
    }
    // shortcut: skips perimeter gable infill cleanly if wall outline is too narrow to offset inward by r.gable
    let Some(p_in) = offset_ccw(&outline, -r.gable).filter(|inn| !crosses(&[outline.clone(), inn.clone()])) else {
        return Ok(roof_board.geom);
    };
    let Some(ring) = extrude_ring(&outline, &p_in, 0.0, top) else {
        return Ok(roof_board.geom);
    };
    let under = prism(&r.under(), long, -long * 0.5);
    let gable = operand(Geom::Bool { op: BoolOp::Common, groups: vec![vec![ring], vec![under]] }, DMat4::IDENTITY);
    Ok(Geom::Bool { op: BoolOp::Union, groups: vec![vec![roof_board], vec![gable]] })
}
