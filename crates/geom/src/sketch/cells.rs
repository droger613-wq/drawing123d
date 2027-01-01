//! 線條互相切開後圍出的區塊：線的兩端碰到別的線，圍起來的地方就各自成為一塊。
//!
//! 做法：在交點把線切成小段 → 相接的端點併成節點 → 沿每段的兩側各繞一圈。
//! 兩側屬於同一圈的小段（懸空的線、只連到孔的線）沒有分開任何東西，拿掉後再繞一次。

use super::*;

/// 這麼近的兩點視為接在一起（mm）。畫線時吸附的是顯示用的網格，和精確的邊差一點點。
const REACH: f64 = 0.02;
/// 小於這個面積的碎片不算一塊（mm²）。
const MIN_AREA: f64 = 1e-4;
/// 同一圈的線編成 `~圈.順序`；圍出面上原有孔洞的圈是 `~-圈.順序`。
const TAG: char = '~';

/// 一圈首尾相接的線。
type Loop = Vec<SketchEntity>;

/// 一個區塊：外框與裡面挖掉的孔。
#[derive(Clone, Debug)]
pub struct Cell {
    pub outer: Loop,
    pub holes: Vec<Loop>,
    outline: Vec<Vec2>,
    hole_outlines: Vec<Vec<Vec2>>,
}

impl Cell {
    pub fn contains(&self, p: Vec2) -> bool {
        inside(&self.outline, p) && !self.hole_outlines.iter().any(|h| inside(h, p))
    }

    pub fn area(&self) -> f64 {
        signed_area_2d(&self.outline).abs() - self.hole_outlines.iter().map(|h| signed_area_2d(h).abs()).sum::<f64>()
    }

    /// 區塊裡貼著外框的一點。
    pub(super) fn inner_point(&self) -> Vec2 {
        beside(&self.outline)
    }

    /// 給核心擠出用的輪廓；每一圈的線用編號標在一起，不必再猜怎麼相接。
    pub fn profile(&self) -> Vec<SketchEntity> {
        tag(std::iter::once(&self.outer).chain(&self.holes).map(|l| (l, false)))
    }
}

/// 線條切出來的區塊。沒有線被切開、也沒有三條以上的線接在同一點時回 `None`，照原本的封閉輪廓處理。
pub fn split_cells(ents: &[SketchEntity]) -> Option<Vec<Cell>> {
    let mut net = Net::new(ents);
    if !net.divided {
        return None;
    }
    let loops = net.trace();
    let side = net.sides(&loops);
    net.pieces = net.pieces.into_iter().enumerate().filter(|(i, _)| side[2 * i] != side[2 * i + 1]).map(|(_, p)| p).collect();
    let loops = net.trace();
    Some(net.cells(&loops))
}

/// 交給核心算區域的線。沒有線被切開時就是原本的線。
pub fn region_entities(ents: &[SketchEntity]) -> Vec<SketchEntity> {
    split_cells(ents).map_or_else(|| ents.to_vec(), |cells| cell_outlines(ents, &cells))
}

/// 擠出 `p` 所在的那一塊要用的輪廓。
pub fn profile_at(ents: &[SketchEntity], p: Vec2) -> Vec<SketchEntity> {
    let cells = split_cells(ents).unwrap_or_default();
    cells.iter().find(|c| c.contains(p)).map_or_else(|| ents.to_vec(), Cell::profile)
}

/// 全部區塊的外框；巢狀的部分由核心自己相減。
fn cell_outlines(ents: &[SketchEntity], cells: &[Cell]) -> Vec<SketchEntity> {
    let face = outline::outline_loops(ents);
    tag(cells.iter().map(|c| (&c.outer, outline::hollow(c, &face))))
}

fn tag<'a>(loops: impl Iterator<Item = (&'a Loop, bool)>) -> Vec<SketchEntity> {
    loops
        .enumerate()
        .flat_map(|(k, (l, hollow))| {
            let sign = if hollow { "-" } else { "" };
            l.iter().enumerate().map(move |(j, e)| with_id(e, format!("{TAG}{sign}{k}.{j}")))
        })
        .collect()
}

