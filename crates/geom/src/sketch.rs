//! L0 2D 草圖幾何、輪廓串接、Contour 分類與 3D 網格相切鏈（純函式，零 GPU／核心依賴）。
use crate::{DisplayMesh, SketchEntity, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::f64::consts::{PI, TAU};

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

fn on_arc(c: Vec2, a0: f64, a1: f64, p: Vec2) -> bool {
    mod2pi(ang_of(c, p) - a0) <= (a1 - a0) + 1e-9
}

fn line_circle(a: Vec2, b: Vec2, c: Vec2, r: f64) -> Vec<Vec2> {
    let d = sub2(b, a);
    let f = sub2(a, c);
    let aa = dot2(d, d);
    let bb = 2.0 * dot2(f, d);
    let cc = dot2(f, f) - r * r;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < 0.0 || aa < 1e-18 {
        return Vec::new();
    }
    let sq = disc.sqrt();
    [(-bb - sq) / (2.0 * aa), (-bb + sq) / (2.0 * aa)]
        .into_iter()
        .filter(|&t| (-1e-9..=1.0 + 1e-9).contains(&t))
        .map(|t| add2(a, mul2(d, t)))
        .collect()
}

fn circle_circle(c1: Vec2, r1: f64, c2: Vec2, r2: f64) -> Vec<Vec2> {
    let d = dist2(c1, c2);
    if d < 1e-12 || d > r1 + r2 + 1e-9 || d < (r1 - r2).abs() - 1e-9 {
        return Vec::new();
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let m = add2(c1, mul2(sub2(c2, c1), a / d));
    let o = [-(c2[1] - c1[1]) * h / d, (c2[0] - c1[0]) * h / d];
    if h < 1e-12 { vec![m] } else { vec![add2(m, o), sub2(m, o)] }
}

/// 計算兩草圖圖元交點。
pub fn intersect_entities(e1: &SketchEntity, e2: &SketchEntity) -> Vec<Vec2> {
    let is_exact = |e: &SketchEntity| matches!(e, SketchEntity::Line { .. } | SketchEntity::Circle { .. } | SketchEntity::Arc { .. });
    if is_exact(e1) && is_exact(e2) {
        match (e1, e2) {
            (SketchEntity::Line { a: a1, b: b1, .. }, SketchEntity::Line { a: a2, b: b2, .. }) => {
                let (d1, d2) = (sub2(*b1, *a1), sub2(*b2, *a2));
                let den = cross2(d1, d2);
                if den.abs() < 1e-12 {
                    return Vec::new();
                }
                let diff = sub2(*a2, *a1);
                let t = cross2(diff, d2) / den;
                let u = cross2(diff, d1) / den;
                if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
                    vec![add2(*a1, mul2(d1, t))]
                } else {
                    Vec::new()
                }
            }
            (SketchEntity::Line { a, b, .. }, SketchEntity::Circle { c, r, .. })
            | (SketchEntity::Circle { c, r, .. }, SketchEntity::Line { a, b, .. }) => line_circle(*a, *b, *c, *r),
            (SketchEntity::Line { a, b, .. }, SketchEntity::Arc { c, r, a0, a1, .. })
            | (SketchEntity::Arc { c, r, a0, a1, .. }, SketchEntity::Line { a, b, .. }) => {
                line_circle(*a, *b, *c, *r).into_iter().filter(|&p| on_arc(*c, *a0, *a1, p)).collect()
            }
            (SketchEntity::Circle { c: c1, r: r1, .. }, SketchEntity::Circle { c: c2, r: r2, .. }) => {
                circle_circle(*c1, *r1, *c2, *r2)
            }
            (SketchEntity::Circle { c: c1, r: r1, .. }, SketchEntity::Arc { c: c2, r: r2, a0, a1, .. })
            | (SketchEntity::Arc { c: c2, r: r2, a0, a1, .. }, SketchEntity::Circle { c: c1, r: r1, .. }) => {
                circle_circle(*c1, *r1, *c2, *r2).into_iter().filter(|&p| on_arc(*c2, *a0, *a1, p)).collect()
            }
            (
                SketchEntity::Arc { c: c1, r: r1, a0: a10, a1: a11, .. },
                SketchEntity::Arc { c: c2, r: r2, a0: a20, a1: a21, .. },
            ) => circle_circle(*c1, *r1, *c2, *r2)
                .into_iter()
                .filter(|&p| on_arc(*c1, *a10, *a11, p) && on_arc(*c2, *a20, *a21, p))
                .collect(),
            _ => Vec::new(),
        }
    } else {
        let s1 = sample_entity(e1, 256);
        let s2 = sample_entity(e2, 256);
        let mut out: Vec<Vec2> = Vec::new();
        for w1 in s1.windows(2) {
            let l1 = SketchEntity::Line { id: String::new(), a: w1[0], b: w1[1] };
            for w2 in s2.windows(2) {
                let l2 = SketchEntity::Line { id: String::new(), a: w2[0], b: w2[1] };
                for p in intersect_entities(&l1, &l2) {
                    if !out.iter().any(|&q| dist2(p, q) < 1e-6) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }
}

/// 修剪草圖圖元：移除點擊處介於兩最近交點間的區段。
pub fn trim_entity(ents: &[SketchEntity], id: &str, click: Vec2, next_id: &mut impl FnMut() -> String) -> Result<Vec<SketchEntity>, String> {
    let e = ents.iter().find(|x| match x {
        SketchEntity::Line { id: eid, .. }
        | SketchEntity::Circle { id: eid, .. }
        | SketchEntity::Arc { id: eid, .. }
        | SketchEntity::Ellipse { id: eid, .. }
        | SketchEntity::Spline { id: eid, .. } => eid == id,
    }).ok_or("找不到要修剪的線")?;
    let rest: Vec<SketchEntity> = ents.iter().filter(|x| entity_id(x) != id).cloned().collect();
    let pts: Vec<Vec2> = rest.iter().flat_map(|o| intersect_entities(e, o)).collect();
    match e {
        SketchEntity::Line { a, b, .. } => {
            let d = sub2(*b, *a);
            let l2 = dot2(d, d);
            if l2 < 1e-18 {
                return Ok(rest);
            }
            let mut ts: Vec<f64> = pts
                .iter()
                .map(|p| dot2(sub2(*p, *a), d) / l2)
                .filter(|&t| t > 1e-6 && t < 1.0 - 1e-6)
                .collect();
            ts.sort_by(f64::total_cmp);
            let tc = dot2(sub2(click, *a), d) / l2;
            let lo = ts.iter().copied().filter(|&t| t <= tc).fold(0.0f64, f64::max);
            let hi = ts.iter().copied().filter(|&t| t > tc).fold(1.0f64, f64::min);
            let mut out = rest;
            if lo > 1e-6 {
                out.push(SketchEntity::Line { id: next_id(), a: *a, b: add2(*a, mul2(d, lo)) });
            }
            if hi < 1.0 - 1e-6 {
                out.push(SketchEntity::Line { id: next_id(), a: add2(*a, mul2(d, hi)), b: *b });
            }
            Ok(out)
        }
        SketchEntity::Circle { c, r, .. } => {
            let mut angs: Vec<f64> = pts.iter().map(|p| mod2pi(ang_of(*c, *p))).collect();
            angs.sort_by(f64::total_cmp);
            angs.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
            if angs.len() < 2 {
                return Ok(rest);
            }
            let ac = mod2pi(ang_of(*c, click));
            let i = angs.iter().position(|&a| a > ac).unwrap_or(0);
            let next = angs[i];
            let prev = angs[(i + angs.len() - 1) % angs.len()];
            let mut out = rest;
            out.push(SketchEntity::Arc {
                id: next_id(),
                c: *c,
                r: *r,
                a0: next,
                a1: next + mod2pi(prev - next),
            });
            Ok(out)
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            let span = a1 - a0;
            let mut rel: Vec<f64> = pts
                .iter()
                .map(|p| mod2pi(ang_of(*c, *p) - a0))
                .filter(|&a| a > 1e-6 && a < span - 1e-6)
                .collect();
            rel.sort_by(f64::total_cmp);
            let rc = mod2pi(ang_of(*c, click) - a0);
            let lo = rel.iter().copied().filter(|&a| a <= rc).fold(0.0f64, f64::max);
            let hi = rel.iter().copied().filter(|&a| a > rc).fold(span, f64::min);
            let mut out = rest;
            if lo > 1e-6 {
                out.push(SketchEntity::Arc { id: next_id(), c: *c, r: *r, a0: *a0, a1: a0 + lo });
            }
            if hi < span - 1e-6 {
                out.push(SketchEntity::Arc { id: next_id(), c: *c, r: *r, a0: a0 + hi, a1: *a1 });
            }
            Ok(out)
        }
        _ => {
            if pts.is_empty() {
                Ok(rest)
            } else {
                Err("橢圓與雲形線只能在無交點時整條刪除；請改用直線、圓或圓弧".into())
            }
        }
    }
}

/// 延伸直線：將靠近點擊處的端點延伸到最近的交點。
pub fn extend_entity(ents: &[SketchEntity], id: &str, click: Vec2) -> Result<Vec<SketchEntity>, String> {
    let Some(SketchEntity::Line { a, b, .. }) = ents.iter().find(|x| entity_id(x) == id) else {
        return Err("延伸目前只支援直線".into());
    };
    let at_b = dist2(click, *b) < dist2(click, *a);
    let from = if at_b { *b } else { *a };
    let other = if at_b { *a } else { *b };
    let dir = norm2(sub2(from, other));
    let far = add2(from, mul2(dir, 1e5));
    let ray = SketchEntity::Line { id: String::new(), a: from, b: far };
    let mut best: Option<Vec2> = None;
    let mut bd = f64::INFINITY;
    for o in ents {
        if entity_id(o) == id {
            continue;
        }
        for p in intersect_entities(&ray, o) {
            let d = dot2(sub2(p, from), dir);
            if d > 1e-6 && d < bd {
                bd = d;
                best = Some(p);
            }
        }
    }
    let best = best.ok_or("延伸方向上沒有可以接到的線")?;
    Ok(ents
        .iter()
        .map(|x| {
            if entity_id(x) == id {
                SketchEntity::Line {
                    id: id.to_owned(),
                    a: if at_b { *a } else { best },
                    b: if at_b { best } else { *b },
                }
            } else {
                x.clone()
            }
        })
        .collect())
}

/// 在兩條直線的共同角點做草圖圓角。
pub fn fillet_corner(
    ents: &[SketchEntity],
    corner: Vec2,
    r: f64,
    tol: f64,
    next_id: &mut impl FnMut() -> String,
) -> Result<Vec<SketchEntity>, String> {
    if !(r > 0.0) {
        return Err("圓角半徑必須大於 0".into());
    }
    let mut v: Option<Vec2> = None;
    let mut touching: Vec<(String, Vec2, Vec2, bool)> = Vec::new();
    for e in ents {
        if let SketchEntity::Line { id, a, b } = e {
            for at_b in [false, true] {
                let p = if at_b { *b } else { *a };
                if dist2(p, corner) <= tol && v.is_none_or(|vp| dist2(p, vp) < 1e-6) {
                    v = Some(v.unwrap_or(p));
                    touching.push((id.clone(), *a, *b, at_b));
                }
            }
        }
    }
    let (Some(vv), 2) = (v, touching.len()) else {
        return Err("請點在兩條直線相接的角上".into());
    };
    let (id1, a1, b1, at_b1) = &touching[0];
    let (id2, a2, b2, at_b2) = &touching[1];
    let p_other1 = if *at_b1 { *a1 } else { *b1 };
    let p_other2 = if *at_b2 { *a2 } else { *b2 };
    let u1 = norm2(sub2(p_other1, vv));
    let u2 = norm2(sub2(p_other2, vv));
    let cos_a = dot2(u1, u2).clamp(-1.0, 1.0);
    let half = cos_a.acos() * 0.5;
    if half < 1e-4 || (half - PI * 0.5).abs() < 1e-4 {
        return Err("這兩條線是直線相連，不需要圓角".into());
    }
    let d = r / half.tan();
    if d > dist2(p_other1, vv) + 1e-9 || d > dist2(p_other2, vv) + 1e-9 {
        return Err(format!("圓角半徑太大：需要每條邊至少 {d:.2} mm 長"));
    }
    let t1 = add2(vv, mul2(u1, d));
    let t2 = add2(vv, mul2(u2, d));
    let c = add2(vv, mul2(norm2(add2(u1, u2)), r / half.sin()));
    let ang1 = ang_of(c, t1);
    let ang2 = ang_of(c, t2);
    let sweep = PI - 2.0 * half;
    let arc = if (mod2pi(ang2 - ang1) - sweep).abs() < 1e-6 {
        SketchEntity::Arc { id: next_id(), c, r, a0: ang1, a1: ang1 + sweep }
    } else {
        SketchEntity::Arc { id: next_id(), c, r, a0: ang2, a1: ang2 + sweep }
    };
    let mut out: Vec<SketchEntity> = ents
        .iter()
        .map(|e| {
            if entity_id(e) == id1 {
                SketchEntity::Line { id: id1.clone(), a: if *at_b1 { *a1 } else { t1 }, b: if *at_b1 { t1 } else { *b1 } }
            } else if entity_id(e) == id2 {
                SketchEntity::Line { id: id2.clone(), a: if *at_b2 { *a2 } else { t2 }, b: if *at_b2 { t2 } else { *b2 } }
            } else {
                e.clone()
            }
        })
        .collect();
    out.push(arc);
    Ok(out)
}

fn point_in_poly_2d(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < ((b[0] - a[0]) * (p[1] - a[1])) / (b[1] - a[1]) + a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 偏移草圖圖元：圓與圓弧同心偏移，相連直線鏈等距偏移。
pub fn offset_entity(
    ents: &[SketchEntity],
    id: &str,
    d: f64,
    side: Vec2,
    next_id: &mut impl FnMut() -> String,
) -> Result<Vec<SketchEntity>, String> {
    if !(d > 0.0) {
        return Err("偏移距離必須大於 0".into());
    }
    let e = ents.iter().find(|x| entity_id(x) == id).ok_or("找不到要偏移的線")?;
    match e {
        SketchEntity::Circle { c, r, .. } => {
            let nr = if dist2(side, *c) < *r { *r - d } else { *r + d };
            if nr <= 1e-6 {
                return Err("偏移距離比半徑還大".into());
            }
            let mut out = ents.to_vec();
            out.push(SketchEntity::Circle { id: next_id(), c: *c, r: nr });
            Ok(out)
        }
        SketchEntity::Arc { c, r, a0, a1, .. } => {
            let nr = if dist2(side, *c) < *r { *r - d } else { *r + d };
            if nr <= 1e-6 {
                return Err("偏移距離比半徑還大".into());
            }
            let mut out = ents.to_vec();
            out.push(SketchEntity::Arc { id: next_id(), c: *c, r: nr, a0: *a0, a1: *a1 });
            Ok(out)
        }
        SketchEntity::Line { a, b, .. } => {
            let lines: Vec<(&str, Vec2, Vec2)> = ents
                .iter()
                .filter_map(|x| match x {
                    SketchEntity::Line { id: lid, a, b } => Some((lid.as_str(), *a, *b)),
                    _ => None,
                })
                .collect();
            let mut used = HashSet::new();
            used.insert(id);
            let mut pts = vec![*a, *b];
            for at_end in [true, false] {
                loop {
                    let end = if at_end { *pts.last().unwrap() } else { pts[0] };
                    let found = lines.iter().find(|(lid, la, lb)| {
                        !used.contains(*lid) && (dist2(*la, end) < 1e-6 || dist2(*lb, end) < 1e-6)
                    });
                    let Some(&(lid, la, lb)) = found else {
                        break;
                    };
                    used.insert(lid);
                    let p = if dist2(la, end) < 1e-6 { lb } else { la };
                    if at_end {
                        pts.push(p);
                        if pts.len() > 3 && dist2(pts[0], *pts.last().unwrap()) < 1e-6 {
                            break;
                        }
                    } else {
                        pts.insert(0, p);
                    }
                }
                if at_end && pts.len() > 3 && dist2(pts[0], *pts.last().unwrap()) < 1e-6 {
                    break;
                }
            }
            let closed = pts.len() > 3 && dist2(pts[0], *pts.last().unwrap()) < 1e-6;
            if closed {
                pts.pop();
            }
            let n = pts.len();
            let sign = if closed {
                let area: f64 = (0..n).map(|i| cross2(pts[i], pts[(i + 1) % n])).sum::<f64>() * 0.5;
                let inside = point_in_poly_2d(side, &pts);
                (if inside { 1.0 } else { -1.0 }) * (if area > 0.0 { 1.0 } else { -1.0 })
            } else {
                let mut bi = 0;
                let mut bd = f64::INFINITY;
                for i in 0..n - 1 {
                    let dd = dist2(side, closest_point_on_seg(side, pts[i], pts[i + 1]));
                    if dd < bd {
                        bd = dd;
                        bi = i;
                    }
                }
                if cross2(sub2(pts[bi + 1], pts[bi]), sub2(side, pts[bi])) > 0.0 { 1.0 } else { -1.0 }
            };
            let seg_count = if closed { n } else { n - 1 };
            let mut offs = Vec::with_capacity(seg_count);
            for i in 0..seg_count {
                let (pa, pb) = (pts[i], pts[(i + 1) % n]);
                let t = norm2(sub2(pb, pa));
                let nl = [-t[1] * sign * d, t[0] * sign * d];
                offs.push((add2(pa, nl), add2(pb, nl)));
            }
            let meet = |s1: (Vec2, Vec2), s2: (Vec2, Vec2)| -> Vec2 {
                let d1 = sub2(s1.1, s1.0);
                let d2 = sub2(s2.1, s2.0);
                let den = cross2(d1, d2);
                if den.abs() < 1e-12 {
                    s1.1
                } else {
                    add2(s1.0, mul2(d1, cross2(sub2(s2.0, s1.0), d2) / den))
                }
            };
            let mut verts = Vec::with_capacity(n);
            for i in 0..seg_count {
                if !closed && i == 0 {
                    verts.push(offs[0].0);
                } else {
                    verts.push(meet(offs[(i + seg_count - 1) % seg_count], offs[i]));
                }
            }
            if !closed {
                verts.push(offs[seg_count - 1].1);
            }
            let mut out = ents.to_vec();
            let lim = if closed { verts.len() } else { verts.len() - 1 };
            for i in 0..lim {
                out.push(SketchEntity::Line {
                    id: next_id(),
                    a: verts[i],
                    b: verts[(i + 1) % verts.len()],
                });
            }
            Ok(out)
        }
        _ => Err("橢圓與雲形線目前無法偏移".into()),
    }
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

/// 沿著相切（平順延續）的相鄰 B-rep 邊擴展（對齊 V16 `chains.ts`）。
pub fn tangent_edge_chain(mesh: &DisplayMesh, start: u32, tol: f32) -> Vec<u32> {
    let n = mesh.edge_ranges.len();
    if start as usize >= n {
        return Vec::new();
    }
    let at = |idx: usize| -> [f32; 3] { [mesh.edges[idx], mesh.edges[idx + 1], mesh.edges[idx + 2]] };
    let sub3 = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let len3 = |a: [f32; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let nrm3 = |a: [f32; 3]| {
        let l = len3(a);
        if l > 1e-9 { [a[0] / l, a[1] / l, a[2] / l] } else { [0.0, 0.0, 0.0] }
    };
    let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

    let ends: Vec<Option<([ [f32; 3]; 2 ], [ [f32; 3]; 2 ])>> = (0..n)
        .map(|i| {
            let r = mesh.edge_ranges[i];
            if r.count < 1 {
                return None;
            }
            let s0 = r.start as usize * 6;
            let s1 = (r.start + r.count - 1) as usize * 6;
            if s1 + 5 >= mesh.edges.len() {
                return None;
            }
            let (a0, a1) = (at(s0), at(s0 + 3));
            let (b0, b1) = (at(s1), at(s1 + 3));
            let mut ta = nrm3(sub3(a1, a0));
            let mut tb = nrm3(sub3(b0, b1));
            if r.count >= 2 && s0 + 11 < mesh.edges.len() && s1 >= 6 {
                let a2 = at(s0 + 9);
                let bm = at(s1 - 6);
                let d2a = nrm3(sub3(a2, a1));
                let d2b = nrm3(sub3(bm, b0));
                ta = nrm3([1.5 * ta[0] - 0.5 * d2a[0], 1.5 * ta[1] - 0.5 * d2a[1], 1.5 * ta[2] - 0.5 * d2a[2]]);
                tb = nrm3([1.5 * tb[0] - 0.5 * d2b[0], 1.5 * tb[1] - 0.5 * d2b[1], 1.5 * tb[2] - 0.5 * d2b[2]]);
            }
            Some(([a0, b1], [ta, tb]))
        })
        .collect();

    let mut out = HashSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    out.insert(start);
    ordered.push(start);
    queue.push_back(start);
    let cos_tol = (4.0f32.to_radians()).cos();

    while let Some(e) = queue.pop_front() {
        let Some((ep, et)) = ends[e as usize] else {
            continue;
        };
        for k in 0..2 {
            for j in 0..n {
                let ju = j as u32;
                if out.contains(&ju) {
                    continue;
                }
                let Some((fp, ft)) = ends[j] else {
                    continue;
                };
                for m in 0..2 {
                    if len3(sub3(ep[k], fp[m])) <= tol && dot3(et[k], ft[m]) < -cos_tol {
                        out.insert(ju);
                        ordered.push(ju);
                        queue.push_back(ju);
                    }
                }
            }
        }
    }
    ordered
}

/// 沿著相切（法向連續）的相鄰 B-rep 面擴展（對齊 V16 `chains.ts`）。
pub fn tangent_face_chain(mesh: &DisplayMesh, start: u32, tol: f32) -> Vec<u32> {
    let nf = mesh.faces.len();
    if start as usize >= nf {
        return Vec::new();
    }
    let q = |v: f32| (v / tol).round() as i64;
    let face_verts: Vec<HashMap<(i64, i64, i64), [f32; 3]>> = mesh
        .faces
        .iter()
        .map(|f| {
            let mut m = HashMap::new();
            for t in f.start..(f.start + f.count) {
                for j in 0..3 {
                    let vi = mesh.indices[t as usize * 3 + j] as usize * 3;
                    let key = (q(mesh.positions[vi]), q(mesh.positions[vi + 1]), q(mesh.positions[vi + 2]));
                    m.insert(key, [mesh.normals[vi], mesh.normals[vi + 1], mesh.normals[vi + 2]]);
                }
            }
            m
        })
        .collect();

    let mut out = HashSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    out.insert(start);
    ordered.push(start);
    queue.push_back(start);

    while let Some(f) = queue.pop_front() {
        let a = &face_verts[f as usize];
        for g in 0..nf {
            let gu = g as u32;
            if out.contains(&gu) {
                continue;
            }
            let mut shared = 0usize;
            let mut smooth = true;
            for (k, na) in a {
                if let Some(nb) = face_verts[g].get(k) {
                    shared += 1;
                    let d = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2];
                    if d < 0.998 {
                        smooth = false;
                        break;
                    }
                }
            }
            if shared >= 2 && smooth {
                out.insert(gu);
                ordered.push(gu);
                queue.push_back(gu);
            }
        }
    }
    ordered
}

/// 排序並去重索引起來給特徵使用。
pub fn sorted_unique_u32(mut vals: Vec<u32>) -> Vec<u32> {
    vals.sort_unstable();
    vals.dedup();
    vals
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
mod tests {
    use super::*;

    #[test]
    fn sketch_rect_loops_and_contours() {
        let mut seq = 0u64;
        let mut mk_id = || new_entity_id(&mut seq);
        let rect = rect_entities([-10.0, -5.0], [10.0, 5.0], &mut mk_id);
        assert_eq!(rect.len(), 4);
        let mut ents = rect;
        ents.push(SketchEntity::Circle { id: mk_id(), c: [0.0, 0.0], r: 2.0 });
        let chains = profile_chains(&ents);
        assert_eq!(chains.len(), 2);
        let encoded = encode_loops(&ents);
        assert_eq!(encoded[0], 2.0);

        let outer = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
        let hole = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        let groups = classify_contours(&[outer, hole]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].holes.len(), 1);
        assert!(signed_area_2d(&groups[0].outer) > 0.0);
        assert!(signed_area_2d(&groups[0].holes[0]) < 0.0);
    }

    #[test]
    fn sketch_trim_extend_fillet_and_offset() {
        let mut seq = 0u64;
        let mut mk_id = || new_entity_id(&mut seq);
        let l1 = SketchEntity::Line { id: mk_id(), a: [0.0, 0.0], b: [10.0, 0.0] };
        let l2 = SketchEntity::Line { id: mk_id(), a: [10.0, 0.0], b: [10.0, 10.0] };
        let filleted = fillet_corner(&[l1, l2], [10.0, 0.0], 2.0, 0.1, &mut mk_id).unwrap();
        assert_eq!(filleted.len(), 3);
        assert!(matches!(filleted[2], SketchEntity::Arc { .. }));

        let base_rect = rect_entities([0.0, 0.0], [10.0, 10.0], &mut mk_id);
        let off = offset_entity(&base_rect, entity_id(&base_rect[0]), 2.0, [5.0, 5.0], &mut mk_id).unwrap();
        assert_eq!(off.len(), 8);

        let la = SketchEntity::Line { id: mk_id(), a: [0.0, 5.0], b: [5.0, 5.0] };
        let la_id = entity_id(&la).to_owned();
        let lb = SketchEntity::Line { id: mk_id(), a: [10.0, 0.0], b: [10.0, 10.0] };
        let ext = extend_entity(&[la, lb], &la_id, [4.9, 5.0]).unwrap();
        if let SketchEntity::Line { b, .. } = &ext[0] {
            assert!((b[0] - 10.0).abs() < 1e-6);
        } else {
            panic!("expected line");
        }
    }

    #[test]
    fn arc_from_three_points_and_tangent_chain() {
        let arc = arc_from_3([10.0, 0.0], [0.0, 10.0], [10.0 * 0.70710678, 10.0 * 0.70710678], "a1".into()).unwrap();
        if let SketchEntity::Arc { c, r, a0, a1, .. } = arc {
            assert!(dist2(c, [0.0, 0.0]) < 1e-5);
            assert!((r - 10.0).abs() < 1e-5);
            assert!((a1 - a0 - PI * 0.5).abs() < 1e-4);
        } else {
            panic!("expected arc");
        }
    }

    #[test]
    fn drag_snap_point_prefers_nearest_endpoint_over_grid() {
        let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
        let ents = vec![
            line("dragged", [0.0, 0.0], [10.0, 0.0]),
            line("other", [20.0, 0.0], [20.0, 10.0]),
        ];
        // 拖 dragged 的端點往 other 的 a 端 [20, 0] 靠：吸到對方端點
        // （該點同時也是格點，點優先於格點）。
        let (p, kind) = snap_drag_point(&ents, "dragged", [19.6, 0.3], 1.0, 5.0);
        assert_eq!(kind, SketchSnapKind::End);
        assert_eq!(p, [20.0, 0.0]);
        // 往 other 的中點 [20, 5] 靠：吸到中點。
        let (p, kind) = snap_drag_point(&ents, "dragged", [20.3, 5.2], 1.0, 5.0);
        assert_eq!(kind, SketchSnapKind::Mid);
        assert_eq!(p, [20.0, 5.0]);
        // 往圓心靠：吸到圓心。
        let ents = vec![
            line("dragged", [0.0, 0.0], [10.0, 0.0]),
            SketchEntity::Circle { id: "c1".into(), c: [30.0, 0.0], r: 5.0 },
        ];
        let (p, kind) = snap_drag_point(&ents, "dragged", [30.4, 0.2], 1.0, 5.0);
        assert_eq!(kind, SketchSnapKind::Center);
        assert_eq!(p, [30.0, 0.0]);
    }

    #[test]
    fn drag_snap_point_falls_back_to_grid_and_ignores_own_entity() {
        let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
        let ents = vec![line("dragged", [0.0, 0.0], [10.0, 0.0])];
        // 最近格點 [10, 0]，距離約 0.22 <= pt_tol * 0.75：吸到格點。
        // [10, 0] 同時是被拖線段自己的端點，但自己已排除，所以種類是 Grid 不是 End。
        let (p, kind) = snap_drag_point(&ents, "dragged", [9.8, 0.1], 1.0, 5.0);
        assert_eq!(kind, SketchSnapKind::Grid);
        assert_eq!(p, [10.0, 0.0]);
        // 離格點太遠（約 2.41 > 0.75）：不吸，自由座標。
        let (p, kind) = snap_drag_point(&ents, "dragged", [12.4, 0.2], 1.0, 5.0);
        assert_eq!(kind, SketchSnapKind::Free);
        assert_eq!(p, [12.4, 0.2]);
        // 拖端點往自己另一端靠、格點關掉：自己排除後無目標，自由座標
        // （不會把線段縮成一點）。
        let (p, kind) = snap_drag_point(&ents, "dragged", [9.6, 0.2], 1.0, 0.0);
        assert_eq!(kind, SketchSnapKind::Free);
        assert_eq!(p, [9.6, 0.2]);
    }

    #[test]
    fn drag_snap_point_skips_origin_and_edge() {
        let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
        // 貼近原點、格點關掉：原點假 End 不吸附，自由座標。
        let ents = vec![line("dragged", [5.0, 5.0], [15.0, 5.0])];
        let (p, kind) = snap_drag_point(&ents, "dragged", [0.3, 0.2], 1.0, 0.0);
        assert_eq!(kind, SketchSnapKind::Free);
        assert_eq!(p, [0.3, 0.2]);
        // 貼在別條線的邊上、離端點／中點都遠：不吸附邊線，自由座標。
        let ents = vec![
            line("dragged", [0.0, 0.0], [1.0, 0.0]),
            line("other", [0.0, 20.0], [100.0, 20.0]),
        ];
        let (p, kind) = snap_drag_point(&ents, "dragged", [20.0, 20.4], 1.0, 0.0);
        assert_eq!(kind, SketchSnapKind::Free);
        assert_eq!(p, [20.0, 20.4]);
    }
}

#[cfg(test)]
mod chain_tests {
    use super::*;

    #[test]
    fn line_chain_follows_connected_lines() {
        let line = |id: &str, a, b| SketchEntity::Line { id: id.into(), a, b };
        let ents = vec![
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("b", [10.0, 10.0], [10.0, 0.0]),
            line("c", [0.0, 0.0], [-5.0, 0.0]),
            line("d", [50.0, 0.0], [60.0, 0.0]),
        ];
        assert_eq!(line_chain(&ents, "a").unwrap(), vec![[-5.0, 0.0], [0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
        assert_eq!(line_chain(&ents, "d").unwrap().len(), 2);
        assert!(line_chain(&ents, "x").is_none());
    }
}
