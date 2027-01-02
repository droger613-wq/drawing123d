//! 屋頂：山牆（兩面斜）、四面斜和單面斜。原點在牆頂的中央，`w`、`d` 是牆外緣的寬和深，屋脊沿著 X。

use super::{Wall, closed_lines, operand, size_ok};
use crate::{BoolOp, Geom, Operand, ProfileRef, Transform, Vec2};
use glam::{DMat4, DQuat, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};

/// 刀具比本體多出的長度，避免面重合。
pub(super) const OVER: f64 = 10.0;
/// 四面斜的屋頂在板底外緣留的平邊。
pub(super) const RIM: f64 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoofKind {
    #[default]
    Gable,
    Hip,
    /// 往 -Y 那一邊斜下去。
    Shed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    /// 存檔叫 `form`：外層的 `Build` 已經用 `kind` 表示「這是屋頂」。
    #[serde(rename = "form")]
    pub kind: RoofKind,
    pub w: f64,
    pub d: f64,
    /// 斜度（度）。
    pub angle: f64,
    /// 超出牆外的屋簷。
    pub over: f64,
    /// 屋頂板的厚度。
    pub t: f64,
    /// 屋頂下面補到牆頂的山牆有多厚；0 是不做。
    pub gable: f64,
    /// 蓋在哪一面牆上；有值時牆變動屋頂跟著更新。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// 非長方形房屋的外牆輪廓（屋頂自己的 XY 座標，逆時針）；空陣列表示長方形 `w × d`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<Vec2>,
}

impl Roof {
    pub fn new(w: f64, d: f64) -> Self {
        Self {
            kind: RoofKind::Gable,
            w,
            d,
            angle: 30.0,
            over: 500.0,
            t: 150.0,
            gable: 150.0,
            host: None,
            outline: Vec::new(),
        }
    }

    /// 蓋在牆上的屋頂和它在牆的座標裡的位置；非長方形的封閉牆會保留外牆輪廓。
    pub fn over_wall(wall: &Wall) -> Option<(Self, Transform)> {
        let x = wall.segs().into_iter().max_by(|a, b| a.len.total_cmp(&b.len))?.dir;
        let pts = wall.outer_points()?;
        let on = |f: fn(f64, f64) -> f64, axis: DVec2| pts.iter().map(|p| p.dot(axis)).reduce(f).unwrap_or(0.0);
        let y = x.perp();
        let (a, b) = (DVec2::new(on(f64::min, x), on(f64::min, y)), DVec2::new(on(f64::max, x), on(f64::max, y)));
        let (size, c) = (b - a, (a + b) / 2.0);
        // 屋脊沿著長的那一邊
        let (w, d, along) = if size.x >= size.y { (size.x, size.y, x) } else { (size.y, size.x, y) };
        let across = along.perp();
        let at = x * c.x + y * c.y;
        let q = DQuat::from_rotation_z(along.to_angle());
        let t = Transform { p: [at.x, at.y, wall.h], q: q.to_array(), s: [1.0; 3] };
        let mut outline = Vec::new();
        if let Some(outer) = wall.outer_loop() {
            let mut local: Vec<Vec2> = outer.iter().map(|p| [(p - at).dot(along), (p - at).dot(across)]).collect();
            if crate::sketch::signed_area_2d(&local) < 0.0 {
                local.reverse();
            }
            if !super::roof_poly::is_rect(&local, w, d) {
                outline = local;
            }
        }
        Some((Self { gable: wall.t, outline, ..Self::new(w, d) }, t))
    }

    fn check(&self) -> Result<(), String> {
        [self.w, self.d, self.t].into_iter().try_for_each(size_ok)?;
        if !(1.0..=75.0).contains(&self.angle) {
            return Err("屋頂的斜度要在 1～75 度".into());
        }
        let half = self.w.min(self.d) / 2.0;
        if !(0.0..=1e5).contains(&self.over) || !(0.0..half).contains(&self.gable) {
            return Err("屋簷或山牆的尺寸不適合這個屋頂".into());
        }
        if !self.outline.is_empty() {
            let bad_len = self.outline.len() < 3;
            let non_finite = self.outline.iter().flatten().any(|v| !v.is_finite());
            let tiny = crate::sketch::signed_area_2d(&self.outline).abs() <= 1.0;
            if bad_len || non_finite || tiny || super::wall::crosses(&[self.outline.clone()]) {
                return Err("屋簷或山牆的尺寸不適合這個屋頂".into());
            }
        }
        Ok(())
    }

    pub(super) fn slope(&self) -> f64 {
        self.angle.to_radians().tan()
    }

    /// 屋頂板在垂直方向的厚度。
    pub(super) fn rise(&self) -> f64 {
        self.t / self.angle.to_radians().cos()
    }

    /// 屋頂最高點離牆頂多高。
    pub fn top(&self) -> f64 {
        let run = match self.kind {
            RoofKind::Shed => self.d + self.over,
            RoofKind::Gable => self.d / 2.0,
            RoofKind::Hip => self.w.min(self.d) / 2.0,
        };
        run * self.slope() + self.rise()
    }

    /// 含屋簷外擴的水平輪廓（屋頂自己的 XY 座標，逆時針）。
    pub fn overhang_outline(&self) -> Vec<Vec2> {
        if !self.outline.is_empty() {
            return super::roof_poly::overhang_poly(&self.outline, self.over);
        }
        let (hw, hd) = (self.w / 2.0 + self.over, self.d / 2.0 + self.over);
        vec![[-hw, -hd], [hw, -hd], [hw, hd], [-hw, hd]]
    }