/// 區域落在面上原有的孔洞裡（`region_entities` 標出來的），不算一塊。
pub fn in_hollow(ents: &[SketchEntity], p: Vec2) -> bool {
    let hole = |e: &&SketchEntity| entity_id(e).strip_prefix(TAG).is_some_and(|k| k.starts_with('-'));
    let holes: Vec<SketchEntity> = ents.iter().filter(hole).cloned().collect();
    tagged_chains(&holes).is_some_and(|l| l.iter().any(|c| inside(&outline::chain_points(c), p)))
}

/// 圖元上離 `p` 最近的點。
pub(super) fn nearest_point(e: &SketchEntity, p: Vec2) -> Vec2 {
    let c = Curve::new(e);
    c.at(c.nearest(p))
}

/// 已經標好編號的圖元，依編號分圈；有任何一條沒有編號就回 `None`。
pub(super) fn tagged_chains(ents: &[SketchEntity]) -> Option<Vec<Loop>> {
    let mut out: Vec<(&str, Loop)> = Vec::new();
    for e in ents {
        let (k, _) = entity_id(e).strip_prefix(TAG)?.split_once('.')?;
        match out.last_mut().filter(|(last, _)| *last == k) {
            Some((_, l)) => l.push(e.clone()),
            None => out.push((k, vec![e.clone()])),
        }
    }
    (!out.is_empty()).then(|| out.into_iter().map(|(_, l)| l).collect())
}

pub(super) fn with_id(e: &SketchEntity, new: String) -> SketchEntity {
    let mut e = e.clone();
    match &mut e {
        SketchEntity::Line { id, .. }
        | SketchEntity::Circle { id, .. }
        | SketchEntity::Arc { id, .. }
        | SketchEntity::Ellipse { id, .. }
        | SketchEntity::Spline { id, .. } => *id = new,
    }
    e
}

fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let mut hit = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            hit = !hit;
        }
    }
    hit
}

/// 一條線的參數式，`t` 從 0 到 1；封閉的線繞回來可以超過 1。
struct Curve<'a> {
    e: &'a SketchEntity,
    closed: bool,
    /// 橢圓與雲形線的取樣點；直線與圓弧直接用公式。
    pts: Vec<Vec2>,
}

impl<'a> Curve<'a> {
    fn new(e: &'a SketchEntity) -> Self {
        let pts = match e {
            SketchEntity::Ellipse { .. } | SketchEntity::Spline { .. } => sample_entity(e, 256),
            _ => Vec::new(),
        };
        Self { e, closed: is_closed_entity(e), pts }
    }

    fn arc(&self) -> Option<(Vec2, f64, f64, f64)> {
        match self.e {
            SketchEntity::Circle { c, r, .. } => Some((*c, *r, 0.0, TAU)),
            SketchEntity::Arc { c, r, a0, a1, .. } => Some((*c, *r, *a0, a1 - a0)),
            _ => None,
        }
    }

    fn at(&self, t: f64) -> Vec2 {
        if let SketchEntity::Line { a, b, .. } = self.e {
            return add2(*a, mul2(sub2(*b, *a), t));
        }
        if let Some((c, r, a0, span)) = self.arc() {
            return polar2(c, r, a0 + span * t);
        }
        let n = (self.pts.len() - 1) as f64;
        let x = if self.closed { t.rem_euclid(1.0) } else { t.clamp(0.0, 1.0) } * n;
        let i = (x as usize).min(self.pts.len() - 2);
        add2(self.pts[i], mul2(sub2(self.pts[i + 1], self.pts[i]), x - i as f64))
    }

    /// 線上離 `p` 最近的位置。
    fn nearest(&self, p: Vec2) -> f64 {
        if let SketchEntity::Line { a, b, .. } = self.e {
            return on_segment(*a, *b, p);
        }
        if let Some((c, _, a0, span)) = self.arc() {
            let t = mod2pi(ang_of(c, p) - a0) / span;
            // 落在缺口時，離哪一端近就算哪一端
            return if t <= 1.0 { t } else if t - 1.0 < TAU / span - t { 1.0 } else { 0.0 };
        }
        let n = (self.pts.len() - 1) as f64;
        let mut best = (f64::INFINITY, 0.0);
        for (i, w) in self.pts.windows(2).enumerate() {
            let t = on_segment(w[0], w[1], p);
            let d = dist2(add2(w[0], mul2(sub2(w[1], w[0]), t)), p);
            if d < best.0 {
                best = (d, (i as f64 + t) / n);
            }
        }
        best.1
    }

