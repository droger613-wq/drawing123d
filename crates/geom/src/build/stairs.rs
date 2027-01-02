//! 樓梯：直的、轉一次彎的和折返的。原點在第一階前緣的中央，往 +Y 走上去。

use super::{closed_lines, operand, size_ok};
use crate::{BoolOp, Geom, Operand, PrimKind, ProfileRef, Vec2};
use glam::{DMat4, DVec3, DVec4};
use serde::{Deserialize, Serialize};

const MAX_STEPS: usize = 200;
/// 折返樓梯兩段之間的空隙。
pub(super) const GAP: f64 = 100.0;
/// 沒指定階數時，一階大約的高度。
const RISER: f64 = 175.0;
/// 預設扶手高度（mm）。
const DEFAULT_RAIL_H: f64 = 900.0;

fn default_rail_h() -> f64 {
    DEFAULT_RAIL_H
}

fn is_default_rail_h(v: &f64) -> bool {
    (*v - DEFAULT_RAIL_H).abs() < 1e-9
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RailSide {
    #[default]
    None,
    Left,
    Right,
    Both,
}

impl RailSide {
    pub fn is_none(&self) -> bool {
        *self == Self::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StairShape {
    #[default]
    Straight,
    /// 走到一半經平台左轉。
    Left,
    Right,
    /// 經平台折返，第二段在左邊。
    BackLeft,
    BackRight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stairs {
    pub w: f64,
    /// 從這一層到上一層的高度。
    pub h: f64,
    /// 要踏上幾次才到上一層；最後一次踏上的是上一層的地板。
    pub steps: usize,
    /// 一階的深度。
    pub going: f64,
    /// 梯板的厚度。
    pub t: f64,
    #[serde(default)]
    pub shape: StairShape,
    #[serde(default, skip_serializing_if = "RailSide::is_none")]
    pub rail: RailSide,
    #[serde(default = "default_rail_h", skip_serializing_if = "is_default_rail_h")]
    pub rail_h: f64,
}

/// 一段樓梯：從 `from` 往 `dir` 走 `treads` 階，起點高 `z`。
struct Flight {
    from: DVec3,
    dir: DVec3,
    treads: usize,
}

impl Stairs {
    pub fn new(h: f64) -> Self {
        Self {
            w: 1000.0,
            h,
            steps: Self::steps_for(h),
            going: 270.0,
            t: 150.0,
            shape: StairShape::Straight,
            rail: RailSide::None,
            rail_h: DEFAULT_RAIL_H,
        }
    }

    pub fn steps_for(h: f64) -> usize {
        ((h / RISER).round() as usize).clamp(2, MAX_STEPS)
    }

    /// 一階的高度。
    pub fn riser(&self) -> f64 {
        self.h / self.steps.max(1) as f64
    }

    fn check(&self) -> Result<(), String> {
        [self.w, self.h, self.going, self.t].into_iter().try_for_each(size_ok)?;
        let least = if self.shape == StairShape::Straight { 2 } else { 4 };
        if !(least..=MAX_STEPS).contains(&self.steps) {
            return Err("樓梯的階數要在 2～200，轉彎的至少要 4 階".into());
        }
        if !self.rail.is_none() && !(self.rail_h.is_finite() && (200.0..=2000.0).contains(&self.rail_h)) {
            return Err("扶手高度要在 200～2000 mm".into());
        }
        Ok(())
    }

    /// 各段樓梯，和平台的中心與大小（直的沒有平台）。平台的頂面也算一階。
    fn layout(&self) -> (Vec<Flight>, Option<(DVec3, [f64; 2])>) {
        let up = DVec3::Y;
        let flight = |from, dir, treads| Flight { from, dir, treads };
        if self.shape == StairShape::Straight {
            return (vec![flight(DVec3::ZERO, up, self.steps - 1)], None);
        }
        let first = (self.steps - 1) / 2;
        let rest = self.steps - 2 - first;
        let (y, z) = (first as f64 * self.going, (first + 1) as f64 * self.riser());
        let side = if matches!(self.shape, StairShape::Left | StairShape::BackLeft) { -1.0 } else { 1.0 };
        let (from, dir, at, size) = if matches!(self.shape, StairShape::Left | StairShape::Right) {
            let middle = DVec3::new(0.0, y + self.w / 2.0, z);
            (middle + DVec3::X * side * self.w / 2.0, DVec3::X * side, middle, [self.w, self.w])
        } else {
            let across = self.w + GAP;
            let middle = DVec3::new(side * across / 2.0, y + self.w / 2.0, z);
            (DVec3::new(side * across, y, z), -up, middle, [self.w + across, self.w])
        };
        (vec![flight(DVec3::ZERO, up, first), flight(from, dir, rest)], Some((at, size)))
    }

    /// 斜的梯板在垂直方向的厚度。
    fn waist(&self) -> f64 {
        self.t * self.riser().hypot(self.going) / self.going
    }

    /// 一段的側面輪廓：X 是走的方向，Y 是高度；底面是斜的，碰到地板就切平。
    fn side(&self, f: &Flight) -> Vec<Vec2> {
        let (r, g, n, z) = (self.riser(), self.going, f.treads, f.from.z);
        let end = n as f64 * g;
        let under = |x: f64| z + r / g * x - self.waist();
        let mut out: Vec<Vec2> = (0..n)
            .flat_map(|i| {
                let (x, top) = (i as f64 * g, z + (i + 1) as f64 * r);
                [[x, top], [x + g, top]]
            })
            .collect();
        let floor = (-under(0.0)).max(0.0) * g / r;
        if floor < end - 1e-6 {
            out.push([end, under(end)]);
            if floor > 1e-6 {
                out.push([floor, 0.0]);
            }
        } else {
            out.push([end, 0.0]);
        }
        out.push([0.0, under(0.0).max(0.0)]);
        out
    }

    fn flight(&self, f: &Flight) -> Operand {
        let pts = self.side(f);
        // 第一階裡的一點
        let point = [self.going / 2.0, f.from.z + self.riser() * 0.9];
        let profile = ProfileRef { entities: closed_lines("s", &pts), point };
        let across = f.dir.cross(DVec3::Z);
        let corner = DVec3::new(f.from.x, f.from.y, 0.0) - across * (self.w / 2.0);
        let m = DMat4::from_cols(f.dir.extend(0.0), DVec4::Z, across.extend(0.0), corner.extend(1.0));
        operand(Geom::Extrude { profile, dist: self.w, draft: 0.0 }, m)
    }

    pub(super) fn geom(&self) -> Result<Geom, String> {
        self.check()?;
        let (flights, landing) = self.layout();
        let mut parts: Vec<Operand> = flights.iter().map(|f| self.flight(f)).collect();
        if let Some((at, [w, d])) = landing {
            // 平台比下面那段的最後一階高一階，要厚到兩段都接得上
            let t = (self.t + self.riser()).min(at.z);
            let params = [("w", w), ("d", d), ("h", t)].map(|(k, v)| (k.to_owned(), v)).into();
            parts.push(operand(Geom::Prim { kind: PrimKind::Box, params }, DMat4::from_translation(at - DVec3::Z * t)));
        }
        if !self.rail.is_none() {
            parts.extend(super::stairs_rail::railing_parts(self));
        }
        Ok(Geom::Bool { op: BoolOp::Union, groups: parts.into_iter().map(|p| vec![p]).collect() })
    }

    /// 樓梯在上方樓板應開出的水平輪廓（樓梯自己的 XY 座標，逆時針）。
    pub fn opening_polygon(&self) -> Vec<Vec2> {
        let hw = self.w / 2.0;
        match self.shape {
            StairShape::Straight => {
                let len = (self.steps.saturating_sub(1)) as f64 * self.going;
                vec![[-hw, 0.0], [hw, 0.0], [hw, len], [-hw, len]]
            }
            StairShape::Left | StairShape::Right => {
                let first = (self.steps.saturating_sub(1)) / 2;
                let rest = self.steps.saturating_sub(2).saturating_sub(first);
                let y = first as f64 * self.going;
                let len1 = rest as f64 * self.going;
                if self.shape == StairShape::Left {
                    vec![[-hw, 0.0], [hw, 0.0], [hw, y + self.w], [-hw - len1, y + self.w], [-hw - len1, y], [-hw, y]]
                } else {
                    vec![[-hw, 0.0], [hw, 0.0], [hw, y], [hw + len1, y], [hw + len1, y + self.w], [-hw, y + self.w]]
                }
            }
            StairShape::BackLeft | StairShape::BackRight => {
                let (min, max) = self.footprint();
                vec![[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]]
            }
        }
    }

    /// 平面上佔的範圍：(最小, 最大)。
    pub fn footprint(&self) -> (Vec2, Vec2) {
        let (flights, landing) = self.layout();
        let half = |f: &Flight| f.dir.cross(DVec3::Z).abs() * (self.w / 2.0);
        let mut pts: Vec<DVec3> = flights
            .iter()
            .flat_map(|f| {
                let to = f.from + f.dir * (f.treads as f64 * self.going);
                [f.from - half(f), f.from + half(f), to - half(f), to + half(f)]
            })
            .collect();
        if let Some((at, [w, d])) = landing {
            let size = DVec3::new(w / 2.0, d / 2.0, 0.0);
            pts.extend([at - size, at + size]);
        }
        let (min, max) = pts.iter().fold((pts[0], pts[0]), |(a, b), p| (a.min(*p), b.max(*p)));
        ([min.x, min.y], [max.x, max.y])
    }

    /// 樓梯踏面與平台的水平面積總和（mm²）。
    pub fn area(&self) -> f64 {
        if self.check().is_err() {
            return 0.0;
        }
        let (flights, landing) = self.layout();
        let steps: f64 = flights.iter().map(|f| f.treads as f64 * self.going * self.w).sum();
        steps + landing.map_or(0.0, |(_, [w, d])| w * d)
    }

    /// 樓梯體積（mm³）。
    pub fn volume(&self) -> f64 {
        if self.check().is_err() {
            return 0.0;
        }
        // shortcut: reports stair structural body volume excluding handrails
        let (flights, landing) = self.layout();
        let flights_v: f64 = flights.iter().map(|f| crate::sketch::signed_area_2d(&self.side(f)).abs() * self.w).sum();
        let land_v = landing.map_or(0.0, |(at, [w, d])| w * d * (self.t + self.riser()).min(at.z));
        flights_v + land_v
    }
}

#[cfg(test)]
#[path = "stairs_tests.rs"]
mod tests;
