//! 建築元件：牆、樓板、樓梯、屋頂、門窗。只存參數，形狀由參數算出來，改參數就重算。

pub mod components;
mod opening;
mod roof;
mod stairs;
mod trace;
mod wall;

pub use components::{
    COMPONENTS, ComponentCategory, ComponentDef, ComponentKind, ComponentPart, component,
    component_index, component_parts,
};
pub use opening::{Opening, OpeningKind, OpeningPart, Spot};
pub use roof::{Roof, RoofKind};
pub use stairs::{StairShape, Stairs};
pub use trace::{WallSpec, walls_from_lines};
pub use wall::{Cut, Wall, WallAlign};

use crate::{Geom, Operand, ProfileRef, SketchEntity, Vec2};
use glam::DMat4;
use serde::{Deserialize, Serialize};

/// 牆和樓板最薄、最矮的尺寸（mm）。
const MIN_SIZE: f64 = 1.0;

/// 由參數決定形狀的實體。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Build {
    Wall(Wall),
    Slab(Slab),
    Stairs(Stairs),
    Roof(Roof),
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
        Ok(Geom::Extrude { profile, dist: if self.top { -self.t } else { self.t }, draft: 0.0 })
    }

    /// 樓板平面面積（mm²）；依 `point` 所在封閉區域扣除內孔。
    pub fn area(&self) -> f64 {
        if let Some(cells) = crate::sketch::cells::split_cells(&self.entities) {
            return cells.iter().find(|c| c.contains(self.point)).map_or(0.0, |c| c.area().max(0.0));
        }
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
    }

    /// 樓板體積（mm³）。
    pub fn volume(&self) -> f64 {
        if self.t > 0.0 { self.area() * self.t } else { 0.0 }
    }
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
