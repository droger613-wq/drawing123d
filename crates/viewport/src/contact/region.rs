//! 兩個貼著的平面重疊的區域。

use super::{Contact, TOUCH};
use glam::{DVec2, DVec3};
use std::collections::HashMap;

/// 判斷點在不在三角形內的寬容度（mm）。
const EDGE: f64 = 1e-3;
/// 兩個端點差在這以內算同一點。
const SAME: f64 = 5e-3;
/// 折線轉角比這小的當成曲線的一段，不是角點（弧度，約 35°）。
const CURVE: f64 = 0.61;
/// 重疊比這小就只是邊碰到邊（mm²）。
const MIN_AREA: f64 = 0.01;

/// 一個平面：法向朝外。
pub(super) struct Flat {
    pub(super) point: DVec3,
    pub(super) normal: DVec3,
    tris: Vec<[DVec3; 3]>,
}

type Segment = [DVec2; 2];

/// 平面上的二維座標。
struct Frame {
    origin: DVec3,
    u: DVec3,
    v: DVec3,
}

impl Frame {
    fn new(origin: DVec3, normal: DVec3) -> Self {
        let (u, v) = normal.any_orthonormal_pair();
        Self { origin, u, v }
    }

    fn flat(&self, p: DVec3) -> DVec2 {
        DVec2::new((p - self.origin).dot(self.u), (p - self.origin).dot(self.v))
    }

    fn world(&self, p: DVec2) -> DVec3 {
        self.origin + self.u * p.x + self.v * p.y
    }

    /// 攤平的三角形，一律逆時針。
    fn tris(&self, tris: &[[DVec3; 3]]) -> Vec<[DVec2; 3]> {
        tris.iter()
            .map(|t| t.map(|p| self.flat(p)))
            .filter_map(|[a, b, c]| {
                let turn = (b - a).perp_dot(c - a);
                (turn.abs() > 1e-9).then_some(if turn > 0.0 { [a, b, c] } else { [a, c, b] })
            })
            .collect()
    }
}

impl Flat {
    pub(super) fn new(tris: &[[DVec3; 3]]) -> Option<Self> {
        let sum: DVec3 = tris.iter().map(|[a, b, c]| (*b - *a).cross(*c - *a)).sum();
        Some(Self { point: tris.first()?[0], normal: sum.try_normalize()?, tris: tris.to_vec() })
    }

    /// 線段落在這個面裡的部分，線段要在面的平面上。
    pub(super) fn clip(&self, a: DVec3, b: DVec3) -> Vec<[DVec3; 2]> {
        let f = Frame::new(self.point, self.normal);
        let shift = self.normal * (a - self.point).dot(self.normal);
        inside([f.flat(a), f.flat(b)], &f.tris(&self.tris)).into_iter().map(|s| s.map(|p| f.world(p) + shift)).collect()
    }
}

/// 兩個面相對貼著時重疊的區域；只碰到一條邊不算。
pub(super) fn overlap(a: &Flat, b: &Flat) -> Option<Contact> {
    let gap = (b.point - a.point).dot(a.normal);
    if a.normal.dot(b.normal) > -0.99999 || gap.abs() > TOUCH {
        return None;
    }
    let f = Frame::new(a.point + a.normal * (gap * 0.5), a.normal);
    let (ta, tb) = (f.tris(&a.tris), f.tris(&b.tris));
    let (area, center) = common_area(&ta, &tb)?;
    if area < MIN_AREA {
        return None;
    }
    let mut segs: Vec<Segment> = Vec::new();
    let sides = boundary(&ta).into_iter().flat_map(|s| inside(s, &tb));
    for s in sides.chain(boundary(&tb).into_iter().flat_map(|s| inside(s, &ta))) {
        if !segs.iter().any(|o| same(*o, s)) {
            segs.push(s);
        }
    }
    join_straight(&mut segs);
    let (corners, mids) = marks(&segs);
    let world = |p: &DVec2| f.world(*p).as_vec3();
    Some(Contact {
        center: world(&center),
        axis: a.normal.as_vec3(),
        line: false,
        corners: corners.iter().map(world).collect(),
        mids: mids.iter().map(world).collect(),
        edges: segs.iter().map(|[a, b]| [world(a), world(b)]).collect(),
    })
}

/// 重疊的（面積, 重心）。
fn common_area(a: &[[DVec2; 3]], b: &[[DVec2; 3]]) -> Option<(f64, DVec2)> {
    let bounds = |t: &[DVec2; 3]| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
    let boxes: Vec<_> = b.iter().map(bounds).collect();
    let (mut area, mut sum) = (0.0, DVec2::ZERO);
    for ta in a {
        let (lo, hi) = bounds(ta);
        for (tb, _) in b.iter().zip(&boxes).filter(|(_, (l, h))| lo.cmple(*h).all() && l.cmple(hi).all()) {
            let poly = cut(ta, tb);
            for i in 2..poly.len() {
                let (p, q, r) = (poly[0], poly[i - 1], poly[i]);
                let s = (q - p).perp_dot(r - p) * 0.5;
                area += s;
                sum += (p + q + r) / 3.0 * s;
            }
        }
    }
    (area > 0.0).then(|| (area, sum / area))
}

