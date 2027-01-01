//! 貼在實體面上的草圖：面的輪廓放進草圖當邊界，畫的線兩端碰到它就把面分成幾塊。

use super::cells::{Cell, split_cells, with_id};
use super::*;
use crate::DisplayMesh;
use glam::{DMat4, DVec3};

/// 輪廓的線用這個開頭編號，和使用者畫的線分開。
const PREFIX: &str = "face:";
/// 線的端點離輪廓這麼近就算接在上面（mm）。
const REACH: f64 = 0.02;

pub fn is_outline(e: &SketchEntity) -> bool {
    entity_id(e).starts_with(PREFIX)
}

/// 換成輪廓專用的編號。
pub fn as_outline(ents: Vec<SketchEntity>) -> Vec<SketchEntity> {
    ents.iter().enumerate().map(|(i, e)| with_id(e, format!("{PREFIX}{i}"))).collect()
}

fn count(ents: &[SketchEntity]) -> usize {
    split_cells(ents).map_or_else(|| profile_chains(ents).len(), |c| c.len())
}

/// 畫的線有沒有把面分成更多塊。只是畫在面上的圖形（沒有碰到邊）不算。
pub fn divides(drawn: &[SketchEntity], outline: &[SketchEntity]) -> bool {
    let both: Vec<SketchEntity> = outline.iter().chain(drawn).cloned().collect();
    split_cells(&both).is_some_and(|c| c.len() > count(drawn) + count(outline))
}

/// 區塊落在面原本的孔裡：只是輪廓圍出來的空洞，不是面的一部分。
pub(super) fn hollow(cell: &Cell, outline: &[Vec<Vec2>]) -> bool {
    !outline.is_empty() && !crate::import2d::in_face(outline, cell.inner_point())
}

pub(super) fn outline_loops(ents: &[SketchEntity]) -> Vec<Vec<Vec2>> {
    let edge: Vec<SketchEntity> = ents.iter().filter(|e| is_outline(e)).cloned().collect();
    profile_chains(&edge).iter().map(|c| chain_points(c)).collect()
}

/// 一圈線依序走過的點。
pub fn chain_points(chain: &[SketchEntity]) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::new();
    for (i, e) in chain.iter().enumerate() {
        let mut p = sample_entity(e, 128);
        let flip = match (out.last(), chain.get(i + 1)) {
            (Some(last), _) => dist2(p[p.len() - 1], *last) < dist2(p[0], *last),
            (None, Some(next)) => entity_ends(next).iter().any(|q| dist2(p[0], *q) < 1e-4),
            _ => false,
        };
        if flip {
            p.reverse();
        }
        p.pop();
        out.extend(p);
    }
    out
}

/// 面的輪廓變了：換成新的輪廓，原本接在輪廓上的線跟著接到新的邊上。
pub fn reattach(ents: &[SketchEntity], fresh: &[SketchEntity]) -> Vec<SketchEntity> {
    let (old, drawn): (Vec<&SketchEntity>, Vec<&SketchEntity>) = ents.iter().partition(|e| is_outline(e));
    // 邊的數目與種類都沒變時逐條對應；否則接到最近的邊
    let paired = old.len() == fresh.len() && old.iter().zip(fresh).all(|(a, b)| std::mem::discriminant(*a) == std::mem::discriminant(b));
    let moved = |p: Vec2| -> Vec2 {
        for (k, e) in old.iter().enumerate() {
            let same = paired.then(|| &fresh[k]);
            if let Some(i) = entity_ends(e).iter().position(|q| dist2(*q, p) <= REACH) {
                return same.and_then(|n| entity_ends(n).get(i).copied()).unwrap_or_else(|| nearest_on(fresh, p));
            }
        }
        for (k, e) in old.iter().enumerate() {
            if dist2(nearest_on(std::slice::from_ref(*e), p), p) <= REACH {
                return nearest_on(if paired { &fresh[k..=k] } else { fresh }, p);
            }
        }
        p
    };
    let drawn = drawn.into_iter().map(|e| with_ends(e, &moved));
    drawn.chain(fresh.iter().cloned()).collect()
}

fn with_ends(e: &SketchEntity, moved: &impl Fn(Vec2) -> Vec2) -> SketchEntity {
    let mut out = e.clone();
    let ends = entity_ends(e);
    let [from, to] = ends.as_slice() else { return out };
    let (a, b) = (moved(*from), moved(*to));
    if a == *from && b == *to {
        return out;
    }
    match &mut out {
        SketchEntity::Line { a: p, b: q, .. } => (*p, *q) = (a, b),
        SketchEntity::Arc { id, c, r, a0, a1 } => {
            if let Some(arc) = arc_from_3(a, b, polar2(*c, *r, (*a0 + *a1) / 2.0), id.clone()) {
                return arc;
            }
        }
        SketchEntity::Spline { pts, .. } => {
            let n = pts.len();
            (pts[0], pts[n - 1]) = (a, b);
        }
        _ => {}
    }
    out
}

/// 圖元上離 `p` 最近的點。
fn nearest_on(ents: &[SketchEntity], p: Vec2) -> Vec2 {
    ents.iter().map(|e| cells::nearest_point(e, p)).min_by(|a, b| dist2(*a, p).total_cmp(&dist2(*b, p))).unwrap_or(p)
}

/// 在網格裡找草圖平面所在的那個平面。`to_sketch` 是實體局部座標到草圖的矩陣。
/// 回傳面的編號，以及草圖要沿自己的 Z 移動多少才貼在面上。
pub fn find_face(mesh: &DisplayMesh, to_sketch: &[f64; 16], last: u32, around: Option<[f64; 4]>) -> Option<(u32, f64)> {
    const FLAT: f64 = 1e-3;
    let to_sketch = DMat4::from_cols_array(to_sketch);
    let mut best: Option<((bool, i64, bool), u32, f64)> = None;
    for (i, range) in mesh.faces.iter().enumerate() {
        let corners: Vec<DVec3> = mesh.indices[range.start as usize * 3..(range.start + range.count) as usize * 3]
            .iter()
            .map(|&k| {
                let p = &mesh.positions[k as usize * 3..][..3];
                to_sketch.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])))
            })
            .collect();
        let Some(z) = corners.first().map(|p| p[2]) else { continue };
        let up: f64 = corners.chunks_exact(3).map(|t| signed_area_2d(&[[t[0][0], t[0][1]], [t[1][0], t[1][1]], [t[2][0], t[2][1]]])).sum();
        // 草圖平面由單精度的點選位置算出，面越大容許的誤差越大
        let flat = FLAT + corners.iter().fold(0.0, |m: f64, p| m.max(p[0].abs()).max(p[1].abs())) * 1e-6;
        if up <= 1e-9 || corners.iter().any(|p| (p[2] - z).abs() > flat) {
            continue; // 不是平的，或背對草圖
        }
        let overlaps = around.is_none_or(|b| {
            let span = |k: usize| corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
            let ((x0, x1), (y0, y1)) = (span(0), span(1));
            x0 < b[2] && x1 > b[0] && y0 < b[3] && y1 > b[1]
        });
        // 同一個平面上的優先，再來是離得近的，最後才看編號
        let key = (!overlaps, (z.abs() / FLAT).round() as i64, i as u32 != last);
        if best.as_ref().is_none_or(|(k, ..)| key < *k) {
            best = Some((key, i as u32, z));
        }
    }
    best.filter(|(k, ..)| !k.0).map(|(_, i, z)| (i, if z.abs() <= FLAT { 0.0 } else { z }))
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
