//! 建築元件：牆、樓板、樓梯、屋頂、門窗。只存參數，形狀由參數算出來，改參數就重算。

pub mod components;
mod opening;
mod roof;
mod roof_poly;
mod stairs;
mod stairs_rail;
mod trace;
mod wall;

pub use components::{
    COMPONENTS, ComponentCategory, ComponentDef, ComponentKind, ComponentPart, component,
    component_index, component_parts,
};
pub use opening::{Opening, OpeningKind, OpeningPart, Spot};
pub use roof::{Roof, RoofKind};
pub use stairs::{RailSide, StairShape, Stairs};
pub use trace::{WallSpec, walls_from_lines};
pub use wall::{Cut, Wall, WallAlign};

use crate::{BoolOp, Geom, Operand, ProfileRef, SketchEntity, Vec2};
use glam::{DMat4, DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// 牆和樓板最薄、最矮的尺寸（mm）。
const MIN_SIZE: f64 = 1.0;
/// 樓板開孔刀具上下各多出的高度（mm），避免與樓板頂底面重合。
const SLAB_CUT_OVER: f64 = 10.0;

/// 由參數決定形狀的實體。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Build {
    Wall(Wall),
    Slab(Slab),
    Stairs(Stairs),
    Roof(Roof),
}

/// 樓板上的一個開口（樓板自己的 XY 座標）；由樓梯算出來，不直接改。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlabCut {
    pub points: Vec<Vec2>,
}

/// 樓板：封閉區域加厚度。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slab {
    pub entities: Vec<SketchEntity>,
    /// 區域裡的一點。
    pub point: Vec2,
    pub t: f64,
    /// 畫的線是樓板頂面（往下長）；否則是底面。
    pub top: bool,
    /// 上方樓梯切出的開口；由樓梯算出來，不直接改。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<SlabCut>,
}

impl Build {
    pub fn geom(&self) -> Result<Geom, String> {
        match self {
            Self::Wall(w) => w.geom(),
            Self::Slab(s) => s.geom(),
            Self::Stairs(s) => s.geom(),
            Self::Roof(r) => r.geom(),
        }
    }
}

impl Slab {
    fn geom(&self) -> Result<Geom, String> {
        size_ok(self.t)?;
        if self.entities.is_empty() {
            return Err("樓板要有封閉的範圍".into());
        }
        let profile = ProfileRef { entities: self.entities.clone(), point: self.point };
        let body = Geom::Extrude { profile, dist: if self.top { -self.t } else { self.t }, draft: 0.0 };
        if self.cuts.is_empty() {
            return Ok(body);
        }
        let z_lo = if self.top { -self.t } else { 0.0 };
        let mut groups = vec![vec![operand(body, DMat4::IDENTITY)]];
        for cut in &self.cuts {
            let Some(op) = cut_operand(&cut.points, z_lo - SLAB_CUT_OVER, self.t + 2.0 * SLAB_CUT_OVER) else {
                continue;
            };
            groups.push(vec![op]);
        }
        if groups.len() == 1 {
            return Ok(groups.pop().unwrap().pop().unwrap().geom);
        }
        Ok(Geom::Bool { op: BoolOp::Cut, groups })
    }

    /// 樓板外框（逆時針，樓板自己的 XY 座標）。
    pub fn outer_loop(&self) -> Option<Vec<Vec2>> {
        let mut outer = if let Some(cells) = crate::sketch::cells::split_cells(&self.entities) {
            let cell = cells.iter().find(|c| c.contains(self.point))?;
            crate::sketch::outline::chain_points(&cell.outer)
        } else {
            let loops: Vec<Vec<Vec2>> = crate::sketch::profile_chains(&self.entities)
                .iter()
                .map(|c| crate::sketch::outline::chain_points(c))
                .collect();
            let groups = crate::sketch::classify_contours(&loops);
            let inside = |g: &&crate::sketch::ContourGroup| {
                crate::sketch::point_in_poly_2d(self.point, &g.outer)
                    && !g.holes.iter().any(|h| crate::sketch::point_in_poly_2d(self.point, h))
            };
            groups.iter().find(inside)?.outer.clone()
        };
        if outer.len() < 3 {
            return None;
        }
        if crate::sketch::signed_area_2d(&outer) < 0.0 {
            outer.reverse();
        }
        Some(outer)
    }

