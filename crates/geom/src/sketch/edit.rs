//! 草圖編輯：修剪、延伸、倒圓角與偏移。

use super::*;

pub(super) fn on_arc(c: Vec2, a0: f64, a1: f64, p: Vec2) -> bool {
    mod2pi(ang_of(c, p) - a0) <= (a1 - a0) + 1e-9
}

pub(super) fn line_circle(a: Vec2, b: Vec2, c: Vec2, r: f64) -> Vec<Vec2> {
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

pub(super) fn circle_circle(c1: Vec2, r1: f64, c2: Vec2, r2: f64) -> Vec<Vec2> {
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

pub(super) fn point_in_poly_2d(p: Vec2, poly: &[Vec2]) -> bool {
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