/// 兩個三角形的交集多邊形。
fn cut(a: &[DVec2; 3], b: &[DVec2; 3]) -> Vec<DVec2> {
    let mut poly = a.to_vec();
    for i in 0..3 {
        let (s, e) = (b[i], b[(i + 1) % 3]);
        let side = |p: DVec2| (e - s).perp_dot(p - s);
        let old = std::mem::take(&mut poly);
        for (k, &p) in old.iter().enumerate() {
            let q = old[(k + 1) % old.len()];
            let (dp, dq) = (side(p), side(q));
            if dp >= 0.0 {
                poly.push(p);
            }
            if (dp > 0.0 && dq < 0.0) || (dp < 0.0 && dq > 0.0) {
                poly.push(p.lerp(q, dp / (dp - dq)));
            }
        }
    }
    poly
}

/// 只屬於一個三角形的邊，也就是面的外框與孔的邊。
fn boundary(tris: &[[DVec2; 3]]) -> Vec<Segment> {
    let key = |p: DVec2| ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64);
    let mut seen: HashMap<_, (usize, Segment)> = HashMap::new();
    let mut order = Vec::new();
    for t in tris {
        for i in 0..3 {
            let s = [t[i], t[(i + 1) % 3]];
            let (a, b) = (key(s[0]), key(s[1]));
            let k = if a <= b { (a, b) } else { (b, a) };
            seen.entry(k).and_modify(|e| e.0 += 1).or_insert_with(|| {
                order.push(k);
                (1, s)
            });
        }
    }
    order.iter().filter_map(|k| seen.get(k)).filter(|e| e.0 == 1).map(|e| e.1).collect()
}

/// 線段落在這些三角形裡的部分，相連的併成一段。
fn inside([a, b]: Segment, tris: &[[DVec2; 3]]) -> Vec<Segment> {
    let len = (b - a).length();
    if len < SAME {
        return Vec::new();
    }
    let mut spans: Vec<(f64, f64)> = tris.iter().filter_map(|t| span(a, b, t)).collect();
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for s in spans {
        match out.last_mut() {
            Some(last) if (s.0 - last.1) * len <= SAME => last.1 = last.1.max(s.1),
            _ => out.push(s),
        }
    }
    out.into_iter().filter(|s| (s.1 - s.0) * len > SAME * 2.0).map(|s| [a.lerp(b, s.0), a.lerp(b, s.1)]).collect()
}

/// 線段在三角形裡的比例範圍。
fn span(a: DVec2, b: DVec2, t: &[DVec2; 3]) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for i in 0..3 {
        let side = (t[(i + 1) % 3] - t[i]).normalize_or_zero();
        let (da, db) = (side.perp_dot(a - t[i]) + EDGE, side.perp_dot(b - t[i]) + EDGE);
        if da < 0.0 && db < 0.0 {
            return None;
        } else if da < 0.0 {
            lo = lo.max(da / (da - db));
        } else if db < 0.0 {
            hi = hi.min(da / (da - db));
        }
    }
    (lo < hi).then_some((lo, hi))
}

fn close(a: DVec2, b: DVec2) -> bool {
    (a - b).length() <= SAME
}

fn same(a: Segment, b: Segment) -> bool {
    (close(a[0], b[0]) && close(a[1], b[1])) || (close(a[0], b[1]) && close(a[1], b[0]))
}

/// 兩段共用的端點：（a 的另一頭, 共用點, b 的另一頭）。
fn joint(a: Segment, b: Segment) -> Option<[DVec2; 3]> {
    [(0, 0), (0, 1), (1, 0), (1, 1)].into_iter().find(|(i, j)| close(a[*i], b[*j])).map(|(i, j)| [a[1 - i], a[i], b[1 - j]])
}

fn turn([p, q, r]: [DVec2; 3]) -> f64 {
    (q - p).angle_to(r - q).abs()
}

/// 接成一直線的線段併成一段。
fn join_straight(segs: &mut Vec<Segment>) {
    let mut i = 0;
    while i < segs.len() {
        let next = (i + 1..segs.len()).find_map(|j| Some((j, joint(segs[i], segs[j]).filter(|k| turn(*k) < 5e-3)?)));
        match next {
            Some((j, [p, _, r])) => {
                segs[i] = [p, r];
                segs.swap_remove(j);
            }
            None => i += 1,
        }
    }
}

/// 輪廓的（角點, 直線邊的中點）；曲線切成的小段不算。
fn marks(segs: &[Segment]) -> (Vec<DVec2>, Vec<DVec2>) {
    let smooth = |i: usize, p: DVec2| {
        let mut others = segs.iter().enumerate().filter(|(j, _)| *j != i);
        others.any(|(_, s)| joint(segs[i], *s).is_some_and(|k| close(k[1], p) && turn(k) < CURVE))
    };
    let (mut corners, mut mids): (Vec<DVec2>, Vec<DVec2>) = (Vec::new(), Vec::new());
    for (i, [a, b]) in segs.iter().enumerate() {
        let ends = [*a, *b].map(|p| !smooth(i, p));
        for (p, _) in [*a, *b].into_iter().zip(ends).filter(|(_, e)| *e) {
            if !corners.iter().any(|q| close(*q, p)) {
                corners.push(p);
            }
        }
        if ends == [true, true] {
            mids.push((*a + *b) * 0.5);
        }
    }
    (corners, mids)
}