    /// 樓板平面面積（mm²）；依 `point` 所在封閉區域扣除內孔與樓梯開口。
    pub fn area(&self) -> f64 {
        let gross = if let Some(cells) = crate::sketch::cells::split_cells(&self.entities) {
            cells.iter().find(|c| c.contains(self.point)).map_or(0.0, |c| c.area().max(0.0))
        } else {
            let loops: Vec<Vec<Vec2>> = crate::sketch::profile_chains(&self.entities)
                .iter()
                .map(|c| crate::sketch::outline::chain_points(c))
                .collect();
            let groups = crate::sketch::classify_contours(&loops);
            let inside = |g: &&crate::sketch::ContourGroup| {
                crate::sketch::point_in_poly_2d(self.point, &g.outer)
                    && !g.holes.iter().any(|h| crate::sketch::point_in_poly_2d(self.point, h))
            };
            groups.iter().find(inside).map_or(0.0, |g| {
                let holes: f64 = g.holes.iter().map(|h| crate::sketch::signed_area_2d(h).abs()).sum();
                (crate::sketch::signed_area_2d(&g.outer).abs() - holes).max(0.0)
            })
        };
        // shortcut: subtracts cut polygon areas clamped at 0.0; revisit if overlapping or overhanging stair cuts need boolean polygon clipping
        let cuts: f64 = self.cuts.iter().map(|c| crate::sketch::signed_area_2d(&c.points).abs()).sum();
        (gross - cuts).max(0.0)
    }

    /// 樓板體積（mm³）。
    pub fn volume(&self) -> f64 {
        if self.t > 0.0 { self.area() * self.t } else { 0.0 }
    }
}

fn cut_operand(raw: &[Vec2], z_lo: f64, height: f64) -> Option<Operand> {
    if raw.len() < 3 {
        return None;
    }
    let mut pts = raw.to_vec();
    if crate::sketch::signed_area_2d(&pts) < 0.0 {
        pts.reverse();
    }
    let point = interior_point(&pts)?;
    let profile = ProfileRef { entities: closed_lines("sc", &pts), point };
    let geom = Geom::Extrude { profile, dist: height, draft: 0.0 };
    Some(operand(geom, DMat4::from_translation(DVec3::Z * z_lo)))
}

/// 找出簡單逆時針多邊形內部的一點（優先取凸耳重心，避免凹多邊形幾何中心落在外面）。
pub(super) fn interior_point(pts: &[Vec2]) -> Option<Vec2> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let p = |i: usize| DVec2::from_array(pts[i % n]);
    let in_tri = |a: DVec2, b: DVec2, c: DVec2, q: DVec2| {
        let s1 = (b - a).perp_dot(q - a);
        let s2 = (c - b).perp_dot(q - b);
        let s3 = (a - c).perp_dot(q - c);
        s1 >= -1e-9 && s2 >= -1e-9 && s3 >= -1e-9
    };
    for i in 0..n {
        let (a, b, c) = (p(i), p(i + 1), p(i + 2));
        if (b - a).perp_dot(c - b) <= 1e-6 {
            continue;
        }
        let empty = (0..n).filter(|&k| k != i && k != (i + 1) % n && k != (i + 2) % n).all(|k| !in_tri(a, b, c, p(k)));
        if empty {
            return Some(((a + b + c) / 3.0).to_array());
        }
    }
    let avg = (0..n).fold(DVec2::ZERO, |acc, i| acc + p(i)) / n as f64;
    let avg = avg.to_array();
    crate::sketch::point_in_poly_2d(avg, pts).then_some(avg)
}

fn size_ok(v: f64) -> Result<(), String> {
    if v.is_finite() && v >= MIN_SIZE { Ok(()) } else { Err("建築元件的尺寸至少要 1 mm".into()) }
}

fn operand(geom: Geom, m: DMat4) -> Operand {
    Operand { geom, m: m.to_cols_array() }
}

/// 頂點依序連成封閉的線。
fn closed_lines(tag: &str, pts: &[Vec2]) -> Vec<SketchEntity> {
    let line = |(i, a): (usize, &Vec2)| SketchEntity::Line { id: format!("{tag}{i}"), a: *a, b: pts[(i + 1) % pts.len()] };
    pts.iter().enumerate().map(line).collect()
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
