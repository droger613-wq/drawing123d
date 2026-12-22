//! 分段結果接成首尾相連的草圖圖元，並量測取樣點的誤差。
//!
//! 改寫自 SurfaceCraft（版本 e8293d0）的 `crates/sketch/src/chains/build.rs`，
//! 來源與授權見 `section_fit/mod.rs`。

use super::primitive::{junction, tangent_point, unit, Prim, P2};
use super::segment::{Piece, Samples};
use super::SectionFit;
use geom::sketch::{arc_center, dist2, dot2, sub2};
use geom::SketchEntity;

pub(super) fn build(sm: &Samples, pieces: &[Piece], tol: f64, next_id: &mut impl FnMut() -> String) -> Option<SectionFit> {
    let mut entities = Vec::with_capacity(pieces.len());
    let mut errors = Errors::default();
    if let (true, [p]) = (sm.closed, pieces) {
        let Prim::Circle { c, r } = p.fit.prim else { return None };
        entities.push(SketchEntity::Circle { id: next_id(), c, r });
        errors.add(sm, p, &p.fit.prim);
        return errors.finish(entities);
    }
    let points = junction_points(sm, pieces, tol)?;
    for (k, p) in pieces.iter().enumerate() {
        let (a, b) = (points[k], points[(k + 1) % points.len()]);
        if dist2(a, b) < 1e-9 {
            continue;
        }
        let (entity, prim) = match p.fit.prim {
            Prim::Line { .. } => {
                let prim = Prim::Line { o: a, d: unit(sub2(b, a))? };
                (SketchEntity::Line { id: next_id(), a, b }, prim)
            }
            Prim::Circle { c, .. } => {
                // 本專案的圓弧一律逆時針
                let (start, end) = if p.fit.sweep >= 0.0 { (a, b) } else { (b, a) };
                let c = equidistant_center(c, start, end)?;
                (arc_center(c, start, end, next_id())?, Prim::Circle { c, r: dist2(c, start) })
            }
        };
        errors.add(sm, p, &prim);
        entities.push(entity);
    }
    errors.finish(entities)
}

/// 圓心移到兩端點的中垂線上，讓兩端點都落在同一半徑，否則圓弧接不上鄰段。
fn equidistant_center(c: P2, a: P2, b: P2) -> Option<P2> {
    let chord = unit(sub2(b, a))?;
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let along = dot2(sub2(c, mid), chord);
    Some([c[0] - along * chord[0], c[1] - along * chord[1]])
}

/// 相鄰兩段的接點；開口折線另外含頭尾兩個端點。
fn junction_points(sm: &Samples, pieces: &[Piece], tol: f64) -> Option<Vec<P2>> {
    let n = pieces.len();
    let limit = (10.0 * tol).max(1.0);
    let mut points: Vec<P2> = Vec::with_capacity(n + 1);
    for (k, cur) in pieces.iter().enumerate() {
        let p0 = sm.at(cur.s);
        points.push(if k == 0 && !sm.closed {
            cur.fit.prim.project(p0)
        } else {
            let prev = &pieces[(k + n - 1) % n].fit.prim;
            tangent_point(prev, &cur.fit.prim, tol)
                .filter(|t| dist2(*t, p0) <= limit)
                .unwrap_or_else(|| junction(prev, &cur.fit.prim, p0, limit))
        });
    }
    if !sm.closed {
        let last = pieces.last()?;
        points.push(last.fit.prim.project(sm.at(last.s + last.len)));
    }
    Some(points)
}

/// 取樣點到所屬圖元的誤差累計。
#[derive(Default)]
struct Errors {
    sum: f64,
    max: f64,
    count: usize,
}

impl Errors {
    fn add(&mut self, sm: &Samples, p: &Piece, prim: &Prim) {
        for q in sm.pts(p.s, p.len) {
            let d = prim.dist(q);
            self.sum += d * d;
            self.max = self.max.max(d);
            self.count += 1;
        }
    }

    fn finish(self, entities: Vec<SketchEntity>) -> Option<SectionFit> {
        let rms = (self.sum / self.count.max(1) as f64).sqrt();
        (!entities.is_empty() && rms.is_finite() && self.max.is_finite()).then_some(SectionFit { entities, rms, max: self.max })
    }
}
