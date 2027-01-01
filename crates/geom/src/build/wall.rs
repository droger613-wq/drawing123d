//! 牆：沿著折線、有厚度和高度，轉角自動接好。門窗的洞由 `cuts` 切出來。

use super::{OpeningKind, Spot, closed_lines, size_ok};
use crate::{BoolOp, Geom, Operand, PrimKind, ProfileRef, Vec2};
use glam::{DMat4, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};

const EPS: f64 = 1e-6;
/// 開洞的刀具比牆多出的長度，避免和牆面重合。
const OVER: f64 = 1.0;
/// 尖角最多伸出厚度的幾倍。
const MAX_MITER: f64 = 10.0;

/// 畫的線在牆的哪裡（沿著畫的方向看）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WallAlign {
    #[default]
    Center,
    /// 牆在線的左邊。
    Left,
    /// 牆在線的右邊。
    Right,
}

/// 牆上的一個洞。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    #[serde(flatten)]
    pub spot: Spot,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub path: Vec<Vec2>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    pub t: f64,
    pub h: f64,
    #[serde(default)]
    pub align: WallAlign,
    /// 掛在這面牆上的門窗切出的洞；由門窗算出來，不直接改。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
}

/// 一段牆。
#[derive(Clone, Copy, Debug)]
pub(super) struct Seg {
    pub(super) from: DVec2,
    pub(super) dir: DVec2,
    pub(super) len: f64,
}

impl Seg {
    pub(super) fn normal(&self) -> DVec2 {
        self.dir.perp()
    }
}

impl Wall {
    fn points(&self) -> Vec<DVec2> {
        self.path.iter().map(|p| DVec2::from_array(*p)).collect()
    }

    pub(super) fn segs(&self) -> Vec<Seg> {
        let p = self.points();
        let n = if self.closed { p.len() } else { p.len().saturating_sub(1) };
        (0..n)
            .map(|i| {
                let (from, to) = (p[i], p[(i + 1) % p.len()]);
                Seg { from, dir: (to - from).normalize_or_zero(), len: from.distance(to) }
            })
            .collect()
    }

    /// 每一段中心線（畫的線）的長度。
    pub fn lengths(&self) -> Vec<f64> {
        self.segs().iter().map(|s| s.len).collect()
    }

    /// 改第 `seg` 段的長度：後面的牆跟著平移；封閉的牆只移動這一段的末端和下一個轉角。
    pub fn set_length(&mut self, seg: usize, len: f64) -> Result<(), String> {
        size_ok(len)?;
        let s = *self.segs().get(seg).ok_or("找不到這一段牆")?;
        let d = s.dir * (len - s.len);
        let n = self.path.len();
        let moved: Vec<usize> = if self.closed { vec![(seg + 1) % n, (seg + 2) % n] } else { (seg + 1..n).collect() };
        for i in moved {
            self.path[i] = (DVec2::from_array(self.path[i]) + d).to_array();
        }
        Ok(())
    }

    /// 牆的兩面離畫的線多遠（左邊為正）：(右面, 左面)。
    pub(super) fn sides(&self) -> (f64, f64) {
        match self.align {
            WallAlign::Center => (-self.t / 2.0, self.t / 2.0),
            WallAlign::Left => (0.0, self.t),
            WallAlign::Right => (-self.t, 0.0),
        }
    }

    fn check(&self) -> Result<Vec<Seg>, String> {
        size_ok(self.t)?;
        size_ok(self.h)?;
        let least = if self.closed { 3 } else { 2 };
        if self.path.len() < least || self.path.iter().flatten().any(|v| !v.is_finite()) {
            return Err("牆的路徑至少要有兩個點，封閉的要三個".into());
        }
        let segs = self.segs();
        if segs.iter().any(|s| s.len < EPS) {
            return Err("牆的路徑有重複的點".into());
        }
        let turns = segs.len() - usize::from(!self.closed);
        if (0..turns).any(|i| segs[i].dir.dot(segs[(i + 1) % segs.len()].dir) < -1.0 + 1e-6) {
            return Err("牆的路徑不能原路折返".into());
        }
        Ok(segs)
    }

    /// 平行移動 `off` 的線，轉角延伸到相交。
    fn offset(&self, segs: &[Seg], off: f64) -> Vec<DVec2> {
        let n = segs.len();
        let corner = |a: &Seg, b: &Seg| {
            let (m, s) = (a.normal() + b.normal(), off.signum());
            let m = m.normalize_or(a.normal());
            let long = (off.abs() / m.dot(a.normal()).max(1e-9)).min(off.abs() * MAX_MITER);
            b.from + m * (long * s)
        };
        let mut out = Vec::new();
        if !self.closed {
            out.push(segs[0].from + segs[0].normal() * off);
        }
        let first = usize::from(!self.closed);
        out.extend((first..n).map(|i| corner(&segs[(i + n - 1) % n], &segs[i])));
        if !self.closed {
            let last = &segs[n - 1];
            out.push(last.from + last.dir * last.len + last.normal() * off);
        }
        out
    }

