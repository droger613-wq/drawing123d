//! L0 2D 草圖幾何、輪廓串接、Contour 分類與 3D 網格相切鏈（純函式，零 GPU／核心依賴）。
//! 超過單檔上限的例外（AGENTS.md §1）：主題單一的 2D 草圖幾何演算法，不得加入不相關功能。
use crate::{DisplayMesh, SketchEntity, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::f64::consts::{PI, TAU};

mod axis_snap;
mod edit;
mod mesh_chain;
use edit::*;
pub use axis_snap::snap_loops_to_axis;
pub use edit::{intersect_entities, trim_entity, extend_entity, fillet_corner, offset_entity};
pub use mesh_chain::{tangent_edge_chain, tangent_face_chain, sorted_unique_u32};

pub fn add2(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn sub2(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn mul2(a: Vec2, k: f64) -> Vec2 {
    [a[0] * k, a[1] * k]
}

pub fn dot2(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn cross2(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn len2(a: Vec2) -> f64 {
    a[0].hypot(a[1])
}

pub fn dist2(a: Vec2, b: Vec2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub fn norm2(a: Vec2) -> Vec2 {
    let l = len2(a);
    if l > 1e-12 { [a[0] / l, a[1] / l] } else { [1.0, 0.0] }
}

pub fn polar2(c: Vec2, r: f64, a: f64) -> Vec2 {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

pub fn ang_of(c: Vec2, p: Vec2) -> f64 {
    (p[1] - c[1]).atan2(p[0] - c[0])
}

/// 將角度正規化到 `[0, 2π)`。
pub fn mod2pi(a: f64) -> f64 {
    a.rem_euclid(TAU)
}

/// Catmull-Rom 雲形線轉成三次貝茲曲線段（與 OCCT `d123.cpp` 完全一致）。
pub fn spline_beziers(pts: &[Vec2], closed: bool) -> Vec<[Vec2; 4]> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let pt = |i: isize| -> Vec2 {
        if closed {
            let idx = i.rem_euclid(n as isize) as usize;
            pts[idx]
        } else if i < 0 {
            sub2(mul2(pts[0], 2.0), pts[1])
        } else if i >= n as isize {
            sub2(mul2(pts[n - 1], 2.0), pts[n - 2])
        } else {
            pts[i as usize]
        }
    };
    let count = if closed { n } else { n - 1 };
    let mut segs = Vec::with_capacity(count);
    for i in 0..count as isize {
        let (p0, p1, p2, p3) = (pt(i - 1), pt(i), pt(i + 1), pt(i + 2));
        let c1 = add2(p1, mul2(sub2(p2, p0), 1.0 / 6.0));
        let c2 = sub2(p2, mul2(sub2(p3, p1), 1.0 / 6.0));
        segs.push([p1, c1, c2, p2]);
    }
    segs
}

pub(crate) fn eval_bezier(b: &[Vec2; 4], t: f64) -> Vec2 {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
    [
        w0 * b[0][0] + w1 * b[1][0] + w2 * b[2][0] + w3 * b[3][0],
        w0 * b[0][1] + w1 * b[1][1] + w2 * b[2][1] + w3 * b[3][1],
    ]
}

/// 將草圖圖元取樣成 2D 折線點串（封閉圖元首尾重合）。
/// 與指定直線首尾相連的整條折線（含該線）；封閉時首尾點相同。
pub fn line_chain(ents: &[SketchEntity], id: &str) -> Option<Vec<Vec2>> {
    let lines: Vec<(&str, Vec2, Vec2)> = ents
        .iter()
        .filter_map(|e| match e {
            SketchEntity::Line { a, b, .. } => Some((entity_id(e), *a, *b)),
            _ => None,
        })
        .collect();
    let start = lines.iter().position(|(i, _, _)| *i == id)?;
    let mut used = vec![false; lines.len()];
    used[start] = true;
    let mut pts = vec![lines[start].1, lines[start].2];
    // 先往尾端、再往開頭延伸；遇到分岔就停
    for _ in 0..2 {
        loop {
            let end = pts[pts.len() - 1];
            let mut next = lines.iter().enumerate().filter_map(|(k, (_, a, b))| {
                if used[k] {
                    None
                } else if dist2(*a, end) < 1e-6 {
                    Some((k, *b))
                } else if dist2(*b, end) < 1e-6 {
                    Some((k, *a))
                } else {
                    None
                }
            });
            let (Some((k, p)), None) = (next.next(), next.next()) else { break };
            used[k] = true;
            pts.push(p);
        }
        pts.reverse();
    }
    Some(pts)
}

pub fn sample_entity(e: &SketchEntity, segs: usize) -> Vec<Vec2> {
    let segs = segs.max(8);
    match e {
        SketchEntity::Line { a, b, .. } => vec![*a, *b],
        SketchEntity::Circle { c, r, .. } => (0..=segs).map(|i| polar2(*c, *r, (i as f64 / segs as f64) * TAU)).collect(),
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            let span = a1 - a0;
            let n = ((segs as f64 * span.abs()) / TAU).ceil().max(4.0) as usize;
            (0..=n).map(|i| polar2(*c, *r, a0 + span * (i as f64 / n as f64))).collect()
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            let (sn, cs) = rot.sin_cos();
            (0..=segs)
                .map(|i| {
                    let t = (i as f64 / segs as f64) * TAU;
                    let x = rx * t.cos();
                    let y = ry * t.sin();
                    [c[0] + x * cs - y * sn, c[1] + x * sn + y * cs]
                })
                .collect()
        }
        SketchEntity::Spline { pts, closed, .. } => {
            let mut out = Vec::new();
            for b in spline_beziers(pts, *closed) {
                let start = if out.is_empty() { 0 } else { 1 };
                for i in start..=12 {
                    out.push(eval_bezier(&b, i as f64 / 12.0));
                }
            }
            out
        }
    }
}

pub fn is_closed_entity(e: &SketchEntity) -> bool {
    match e {
        SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. } => true,
        SketchEntity::Arc { a0, a1, .. } => (a1 - a0).abs() >= TAU - 1e-6,
        SketchEntity::Spline { closed, pts, .. } => *closed && pts.len() >= 3,
        SketchEntity::Line { .. } => false,
    }
}

pub fn entity_ends(e: &SketchEntity) -> Vec<Vec2> {
    match e {
        SketchEntity::Line { a, b, .. } => vec![*a, *b],
        SketchEntity::Arc { c, r, a0, a1, .. } if (a1 - a0).abs() < TAU - 1e-6 => {
            vec![polar2(*c, *r, *a0), polar2(*c, *r, *a1)]
        }
        SketchEntity::Spline { pts, closed, .. } if !*closed && pts.len() >= 2 => {
            vec![pts[0], pts[pts.len() - 1]]
        }
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchSnapKind {
    End,
    Mid,
    Center,
    Edge,
    Grid,
    Free,
}

impl SketchSnapKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::End => "端點",
            Self::Mid => "中點",
            Self::Center => "圓心",
            Self::Edge => "邊線",
            Self::Grid => "格點",
            Self::Free => "",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchSnapPoint {
    pub p: Vec2,
    pub kind: SketchSnapKind,
}

pub fn snap_points(ents: &[SketchEntity]) -> Vec<SketchSnapPoint> {
    let mut out = Vec::new();
    for e in ents {
        for p in entity_ends(e) {
            out.push(SketchSnapPoint { p, kind: SketchSnapKind::End });
        }
        match e {
            SketchEntity::Line { a, b, .. } => {
                out.push(SketchSnapPoint { p: mul2(add2(*a, *b), 0.5), kind: SketchSnapKind::Mid });
            }
            SketchEntity::Arc { c, r, a0, a1, .. } => {
                out.push(SketchSnapPoint { p: polar2(*c, *r, 0.5 * (a0 + a1)), kind: SketchSnapKind::Mid });
                out.push(SketchSnapPoint { p: *c, kind: SketchSnapKind::Center });
            }
            SketchEntity::Circle { c, .. } | SketchEntity::Ellipse { c, .. } => {
                out.push(SketchSnapPoint { p: *c, kind: SketchSnapKind::Center });
            }
            SketchEntity::Spline { .. } => {}
        }
    }
    out
}

/// 拖曳用的吸附（v0.18 Stage 5 補吸附）：與 `viewport::subpick::sketch_snap`
/// 同一優先順序——端點／圓心／中點（取 `snap_points` 裡最近的，`pt_tol` 內才算；
/// 容差與 `sketch_snap` 一致，呼叫端傳 `(world_per_px * 12.0).max(1.0)`）→
/// 格點（`grid_step_mm` 四捨五入，`dist <= pt_tol * 0.75` 才接受，與
/// `sketch_snap` 同一門檻）→ 自由座標。
/// 與畫圖吸附不同的三點（刻意）：
/// - 被拖的圖元自己排除（`exclude_id`）：它的點會跟著拖動走，不是穩定的
///   目標；排除也能避免線段端點吸到自己另一端而縮成一點。
/// - 不吸附原點 `[0, 0]`：`sketch_snap` 的原點是假 End，背後沒有圖元，
///   拖曳吸附到它既無意義也生不出約束。
/// - 不吸附邊線（Edge）：端點／本體拖到邊上沒有明確的落點語意，先不做。
/// 只回傳吸附後的局部座標與種類，不生約束、不改圖元；呼叫端再把座標餵給
/// `move_point`／平移與 `solve()`。
pub fn snap_drag_point(
    ents: &[SketchEntity],
    exclude_id: &str,
    raw: Vec2,
    pt_tol: f64,
    grid_step_mm: f64,
) -> (Vec2, SketchSnapKind) {
    let mut best: Option<(f64, Vec2, SketchSnapKind)> = None;
    for e in ents {
        if entity_id(e) == exclude_id {
            continue;
        }
        for sp in snap_points(std::slice::from_ref(e)) {
            let d = dist2(raw, sp.p);
            if d <= pt_tol && best.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
                best = Some((d, sp.p, sp.kind));
            }
        }
    }
    if let Some((_, p, kind)) = best {
        return (p, kind);
    }
    if grid_step_mm > 0.0 {
        let gp = [
            (raw[0] / grid_step_mm).round() * grid_step_mm,
            (raw[1] / grid_step_mm).round() * grid_step_mm,
        ];
        if dist2(raw, gp) <= pt_tol * 0.75 {
            return (gp, SketchSnapKind::Grid);
        }
    }
    (raw, SketchSnapKind::Free)
}

pub fn new_entity_id(seq: &mut u64) -> String {
    *seq += 1;
    format!("e_{}", *seq)
}

pub fn rect_entities(p1: Vec2, p2: Vec2, next_id: &mut impl FnMut() -> String) -> Vec<SketchEntity> {
    let a = [p1[0].min(p2[0]), p1[1].min(p2[1])];
    let b = [p1[0].max(p2[0]), p1[1].max(p2[1])];
    if (b[0] - a[0]) < 1e-9 || (b[1] - a[1]) < 1e-9 {
        return Vec::new();
    }
    let corners = [a, [b[0], a[1]], b, [a[0], b[1]]];
    (0..4)
        .map(|i| SketchEntity::Line {
            id: next_id(),
            a: corners[i],
            b: corners[(i + 1) % 4],
        })
        .collect()
}

pub fn polygon_entities(c: Vec2, vertex: Vec2, n: usize, next_id: &mut impl FnMut() -> String) -> Vec<SketchEntity> {
    let r = dist2(c, vertex);
    if n < 3 || r < 1e-9 {
        return Vec::new();
    }
    let a0 = ang_of(c, vertex);
    let pts: Vec<Vec2> = (0..n).map(|i| polar2(c, r, a0 + (i as f64 * TAU) / n as f64)).collect();
    (0..n)
        .map(|i| SketchEntity::Line {
            id: next_id(),
            a: pts[i],
            b: pts[(i + 1) % n],
        })
        .collect()
}

/// 三點圓弧（起點 p1、終點 p3、弧上一點 p2）；共線時回傳 `None`。
pub fn arc_from_3(p1: Vec2, p3: Vec2, p2: Vec2, id: String) -> Option<SketchEntity> {
    let (ax, ay, bx, by, cx, cy) = (p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return None;
    }
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let c = [ux, uy];
    let r = dist2(c, p1);
    if r < 1e-9 {
        return None;
    }
    let (t1, t2, t3) = (ang_of(c, p1), ang_of(c, p2), ang_of(c, p3));
    let (d2, d3) = (mod2pi(t2 - t1), mod2pi(t3 - t1));
    if d2 < d3 {
        Some(SketchEntity::Arc { id, c, r, a0: t1, a1: t1 + d3 })
    } else {
        Some(SketchEntity::Arc { id, c, r, a0: t3, a1: t3 + (TAU - d3) })
    }
}

/// 圓心圓弧（圓心 c、起點決定半徑、終點決定逆時針張角）。
pub fn arc_center(c: Vec2, start: Vec2, end: Vec2, id: String) -> Option<SketchEntity> {
    let r = dist2(c, start);
    if r < 1e-9 {
        return None;
    }
    let a0 = ang_of(c, start);
    let mut sweep = mod2pi(ang_of(c, end) - a0);
    if sweep < 1e-6 {
        sweep = TAU - 1e-6;
    }
    Some(SketchEntity::Arc { id, c, r, a0, a1: a0 + sweep })
}

pub fn closest_point_on_seg(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = sub2(b, a);
    let l2 = dot2(ab, ab);
    if l2 < 1e-18 {
        return a;
    }
    let t = (dot2(sub2(p, a), ab) / l2).clamp(0.0, 1.0);
    add2(a, mul2(ab, t))
}

pub fn closest_point_on_entity(e: &SketchEntity, p: Vec2) -> Vec2 {
    match e {
        SketchEntity::Line { a, b, .. } => closest_point_on_seg(p, *a, *b),
        SketchEntity::Circle { c, r, .. } => polar2(*c, *r, ang_of(*c, p)),
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            let a = mod2pi(ang_of(*c, p) - a0);
            if a <= a1 - a0 {
                polar2(*c, *r, a0 + a)
            } else {
                let p0 = polar2(*c, *r, *a0);
                let p1 = polar2(*c, *r, *a1);
                if dist2(p, p0) <= dist2(p, p1) { p0 } else { p1 }
            }
        }
        _ => {
            let s = sample_entity(e, 128);
            let mut best = s.first().copied().unwrap_or(p);
            let mut bd = f64::INFINITY;
            for w in s.windows(2) {
                let q = closest_point_on_seg(p, w[0], w[1]);
                let d = dist2(p, q);
                if d < bd {
                    bd = d;
                    best = q;
                }
            }
            best
        }
    }
}

pub fn entity_distance(e: &SketchEntity, p: Vec2) -> f64 {
    dist2(p, closest_point_on_entity(e, p))
}

pub fn nearest_entity<'a>(ents: &'a [SketchEntity], p: Vec2, tol: f64) -> Option<&'a SketchEntity> {
    let mut best = None;
    let mut bd = tol;
    for e in ents {
        let d = entity_distance(e, p);
        if d <= bd {
            bd = d;
            best = Some(e);
        }
    }
    best
}

pub fn entity_id(e: &SketchEntity) -> &str {
    match e {
        SketchEntity::Line { id, .. }
        | SketchEntity::Circle { id, .. }
        | SketchEntity::Arc { id, .. }
        | SketchEntity::Ellipse { id, .. }
        | SketchEntity::Spline { id, .. } => id.as_str(),
    }
}

/// 封閉輪廓分組（與 V16 `profile.ts` 一致）：封閉圖元各自成環；開放圖元依端點首尾相接。
pub fn profile_chains(ents: &[SketchEntity]) -> Vec<Vec<SketchEntity>> {
    let mut chains: Vec<Vec<SketchEntity>> = ents.iter().filter(|e| is_closed_entity(e)).cloned().map(|e| vec![e]).collect();
    let open: Vec<(&SketchEntity, [Vec2; 2])> = ents
        .iter()
        .filter(|e| !is_closed_entity(e))
        .filter_map(|e| {
            let ends = entity_ends(e);
            (ends.len() == 2 && dist2(ends[0], ends[1]) > 1e-9).then(|| (e, [ends[0], ends[1]]))
        })
        .collect();
    let mut used = vec![false; open.len()];
    let tol = 1e-4;
    for i in 0..open.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut chain = vec![i];
        let start = open[i].1[0];
        let mut end = open[i].1[1];
        let mut closed = false;
        for _ in 0..open.len() {
            if dist2(end, start) < tol && chain.len() > 1 {
                closed = true;
                break;
            }
            let next = (0..open.len()).find(|&j| !used[j] && (dist2(open[j].1[0], end) < tol || dist2(open[j].1[1], end) < tol));
            let Some(j) = next else {
                break;
            };
            used[j] = true;
            chain.push(j);
            end = if dist2(open[j].1[0], end) < tol { open[j].1[1] } else { open[j].1[0] };
        }
        if closed || (dist2(end, start) < tol && chain.len() > 1) {
            chains.push(chain.into_iter().map(|idx| open[idx].0.clone()).collect());
        }
    }
    chains
}

fn curves_of(e: &SketchEntity) -> Vec<Vec<f64>> {
    match e {
        SketchEntity::Line { a, b, .. } => {
            if dist2(*a, *b) < 1e-9 {
                Vec::new()
            } else {
                vec![vec![0.0, a[0], a[1], b[0], b[1]]]
            }
        }
        SketchEntity::Circle { c, r, .. } => {
            if *r <= 1e-9 { Vec::new() } else { vec![vec![1.0, c[0], c[1], *r]] }
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            if *r <= 1e-9 || (a1 - a0).abs() < 1e-9 {
                Vec::new()
            } else if (a1 - a0).abs() >= TAU - 1e-6 {
                vec![vec![1.0, c[0], c[1], *r]]
            } else {
                let p0 = polar2(*c, *r, *a0);
                let pm = polar2(*c, *r, 0.5 * (a0 + a1));
                let p1 = polar2(*c, *r, *a1);
                vec![vec![2.0, p0[0], p0[1], pm[0], pm[1], p1[0], p1[1]]]
            }
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            if *rx <= 1e-9 || *ry <= 1e-9 {
                return Vec::new();
            }
            let (mut rx, mut ry, mut rot) = (*rx, *ry, *rot);
            if ry > rx {
                std::mem::swap(&mut rx, &mut ry);
                rot += PI * 0.5;
            }
            let (sn, cs) = rot.sin_cos();
            vec![vec![3.0, c[0], c[1], rx, ry, cs, sn]]
        }
        SketchEntity::Spline { pts, closed, .. } => spline_beziers(pts, *closed)
            .into_iter()
            .map(|b| vec![4.0, b[0][0], b[0][1], b[1][0], b[1][1], b[2][0], b[2][1], b[3][0], b[3][1]])
            .collect(),
    }
}

/// 將草圖封閉迴圈編碼為 `cadrum::d123_regions` / `d123_extrude` / `d123_revolve` 的 `f64` 陣列。
pub fn encode_loops(ents: &[SketchEntity]) -> Vec<f64> {
    let chains = profile_chains(ents);
    let mut out = vec![chains.len() as f64];
    for chain in &chains {
        let curves: Vec<Vec<f64>> = chain.iter().flat_map(curves_of).collect();
        out.push(curves.len() as f64);
        for c in curves {
            out.extend_from_slice(&c);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContourGroup {
    pub outer: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
}

pub fn signed_area_2d(poly: &[Vec2]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a * 0.5
}

/// 依巢狀深度分類文字／2D 面輪廓為「外框（逆時針）」與「內孔（順時針）」（與 V16 `ttf.ts` 一致）。
pub fn classify_contours(contours: &[Vec<Vec2>]) -> Vec<ContourGroup> {
    let mut clean: Vec<(Vec<Vec2>, f64)> = contours
        .iter()
        .filter_map(|c| {
            let mut dedup: Vec<Vec2> = Vec::new();
            for &p in c {
                if dedup.last().is_none_or(|&last| dist2(p, last) > 1e-4) {
                    dedup.push(p);
                }
            }
            if dedup.len() > 2 && dist2(dedup[0], *dedup.last().unwrap()) <= 1e-4 {
                dedup.pop();
            }
            let area = signed_area_2d(&dedup);
            (dedup.len() >= 3 && area.abs() > 1e-5).then_some((dedup, area))
        })
        .collect();
    clean.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));

    let mut outers: Vec<(Vec<Vec2>, Vec<Vec<Vec2>>)> = Vec::new();
    for i in 0..clean.len() {
        let probe = clean[i].0[0];
        let mut depth = 0usize;
        for j in 0..i {
            if point_in_poly_2d(probe, &clean[j].0) {
                depth += 1;
            }
        }
        if depth % 2 == 0 {
            let mut pts = clean[i].0.clone();
            if clean[i].1 < 0.0 {
                pts.reverse();
            }
            outers.push((pts, Vec::new()));
        } else {
            let mut hole_pts = clean[i].0.clone();
            if clean[i].1 > 0.0 {
                hole_pts.reverse();
            }
            if let Some(parent) = outers.iter_mut().rev().find(|(outer, _)| point_in_poly_2d(probe, outer)) {
                parent.1.push(hole_pts);
            }
        }
    }
    outers.into_iter().map(|(outer, holes)| ContourGroup { outer, holes }).collect()
}

/// 依 `BTreeMap` 的排序鍵建構穩定的幾何鍵片段（排除 `id`）。
pub(crate) fn entity_stable_sig(e: &SketchEntity, fmt: &dyn Fn(f64) -> String) -> String {
    match e {
        SketchEntity::Line { a, b, .. } => format!("line({},{},{},{})", fmt(a[0]), fmt(a[1]), fmt(b[0]), fmt(b[1])),
        SketchEntity::Circle { c, r, .. } => format!("circle({},{},{})", fmt(c[0]), fmt(c[1]), fmt(*r)),
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            format!("arc({},{},{},{},{})", fmt(c[0]), fmt(c[1]), fmt(*r), fmt(*a0), fmt(*a1))
        }
        SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
            format!("ellipse({},{},{},{},{})", fmt(c[0]), fmt(c[1]), fmt(*rx), fmt(*ry), fmt(*rot))
        }
        SketchEntity::Spline { pts, closed, .. } => {
            let ps: Vec<String> = pts.iter().map(|p| format!("{},{}", fmt(p[0]), fmt(p[1]))).collect();
            format!("spline([{}],{closed})", ps.join(";"))
        }
    }
}