    fn length(&self) -> f64 {
        match self.e {
            SketchEntity::Line { a, b, .. } => dist2(*a, *b),
            _ => match self.arc() {
                Some((_, r, _, span)) => r * span.abs(),
                None => self.pts.windows(2).map(|w| dist2(w[0], w[1])).sum(),
            },
        }
    }

    /// `t0` 到 `t1` 這一段，兩端放在 `a`、`b`（和同一點的其他線完全一致，核心才接得起來）。
    fn part(&self, [t0, t1]: [f64; 2], a: Vec2, b: Vec2) -> SketchEntity {
        let id = String::new();
        if let SketchEntity::Line { .. } = self.e {
            return SketchEntity::Line { id, a, b };
        }
        if let Some((c, r, a0, span)) = self.arc() {
            let exact = dist2(self.at(t0), a) < 1e-9 && dist2(self.at(t1), b) < 1e-9;
            if !exact && let Some(moved) = arc_from_3(a, b, self.at((t0 + t1) / 2.0), id.clone()) {
                return moved;
            }
            return SketchEntity::Arc { id, c, r, a0: a0 + span * t0, a1: a0 + span * t1 };
        }
        let n = (self.pts.len() - 1) as f64;
        let mut pts = vec![a];
        // 每三個取樣點留一個；太靠近兩端的不要，曲線才不會打結
        let (lo, hi) = ((t0 * n + 1.0) as usize, (t1 * n - 1.0) as usize);
        pts.extend((lo..=hi).filter(|i| i % 3 == 0).map(|i| self.at(i as f64 / n)));
        pts.push(b);
        SketchEntity::Spline { id, pts, closed: false }
    }
}

fn on_segment(a: Vec2, b: Vec2, p: Vec2) -> f64 {
    let d = sub2(b, a);
    (dot2(sub2(p, a), d) / dot2(d, d).max(1e-18)).clamp(0.0, 1.0)
}

/// 兩個節點之間的一小段。
struct Piece {
    e: SketchEntity,
    ends: [usize; 2],
    /// 從 `ends[0]` 走到 `ends[1]` 的取樣點。
    pts: Vec<Vec2>,
}

/// 切好的線網。第 `i` 段順著走是 `2i`，倒著走是 `2i + 1`。
struct Net {
    nodes: Vec<Vec2>,
    pieces: Vec<Piece>,
    /// 沒被切開、也沒碰到任何線的封閉圖元（單獨的圓）。
    alone: Vec<SketchEntity>,
    divided: bool,
}

impl Net {
    fn new(ents: &[SketchEntity]) -> Self {
        let curves: Vec<Curve> = ents.iter().map(Curve::new).filter(|c| c.length() > REACH).collect();
        let mut net = Self { nodes: Vec::new(), pieces: Vec::new(), alone: Vec::new(), divided: false };
        for (i, c) in curves.iter().enumerate() {
            let cuts = cuts_of(&curves, i);
            net.divided |= !cuts.is_empty();
            net.add(c, cuts);
        }
        let mut degree = vec![0; net.nodes.len()];
        for p in &net.pieces {
            p.ends.iter().for_each(|&n| degree[n] += 1);
        }
        net.divided |= degree.iter().any(|d| *d > 2);
        net
    }

    fn node(&mut self, p: Vec2) -> usize {
        self.nodes.iter().position(|q| dist2(*q, p) <= REACH).unwrap_or_else(|| {
            self.nodes.push(p);
            self.nodes.len() - 1
        })
    }