    /// 牆的平面輪廓：不封閉的一圈，封閉的內外兩圈。
    fn outline(&self, segs: &[Seg]) -> Result<Vec<Vec<Vec2>>, String> {
        let (right, left) = self.sides();
        let (a, b) = (self.offset(segs, right), self.offset(segs, left));
        for side in [&a, &b] {
            let kept = |(i, s): (usize, &Seg)| (side[(i + 1) % side.len()] - side[i]).dot(s.dir) > EPS;
            if !segs.iter().enumerate().all(kept) {
                return Err("牆太厚或路徑太短，轉角接不起來".into());
            }
        }
        let plain = |v: Vec<DVec2>| v.into_iter().map(|p| p.to_array()).collect::<Vec<Vec2>>();
        let loops = if self.closed {
            vec![plain(a), plain(b)]
        } else {
            vec![plain(a.into_iter().chain(b.into_iter().rev()).collect())]
        };
        if crosses(&loops) {
            return Err("牆的路徑不能和自己交叉".into());
        }
        Ok(loops)
    }

    /// 牆外緣的角點。
    pub(super) fn outer_points(&self) -> Option<Vec<DVec2>> {
        let loops = self.outline(&self.check().ok()?).ok()?;
        Some(loops.iter().flatten().map(|p| DVec2::from_array(*p)).collect())
    }

    pub(super) fn geom(&self) -> Result<Geom, String> {
        let segs = self.check()?;
        let loops = self.outline(&segs)?;
        let (right, left) = self.sides();
        let s = segs[0];
        let point = (s.from + s.dir * (s.len / 2.0) + s.normal() * ((right + left) / 2.0)).to_array();
        let entities = loops.iter().enumerate().flat_map(|(i, l)| closed_lines(&format!("w{i}_"), l)).collect();
        let body = Geom::Extrude { profile: ProfileRef { entities, point }, dist: self.h, draft: 0.0 };
        if self.cuts.is_empty() {
            return Ok(body);
        }
        let op = |geom, m: DMat4| vec![Operand { geom, m: m.to_cols_array() }];
        let mut groups = vec![op(body, DMat4::IDENTITY)];
        groups.extend(self.cuts.iter().filter_map(|c| {
            let low = if c.spot.sill < EPS { OVER } else { 0.0 };
            let high = if c.spot.sill + c.h > self.h - EPS { OVER } else { 0.0 };
            let size = [("w", c.w), ("d", self.t + 2.0 * OVER), ("h", c.h + low + high)];
            let params = size.map(|(k, v)| (k.to_owned(), v)).into();
            let at = self.place(&c.spot)? * DMat4::from_translation(DVec3::Z * -low);
            Some(op(Geom::Prim { kind: PrimKind::Box, params }, at))
        }));
        Ok(Geom::Bool { op: BoolOp::Cut, groups })
    }

    /// 門窗在牆的座標裡的位置：原點在洞的底邊中央、牆厚的中間，X 沿著牆，Z 向上。
    pub fn place(&self, spot: &Spot) -> Option<DMat4> {
        let segs = self.segs();
        let s = segs.get(spot.seg)?;
        let (right, left) = self.sides();
        let p = s.from + s.dir * spot.along + s.normal() * ((right + left) / 2.0);
        let col = |v: DVec2| DVec4::new(v.x, v.y, 0.0, 0.0);
        Some(DMat4::from_cols(col(s.dir), col(s.normal()), DVec4::Z, DVec4::new(p.x, p.y, spot.sill, 1.0)))
    }

    /// 同一個位置，超出這一段就推回來；放不下回 `None`。
    pub fn fit(&self, spot: &Spot, w: f64, h: f64) -> Option<Spot> {
        let s = *self.segs().get(spot.seg)?;
        if w > s.len + EPS || h > self.h + EPS {
            return None;
        }
        let within = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
        Some(Spot {
            seg: spot.seg,
            along: within(spot.along, w / 2.0, s.len - w / 2.0),
            sill: within(spot.sill, 0.0, self.h - h),
        })
    }