/// 圖元外框 `[min_x, min_y, max_x, max_y]`（草圖智慧縮放的寬／高與
/// CLI info 揭露用）。圓／橢圓用解析外框，弧含跨過的四個正方向點，
/// Spline 以取樣近似。沒有圖元回 `None`。
pub fn entities_bbox(entities: &[SketchEntity]) -> Option<[f64; 4]> {
    let mut out: Option<[f64; 4]> = None;
    let mut eat = |p: Vec2| {
        out = Some(match out {
            None => [p[0], p[1], p[0], p[1]],
            Some(b) => [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
        });
    };
    for e in entities {
        match e {
            SketchEntity::Line { a, b, .. } => {
                eat(*a);
                eat(*b);
            }
            SketchEntity::Circle { c, r, .. } => {
                eat([c[0] - r, c[1] - r]);
                eat([c[0] + r, c[1] + r]);
            }
            SketchEntity::Arc { c, r, a0, a1, .. } => {
                eat(polar2(*c, *r, *a0));
                eat(polar2(*c, *r, *a1));
                let span = (a1 - a0).rem_euclid(TAU);
                for k in 0..4 {
                    let card = k as f64 * PI * 0.5;
                    if (card - a0).rem_euclid(TAU) <= span + 1e-12 {
                        eat(polar2(*c, *r, card));
                    }
                }
            }
            SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
                let (sn, cs) = rot.sin_cos();
                let ex = ((rx * cs).powi(2) + (ry * sn).powi(2)).sqrt();
                let ey = ((rx * sn).powi(2) + (ry * cs).powi(2)).sqrt();
                eat([c[0] - ex, c[1] - ey]);
                eat([c[0] + ex, c[1] + ey]);
            }
            SketchEntity::Spline { .. } => {
                for p in sample_entity(e, 64) {
                    eat(p);
                }
            }
        }
    }
    out
}

pub fn round_sig_map(params: &BTreeMap<String, f64>, fmt: &dyn Fn(f64) -> String) -> String {
    params.iter().map(|(k, v)| format!("{k}={}", fmt(*v))).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod chain_tests;