    /// 斜面屋頂總面積（mm²）。
    pub fn area(&self) -> f64 {
        if self.check().is_err() {
            return 0.0;
        }
        let plan = if !self.outline.is_empty() {
            crate::sketch::signed_area_2d(&self.overhang_outline()).abs()
        } else {
            (self.w + 2.0 * self.over) * (self.d + 2.0 * self.over)
        };
        plan / self.angle.to_radians().cos()
    }

    /// 屋頂板體積（mm³）。
    pub fn volume(&self) -> f64 {
        if self.check().is_err() {
            return 0.0;
        }
        // shortcut: uses sloped roof board area * thickness (excludes gable infill and 1 mm hip rim), revisit if masonry gable volume is requested
        self.area() * self.t
    }

    pub(super) fn geom(&self) -> Result<Geom, String> {
        self.check()?;
        if !self.outline.is_empty() {
            return super::roof_poly::poly_geom(self);
        }
        if self.kind == RoofKind::Hip {
            return Ok(self.hip());
        }
        let long = self.w + 2.0 * self.over;
        let mut parts = vec![prism(&self.board(), long, -long / 2.0)];
        if self.gable > 0.0 {
            let end = self.under();
            parts.extend([-self.w / 2.0, self.w / 2.0 - self.gable].map(|x| prism(&end, self.gable, x)));
            if self.kind == RoofKind::Shed {
                parts.push(prism(&self.back(), self.w, -self.w / 2.0));
            }
        }
        Ok(Geom::Bool { op: BoolOp::Union, groups: parts.into_iter().map(|p| vec![p]).collect() })
    }

    /// 屋頂板的斷面：X 是深度方向，Y 是高度；板底通過牆頂外緣。
    pub(super) fn board(&self) -> Vec<Vec2> {
        let (s, v, o, half) = (self.slope(), self.rise(), self.over, self.d / 2.0);
        if self.kind == RoofKind::Shed {
            let (low, high) = (-o * s, (self.d + o) * s);
            return vec![[-half - o, low], [half + o, high], [half + o, high + v], [-half - o, low + v]];
        }
        let (e, peak) = (-o * s, half * s);
        vec![[-half - o, e], [0.0, peak], [half + o, e], [half + o, e + v], [0.0, peak + v], [-half - o, e + v]]
    }

    /// 山牆的斷面：牆頂到屋頂板，往板裡多伸一點才接得牢。
    pub(super) fn under(&self) -> Vec<Vec2> {
        let (s, half, into) = (self.slope(), self.d / 2.0, self.rise() / 2.0);
        match self.kind {
            RoofKind::Shed => vec![[-half, 0.0], [half, 0.0], [half, self.d * s + into], [-half, into]],
            _ => vec![[-half, 0.0], [half, 0.0], [half, into], [0.0, half * s + into], [-half, into]],
        }
    }

    /// 單斜屋頂高的那一面牆。
    fn back(&self) -> Vec<Vec2> {
        let (s, half, into) = (self.slope(), self.d / 2.0, self.rise() / 2.0);
        let x = half - self.gable;
        vec![[x, 0.0], [half, 0.0], [half, self.d * s + into], [x, (self.d - self.gable) * s + into]]
    }

    /// 四面斜：兩個方向的人字形取交集，再挖掉裡面。
    pub(super) fn hip(&self) -> Geom {
        let (s, v, o) = (self.slope(), self.rise(), self.over);
        let low = -o * s;
        let outer = |size: f64| {
            // 外緣多 1 mm，板底才不會正好削到邊上
            let x = size / 2.0 + o + RIM;
            let (edge, peak) = (low + v - RIM * s, (x - RIM) * s + low + v);
            vec![[-x, low], [x, low], [x, edge], [0.0, peak], [-x, edge]]
        };
        let inner = |size: f64| {
            let x = size / 2.0 + o + OVER / s;
            vec![[-x, low - OVER], [x, low - OVER], [0.0, x * s + low - OVER]]
        };
        let long = self.w.max(self.d) * 2.0 + 4.0 * o + 4.0 * OVER / s;
        let quarter = DMat4::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let meet = |shape: &dyn Fn(f64) -> Vec<Vec2>| {
            let a = prism(&shape(self.d), long, -long / 2.0);
            let b = prism(&shape(self.w), long, -long / 2.0);
            let b = operand(b.geom, quarter * DMat4::from_cols_array(&b.m));
            operand(Geom::Bool { op: BoolOp::Common, groups: vec![vec![a], vec![b]] }, DMat4::IDENTITY)
        };
        Geom::Bool { op: BoolOp::Cut, groups: vec![vec![meet(&outer)], vec![meet(&inner)]] }
    }
}

/// 立著的斷面（X 是深度、Y 是高度）沿世界 X 從 `x` 擠出 `len`。
pub(super) fn prism(pts: &[Vec2], len: f64, x: f64) -> Operand {
    let p = |i: usize| DVec2::from_array(pts[i]);
    // 第一個角往內一點點
    let n = pts.len();
    let (a, b) = ((p(1) - p(0)).normalize_or_zero(), (p(n - 1) - p(0)).normalize_or_zero());
    let point = (p(0) + (a + b) * 0.5).to_array();
    let geom = Geom::Extrude { profile: ProfileRef { entities: closed_lines("r", pts), point }, dist: len, draft: 0.0 };
    operand(geom, DMat4::from_cols(DVec4::Y, DVec4::Z, DVec4::X, DVec3::new(x, 0.0, 0.0).extend(1.0)))
}

#[cfg(test)]
#[path = "roof_tests.rs"]
mod tests;