    /// 依切點把一條線分段放進來。
    fn add(&mut self, c: &Curve, mut cuts: Vec<f64>) {
        if c.closed {
            if cuts.is_empty() {
                return self.alone.push(c.e.clone());
            }
            if cuts.len() == 1 {
                cuts.push((cuts[0] + 0.5).rem_euclid(1.0));
            }
            cuts.sort_by(f64::total_cmp);
            cuts.push(cuts[0] + 1.0);
        } else {
            cuts.extend([0.0, 1.0]);
            if cuts.len() == 2 && dist2(c.at(0.0), c.at(1.0)) <= REACH {
                cuts.push(0.5); // 首尾碰在一起的雲形線
            }
            cuts.sort_by(f64::total_cmp);
        }
        for w in cuts.windows(2) {
            let ends = [w[0], w[1]].map(|t| self.node(c.at(t)));
            if ends[0] == ends[1] {
                continue;
            }
            let [a, b] = ends.map(|n| self.nodes[n]);
            let mid = c.at((w[0] + w[1]) / 2.0);
            // 沿著別的線再畫一次：同一段只留一條
            let same = |p: &Piece| (p.ends == ends || p.ends == [ends[1], ends[0]]) && gap(&p.pts, mid) <= REACH;
            if self.pieces.iter().any(same) {
                continue;
            }
            let e = c.part([w[0], w[1]], a, b);
            let pts = sample_entity(&e, 256);
            self.pieces.push(Piece { e, ends, pts });
        }
    }

    fn ends(&self, h: usize) -> [usize; 2] {
        let [a, b] = self.pieces[h / 2].ends;
        if h % 2 == 0 { [a, b] } else { [b, a] }
    }

    fn points(&self, h: usize) -> Vec<Vec2> {
        let mut p = self.pieces[h / 2].pts.clone();
        if h % 2 == 1 {
            p.reverse();
        }
        p
    }

    /// 每一段沿左側繞成一圈，直到全部走過。
    fn trace(&self) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for h in 0..self.pieces.len() * 2 {
            out[self.ends(h)[0]].push(h);
        }
        for hs in &mut out {
            // 相切的線在節點上方向相同，取離節點一樣遠的點來比
            let reach = hs.iter().map(|h| polyline_length(&self.pieces[h / 2].pts)).fold(f64::INFINITY, f64::min) * 0.02;
            let mut by: Vec<(f64, usize)> = hs
                .iter()
                .map(|&h| {
                    let p = self.points(h);
                    (ang_of(p[0], along(&p, reach)), h)
                })
                .collect();
            by.sort_by(|a, b| a.0.total_cmp(&b.0));
            *hs = by.into_iter().map(|(_, h)| h).collect();
        }
        let mut used = vec![false; self.pieces.len() * 2];
        let mut loops = Vec::new();
        for start in 0..used.len() {
            let (mut h, mut l) = (start, Vec::new());
            while !used[h] {
                used[h] = true;
                l.push(h);
                let around = &out[self.ends(h)[1]];
                let back = around.iter().position(|&o| o == h ^ 1).unwrap_or(0);
                h = around[(back + around.len() - 1) % around.len()];
            }
            if !l.is_empty() {
                loops.push(l);
            }
        }
        loops
    }

    /// 每個方向屬於哪一圈。
    fn sides(&self, loops: &[Vec<usize>]) -> Vec<usize> {
        let mut side = vec![0; self.pieces.len() * 2];
        for (k, l) in loops.iter().enumerate() {
            l.iter().for_each(|&h| side[h] = k);
        }
        side
    }

    /// 一圈經過同一點兩次時拆成兩圈（兩塊只在一個角相碰）。
    fn simple(&self, l: &[usize]) -> Vec<Vec<usize>> {
        let (mut out, mut path): (Vec<Vec<usize>>, Vec<usize>) = (Vec::new(), Vec::new());
        for &h in l {
            path.push(h);
            let to = self.ends(h)[1];
            if let Some(i) = path.iter().position(|&x| self.ends(x)[0] == to) {
                out.push(path.split_off(i));
            }
        }
        out
    }

    fn outline(&self, l: &[usize]) -> Vec<Vec2> {
        l.iter()
            .flat_map(|&h| {
                let mut p = self.points(h);
                p.pop();
                p
            })
            .collect()
    }

    /// 逆時針的圈是區塊，順時針的圈是一組線的外圍，挖進包住它的那一塊。
    fn cells(&self, loops: &[Vec<usize>]) -> Vec<Cell> {
        let entities = |l: &[usize]| -> Loop { l.iter().map(|h| self.pieces[h / 2].e.clone()).collect() };
        let (mut cells, mut rims): (Vec<Cell>, Vec<(Loop, Vec<Vec2>)>) = (Vec::new(), Vec::new());
        for l in loops.iter().flat_map(|l| self.simple(l)) {
            let outline = self.outline(&l);
            let area = signed_area_2d(&outline);
            if area > MIN_AREA {
                cells.push(Cell { outer: entities(&l), holes: Vec::new(), outline, hole_outlines: Vec::new() });
            } else if area < -MIN_AREA {
                rims.push((entities(&l), outline));
            }
        }
        for e in &self.alone {
            let mut outline = sample_entity(e, 128);
            outline.pop();
            if signed_area_2d(&outline) < 0.0 {
                outline.reverse();
            }
            cells.push(Cell { outer: vec![e.clone()], holes: Vec::new(), outline: outline.clone(), hole_outlines: Vec::new() });
            outline.reverse();
            rims.push((vec![e.clone()], outline));
        }
        for (l, outline) in rims {
            let p = beside(&outline);
            let host = cells
                .iter_mut()
                .filter(|c| inside(&c.outline, p))
                .min_by(|a, b| signed_area_2d(&a.outline).total_cmp(&signed_area_2d(&b.outline)));
            if let Some(c) = host {
                c.holes.push(l);
                c.hole_outlines.push(outline);
            }
        }
        cells
    }
}

