//! 把草圖的線變成牆：首尾相接的連成一面，三條以上交會時直的先接、其餘頂到牆面為止。

use super::{Wall, WallAlign};
use crate::SketchEntity;
use crate::sketch::{entity_id, is_closed_entity, sample_entity};
use glam::DVec2;

/// 端點在這個距離內算接在一起。
const TOUCH: f64 = 1e-3;
/// 弧線切成的段數（整圈）。
const ARC_SEGS: usize = 48;

/// 新牆的尺寸。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallSpec {
    pub t: f64,
    pub h: f64,
    pub align: WallAlign,
}

impl Default for WallSpec {
    fn default() -> Self {
        Self { t: 150.0, h: 3000.0, align: WallAlign::Center }
    }
}

/// 一條線與它兩端的節點。
struct Edge {
    pts: Vec<DVec2>,
    ends: [usize; 2],
}

impl Edge {
    /// 從 `node` 離開的方向。
    fn leaving(&self, node: usize) -> DVec2 {
        let p = &self.pts;
        let d = if self.ends[0] == node { p[1] - p[0] } else { p[p.len() - 2] - p[p.len() - 1] };
        d.normalize_or_zero()
    }

    fn other(&self, node: usize) -> usize {
        if self.ends[0] == node { self.ends[1] } else { self.ends[0] }
    }
}

struct Net {
    edges: Vec<Edge>,
    /// 每個節點上接在一起的兩條線。
    joined: Vec<Option<[usize; 2]>>,
}

impl Net {
    fn new(lines: Vec<Vec<DVec2>>) -> Self {
        let mut nodes: Vec<DVec2> = Vec::new();
        let mut node = |p: DVec2| {
            nodes.iter().position(|q| q.distance(p) < TOUCH).unwrap_or_else(|| {
                nodes.push(p);
                nodes.len() - 1
            })
        };
        let edges: Vec<Edge> = lines
            .into_iter()
            .map(|pts| Edge { ends: [node(pts[0]), node(pts[pts.len() - 1])], pts })
            .filter(|e| e.ends[0] != e.ends[1])
            .collect();
        let joined = (0..nodes.len()).map(|n| straightest(&edges, n)).collect();
        Self { edges, joined }
    }

    fn next(&self, edge: usize, node: usize) -> Option<usize> {
        let [a, b] = self.joined[node]?;
        if a == edge { Some(b) } else if b == edge { Some(a) } else { None }
    }

    /// 從 `edge` 的 `node` 端往另一端走到底；走過的線記在 `used`。
    fn walk(&self, mut edge: usize, mut node: usize, used: &mut [bool]) -> (Vec<DVec2>, bool) {
        let mut seen = vec![node];
        let mut out: Vec<DVec2> = Vec::new();
        loop {
            used[edge] = true;
            let e = &self.edges[edge];
            let mut pts = e.pts.clone();
            if e.ends[0] != node {
                pts.reverse();
            }
            out.extend(pts.into_iter().skip(usize::from(!out.is_empty())));
            node = e.other(node);
            let next = self.next(edge, node).filter(|n| !used[*n]);
            if node == seen[0] {
                out.pop();
                return (out, true);
            }
            // 走回同一個點就停，牆不會和自己交叉
            match next.filter(|_| !seen.contains(&node)) {
                Some(n) => edge = n,
                None => return (out, false),
            }
            seen.push(node);
        }
    }

    fn chains(&self) -> Vec<(Vec<DVec2>, bool)> {
        let mut used = vec![false; self.edges.len()];
        let mut out = Vec::new();
        // 先從盡頭開始走，剩下的都是圈
        for ends_only in [true, false] {
            for i in 0..self.edges.len() {
                for node in self.edges[i].ends {
                    if !used[i] && (!ends_only || self.next(i, node).is_none()) {
                        out.push(self.walk(i, node, &mut used));
                    }
                }
            }
        }
        out
    }
}

