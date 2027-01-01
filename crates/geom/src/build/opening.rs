//! 門和窗：尺寸、掛在哪面牆的哪裡，以及框、門片、玻璃的形狀。

use super::closed_lines;
use crate::{Geom, PrimKind, ProfileRef, Transform, Vec2};
use serde::{Deserialize, Serialize};
use std::f64::consts::FRAC_1_SQRT_2;

/// 門窗最小的寬和高（mm）。
const MIN_OPENING: f64 = 200.0;
/// 到這個寬度就做成雙開門。
const DOUBLE_DOOR: f64 = 1200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpeningKind {
    Door,
    Window,
}

impl OpeningKind {
    /// 預設的寬、高。
    pub fn size(self) -> (f64, f64) {
        match self {
            Self::Door => (900.0, 2100.0),
            Self::Window => (1200.0, 1200.0),
        }
    }

    /// 預設的離地高度。
    pub fn sill(self) -> f64 {
        match self {
            Self::Door => 0.0,
            Self::Window => 900.0,
        }
    }
}

/// 在牆上的位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// 第幾段牆。
    pub seg: usize,
    /// 洞的中央離這一段起點多遠。
    pub along: f64,
    /// 洞的底邊離地高度。
    pub sill: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub kind: OpeningKind,
    pub w: f64,
    pub h: f64,
    /// 牆的厚度，決定框有多深。
    pub depth: f64,
    /// 門把在另一邊。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
    /// 轉半圈，裡外對調。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn: bool,
    /// 掛在哪面牆（節點 id）；沒有就只是一般物件，不開洞。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub spot: Spot,
}

/// 門窗的一個零件，座標原點在洞的底邊中央。
#[derive(Clone, Debug, PartialEq)]
pub struct OpeningPart {
    pub geom: Geom,
    pub t: Transform,
    pub color: &'static str,
    pub glass: bool,
}

fn block(size: [f64; 3], p: [f64; 3], color: &'static str, glass: bool) -> OpeningPart {
    let params = [("w", size[0]), ("d", size[1]), ("h", size[2])].map(|(k, v)| (k.to_owned(), v)).into();
    OpeningPart { geom: Geom::Prim { kind: PrimKind::Box, params }, t: Transform { p, ..Default::default() }, color, glass }
}

fn rect(x0: f64, x1: f64, y0: f64, y1: f64) -> Vec<Vec2> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

impl Opening {
    pub fn new(kind: OpeningKind, depth: f64) -> Self {
        let (w, h) = kind.size();
        Self { kind, w, h, depth, flip: false, turn: false, host: None, spot: Spot::default() }
    }

    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f64, least: f64| v.is_finite() && v >= least;
        if !ok(self.w, MIN_OPENING) || !ok(self.h, MIN_OPENING) || !ok(self.depth, 1.0) {
            return Err("門窗的寬和高至少要 200 mm".into());
        }
        if !self.spot.along.is_finite() || !self.spot.sill.is_finite() {
            return Err("門窗的位置不是有效的數值".into());
        }
        Ok(())
    }

    /// 形狀相關的參數一不一樣；只換位置不用重做零件。
    pub fn same_shape(&self, o: &Self) -> bool {
        (self.kind, self.w, self.h, self.depth, self.flip) == (o.kind, o.w, o.h, o.depth, o.flip)
    }

    /// 框的寬度。
    fn bar(&self) -> f64 {
        (self.w.min(self.h) / 6.0).min(50.0)
    }

    pub fn parts(&self) -> Vec<OpeningPart> {
        match self.kind {
            OpeningKind::Door => self.door(),
            OpeningKind::Window => self.window(),
        }
    }

    /// 立著的輪廓往牆厚方向擠出；框比牆兩面各凸出 10 mm。
    fn frame(&self, loops: &[Vec<Vec2>], point: Vec2, color: &'static str) -> OpeningPart {
        let dist = self.depth + 20.0;
        let entities = loops.iter().enumerate().flat_map(|(i, l)| closed_lines(&format!("f{i}_"), l)).collect();
        let geom = Geom::Extrude { profile: ProfileRef { entities, point }, dist, draft: 0.0 };
        // 繞 X 轉 90 度：輪廓的 Y 朝上，擠出方向朝 -Y
        let q = [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2];
        OpeningPart { geom, t: Transform { p: [0.0, dist / 2.0, 0.0], q, s: [1.0; 3] }, color, glass: false }
    }

    fn door(&self) -> Vec<OpeningPart> {
        let (w, h, f) = (self.w / 2.0, self.h, self.bar());
        let shape = vec![[-w, 0.0], [f - w, 0.0], [f - w, h - f], [w - f, h - f], [w - f, 0.0], [w, 0.0], [w, h], [-w, h]];
        let mut out = vec![self.frame(&[shape], [0.0, h - f / 2.0], "#7a5a3c")];
        let inner = self.w - 2.0 * f;
        let double = self.w >= DOUBLE_DOOR;
        let leaf = if double { inner / 2.0 - 1.0 } else { inner };
        let side = if self.flip { -1.0 } else { 1.0 };
        // 每一扇的中心與門把在哪一邊
        let leaves = if double { vec![(-inner / 4.0, 1.0), (inner / 4.0, -1.0)] } else { vec![(0.0, side)] };
        for (x, knob) in leaves {
            out.push(block([leaf, 40.0, h - f], [x, 0.0, 0.0], "#b08d62", false));
            if h > 1300.0 && leaf > 200.0 {
                let at = x + knob * (leaf / 2.0 - 60.0);
                out.push(block([20.0, 130.0, 140.0], [at, 0.0, 950.0], "#9aa0a6", false));
            }
        }
        out
    }

    fn window(&self) -> Vec<OpeningPart> {
        let (w, h, f) = (self.w / 2.0, self.h, self.bar());
        let mut loops = vec![rect(-w, w, 0.0, h)];
        if self.w >= 900.0 {
            loops.extend([rect(f - w, -f / 2.0, f, h - f), rect(f / 2.0, w - f, f, h - f)]);
        } else {
            loops.push(rect(f - w, w - f, f, h - f));
        }
        let frame = self.frame(&loops, [0.0, f / 2.0], "#e6e8ea");
        vec![frame, block([self.w - 2.0 * f, 8.0, h - 2.0 * f], [0.0, 0.0, f], "#9fd0ef", true)]
    }
}

#[cfg(test)]
#[path = "opening_tests.rs"]
mod tests;