/// 第 `i` 條線上要切開的位置（不含開放線自己的兩端）。
fn cuts_of(curves: &[Curve], i: usize) -> Vec<f64> {
    let c = &curves[i];
    let mut ts: Vec<f64> = Vec::new();
    for (j, o) in curves.iter().enumerate() {
        if i == j {
            continue;
        }
        let touching = entity_ends(o.e).into_iter().map(|p| c.nearest(p)).zip(entity_ends(o.e)).filter(|(t, p)| dist2(c.at(*t), *p) <= REACH).map(|(t, _)| t);
        ts.extend(touching.chain(intersect_entities(c.e, o.e).into_iter().map(|p| c.nearest(p))));
    }
    let ends = entity_ends(c.e);
    ts.retain(|t| !ends.iter().any(|p| dist2(c.at(*t), *p) <= REACH));
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|a, b| dist2(c.at(*a), c.at(*b)) <= REACH);
    if c.closed && ts.len() > 1 && dist2(c.at(ts[0]), c.at(ts[ts.len() - 1])) <= REACH {
        ts.pop();
    }
    ts
}

fn polyline_length(pts: &[Vec2]) -> f64 {
    pts.windows(2).map(|w| dist2(w[0], w[1])).sum()
}

/// 沿折線走 `s` 遠的點。
fn along(pts: &[Vec2], mut s: f64) -> Vec2 {
    for w in pts.windows(2) {
        let d = dist2(w[0], w[1]);
        if s <= d {
            return add2(w[0], mul2(sub2(w[1], w[0]), s / d.max(1e-18)));
        }
        s -= d;
    }
    pts[pts.len() - 1]
}

/// 點到折線的距離。
fn gap(pts: &[Vec2], p: Vec2) -> f64 {
    pts.windows(2)
        .map(|w| dist2(add2(w[0], mul2(sub2(w[1], w[0]), on_segment(w[0], w[1], p))), p))
        .fold(f64::INFINITY, f64::min)
}

/// 貼著一圈左側、不在線上的一點。
fn beside(outline: &[Vec2]) -> Vec2 {
    let n = outline.len();
    let (mut a, mut b) = (outline[0], outline[1 % n]);
    for i in 0..n {
        let (p, q) = (outline[i], outline[(i + 1) % n]);
        if dist2(p, q) > dist2(a, b) {
            (a, b) = (p, q);
        }
    }
    let d = norm2(sub2(b, a));
    let off = (dist2(a, b) * 1e-3).min(1e-3);
    add2(mul2(add2(a, b), 0.5), [-d[1] * off, d[0] * off])
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