/// 節點上最接近一直線的兩條。
fn straightest(edges: &[Edge], node: usize) -> Option<[usize; 2]> {
    let here: Vec<usize> = (0..edges.len()).filter(|&i| edges[i].ends.contains(&node)).collect();
    let pairs = here.iter().enumerate().flat_map(|(k, &a)| here[k + 1..].iter().map(move |&b| [a, b]));
    let turn = |p: &[usize; 2]| edges[p[0]].leaving(node).dot(edges[p[1]].leaving(node));
    // 幾乎重疊的兩條線不接
    pairs.min_by(|a, b| turn(a).total_cmp(&turn(b))).filter(|p| turn(p) < 0.99)
}

/// 去掉重複的點和直線中間的點，門窗才能跨過去。
fn tidy(pts: Vec<DVec2>, closed: bool) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = Vec::new();
    for p in pts {
        if out.last().is_none_or(|q| q.distance(p) > TOUCH) {
            out.push(p);
        }
    }
    let mut i = 0;
    while i < out.len() && out.len() > 2 {
        let n = out.len();
        let inner = closed || (i > 0 && i + 1 < n);
        let (a, b) = (out[i] - out[(i + n - 1) % n], out[(i + 1) % n] - out[i]);
        if inner && a.dot(b) > 0.0 && a.perp_dot(b).abs() < 1e-9 * a.length() * b.length() {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

/// 一端垂直頂到別面牆的線時，縮到那面牆的表面。
fn butt_ends(walls: &mut [Wall]) {
    let all = walls.to_vec();
    for (i, w) in walls.iter_mut().enumerate().filter(|(_, w)| !w.closed) {
        let segs = all[i].segs();
        let (first, last) = (segs[0], segs[segs.len() - 1]);
        let n = w.path.len();
        for (at, out, len) in [(0, -first.dir, first.len), (n - 1, last.dir, last.len)] {
            let end = DVec2::from_array(w.path[at]);
            let hits = all.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, o)| o.segs().into_iter().map(move |s| (o, s)));
            let back = hits
                .filter(|(_, s)| {
                    let d = end - s.from;
                    let along = d.dot(s.dir);
                    d.dot(s.normal()).abs() < TOUCH && along > -TOUCH && along < s.len + TOUCH && s.dir.dot(out).abs() < 0.02
                })
                .map(|(o, s)| {
                    let (right, left) = o.sides();
                    if s.normal().dot(out) < 0.0 { left } else { -right }
                })
                .fold(0.0, f64::max);
            if back > 0.0 && len > back + 1.0 {
                w.path[at] = (end - out * back).to_array();
            }
        }
    }
}

/// `only` 是要用的圖元 id，空的是全部。
pub fn walls_from_lines(ents: &[SketchEntity], only: &[String], spec: WallSpec) -> Result<Vec<Wall>, String> {
    let wanted = |e: &&SketchEntity| only.is_empty() || only.iter().any(|id| id == entity_id(e));
    let (mut chains, mut open) = (Vec::new(), Vec::new());
    for e in ents.iter().filter(wanted) {
        let mut pts: Vec<DVec2> = sample_entity(e, ARC_SEGS).into_iter().map(DVec2::from_array).collect();
        if pts.len() < 2 {
            continue;
        }
        if is_closed_entity(e) {
            if pts[0].distance(pts[pts.len() - 1]) < TOUCH {
                pts.pop();
            }
            chains.push((pts, true));
        } else {
            open.push(pts);
        }
    }
    chains.extend(Net::new(open).chains());
    let wall = |(pts, closed): (Vec<DVec2>, bool)| Wall {
        path: tidy(pts, closed).into_iter().map(|p| p.to_array()).collect(),
        closed,
        t: spec.t,
        h: spec.h,
        align: spec.align,
        cuts: Vec::new(),
    };
    let mut walls: Vec<Wall> = chains.into_iter().map(wall).filter(|w| w.path.len() > 1).collect();
    if walls.is_empty() {
        return Err("沒有可以做成牆的線".into());
    }
    butt_ends(&mut walls);
    walls.iter().try_for_each(|w| w.geom().map(drop))?;
    Ok(walls)
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