    /// 離 `p`（洞的底邊中央）最近又放得下的位置，和距離。門窗有一部分還在牆的範圍裡就推回來，完全離開牆回 `None`。
    pub fn nearest(&self, p: DVec3, w: f64, h: f64) -> Option<(Spot, f64)> {
        let ((right, left), near) = (self.sides(), self.t.max(100.0));
        let spots = self.segs().into_iter().enumerate().filter_map(|(seg, s)| {
            let d = p.truncate() - s.from;
            let want = Spot { seg, along: d.dot(s.dir), sill: p.z };
            let spot = self.fit(&want, w, h)?;
            let side = d.dot(s.normal());
            let out = (right - side).max(side - left).max(0.0);
            let (slide, lift) = (want.along - spot.along, want.sill - spot.sill);
            let on = out <= near && slide.abs() <= w / 2.0 + near && lift.abs() <= h + near;
            on.then(|| (spot, DVec3::new(slide, out, lift).length()))
        });
        spots.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// 在 `p` 放新的門窗時的位置：門貼地、窗用預設的離地高度。
    pub fn drop_spot(&self, p: DVec3, kind: OpeningKind, w: f64, h: f64) -> Result<Spot, String> {
        self.drop_spot_sill(p, kind.sill(), w, h)
    }

    /// 牆各段中心線的總長度（mm）。
    pub fn total_length(&self) -> f64 {
        self.lengths().into_iter().sum()
    }

    /// 牆的水平投影面積（mm²）；封閉牆扣除內圈。
    pub fn plan_area(&self) -> f64 {
        let Ok(segs) = self.check() else { return 0.0 };
        let Ok(loops) = self.outline(&segs) else { return 0.0 };
        let mut areas: Vec<f64> = loops.iter().map(|l| crate::sketch::signed_area_2d(l).abs()).collect();
        areas.sort_by(f64::total_cmp);
        areas.pop().map_or(0.0, |outer| (outer - areas.iter().sum::<f64>()).max(0.0))
    }

    /// 淨單面牆面積（mm²），扣除門窗開洞面積。
    pub fn face_area(&self) -> f64 {
        let plan = self.plan_area();
        if plan <= 0.0 || self.t <= 0.0 || self.h <= 0.0 {
            return 0.0;
        }
        let gross = (plan / self.t) * self.h;
        // shortcut: sums cut w*h without unioning overlapping cuts, revisit if overlapping openings are allowed
        let cuts: f64 = self.cuts.iter().map(|c| c.w * c.h).sum();
        (gross - cuts).max(0.0)
    }

    /// 牆體積（mm³）。
    pub fn volume(&self) -> f64 {
        self.face_area() * self.t
    }

    /// 牆各段中心線的總長度（mm）。
    pub fn total_length(&self) -> f64 {
        self.lengths().into_iter().sum()
    }

    /// 牆的水平投影面積（mm²）；封閉牆扣除內圈。
    pub fn plan_area(&self) -> f64 {
        let Ok(segs) = self.check() else { return 0.0 };
        let Ok(loops) = self.outline(&segs) else { return 0.0 };
        let mut areas: Vec<f64> = loops.iter().map(|l| crate::sketch::signed_area_2d(l).abs()).collect();
        areas.sort_by(f64::total_cmp);
        areas.pop().map_or(0.0, |outer| (outer - areas.iter().sum::<f64>()).max(0.0))
    }

    /// 淨單面牆面積（mm²），扣除門窗開洞面積。
    pub fn face_area(&self) -> f64 {
        let plan = self.plan_area();
        if plan <= 0.0 || self.t <= 0.0 || self.h <= 0.0 {
            return 0.0;
        }
        let gross = (plan / self.t) * self.h;
        // shortcut: sums cut w*h without unioning overlapping cuts, revisit if overlapping openings are allowed
        let cuts: f64 = self.cuts.iter().map(|c| c.w * c.h).sum();
        (gross - cuts).max(0.0)
    }

    /// 牆體積（mm³）。
    pub fn volume(&self) -> f64 {
        self.face_area() * self.t
    }
}

/// 有沒有不相鄰的兩邊相交。
fn crosses(loops: &[Vec<Vec2>]) -> bool {
    let mut edges = Vec::new();
    for (l, pts) in loops.iter().enumerate() {
        let n = pts.len();
        edges.extend((0..n).map(|i| (l, i, n, DVec2::from_array(pts[i]), DVec2::from_array(pts[(i + 1) % n]))));
    }
    let near = |a: &(usize, usize, usize, DVec2, DVec2), b: &(usize, usize, usize, DVec2, DVec2)| {
        a.0 == b.0 && ((a.1 + 1) % a.2 == b.1 || (b.1 + 1) % b.2 == a.1)
    };
    let side = |a: DVec2, b: DVec2, p: DVec2| (b - a).perp_dot(p - a);
    edges.iter().enumerate().any(|(i, e)| {
        edges[i + 1..].iter().any(|f| {
            !near(e, f)
                && side(e.3, e.4, f.3) * side(e.3, e.4, f.4) < 0.0
                && side(f.3, f.4, e.3) * side(f.3, f.4, e.4) < 0.0
        })
    })
}

impl Wall {
    /// 在 `p` 放新的門窗，可指定預設的離地高度。
    pub fn drop_spot_sill(&self, p: DVec3, sill: f64, w: f64, h: f64) -> Result<Spot, String> {
        let low = DVec3::new(p.x, p.y, sill.min(self.h - h).max(0.0));
        self.nearest(low, w, h).map(|(s, _)| s).ok_or_else(|| "這段牆放不下這個尺寸的門窗".to_owned())
    }
}

#[cfg(test)]
#[path = "wall_tests.rs"]
mod tests;
