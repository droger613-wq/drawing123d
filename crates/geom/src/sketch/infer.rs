//! 畫圖時的推斷線：從前一點或碰過的點拉出沿座標軸、平行、垂直的線，游標靠近就貼上去。
//!
//! 只做平面幾何；哪些點、哪些方向值得拉線由呼叫端決定。

use super::{add2, cross2, dist2, intersect_entities, mul2, sub2};
use crate::{SketchEntity, Vec2};

/// 推斷線的種類，決定畫面上的顏色與文字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InferKind {
    /// 世界座標的 X、Y、Z 軸（0、1、2）。
    Axis(u8),
    /// 草圖自己的橫向或縱向；斜的平面上才會和座標軸不同。
    Plane,
    Parallel,
    Perpendicular,
    /// 矩形的對角 45 度，寬高相等。
    Square,
    /// 使用者放的輔助線。
    Construct,
}

/// 從 `from` 沿 `dir`（單位長）兩邊無限延伸的線。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InferLine {
    pub from: Vec2,
    pub dir: Vec2,
    pub kind: InferKind,
}

/// 推斷的結果：落點和它所在的一或兩條線。
#[derive(Clone, Debug, PartialEq)]
pub struct Inferred {
    pub p: Vec2,
    pub lines: Vec<InferLine>,
}

/// 兩個方向夾角小於這個值（正弦）就當作同一個方向。
const SAME_DIR: f64 = 1e-3;

impl InferLine {
    fn along(&self, p: Vec2) -> f64 {
        let v = sub2(p, self.from);
        v[0] * self.dir[0] + v[1] * self.dir[1]
    }

    fn at(&self, t: f64) -> Vec2 {
        add2(self.from, mul2(self.dir, t))
    }

    /// 線上離 `p` 最近的點。
    pub fn nearest(&self, p: Vec2) -> Vec2 {
        self.at(self.along(p))
    }

    /// 同 [`Self::nearest`]，但離起點的距離在 `tol` 內靠向 `step` 的整數倍。
    pub fn nearest_stepped(&self, p: Vec2, step: f64, tol: f64) -> Vec2 {
        let t = self.along(p);
        let near = if step > 0.0 { (t / step).round() * step } else { t };
        self.at(if (near - t).abs() <= tol { near } else { t })
    }

    /// 和草圖圖元相交的點裡離 `p` 最近的，要在 `tol` 內。
    pub fn crossing(&self, e: &SketchEntity, p: Vec2, tol: f64) -> Option<Vec2> {
        let far = dist2(self.from, p) + tol * 10.0;
        let line = SketchEntity::Line { id: String::new(), a: self.at(-far), b: self.at(far) };
        intersect_entities(&line, e)
            .into_iter()
            .filter(|q| dist2(*q, p) <= tol)
            .min_by(|a, b| dist2(*a, p).total_cmp(&dist2(*b, p)))
    }

    fn meet(&self, o: &Self) -> Option<Vec2> {
        let den = cross2(self.dir, o.dir);
        (den.abs() > SAME_DIR).then(|| self.at(cross2(sub2(o.from, self.from), o.dir) / den))
    }
}

/// 方向相同（或相反）。
pub fn same_dir(a: Vec2, b: Vec2) -> bool {
    cross2(a, b).abs() < SAME_DIR
}

/// 游標在 `raw` 時貼到哪裡：兩條線的交點優先，再來是最近的一條線。都不夠近回 `None`。
pub fn infer(lines: &[InferLine], raw: Vec2, tol: f64, step: f64) -> Option<Inferred> {
    let near: Vec<InferLine> = lines.iter().copied().filter(|l| dist2(l.nearest(raw), raw) <= tol).collect();
    let mut best: Option<(f64, Inferred)> = None;
    for (i, a) in near.iter().enumerate() {
        for b in &near[i + 1..] {
            // 同一點拉出的兩條推斷線只會交在那一點，沒有意義；輔助線的交點一定有用
            let crossing = dist2(a.from, b.from) > 1e-6 || [a, b].iter().any(|l| l.kind == InferKind::Construct);
            let Some(p) = a.meet(b).filter(|p| crossing && dist2(*p, raw) <= tol) else { continue };
            let d = dist2(p, raw);
            if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                best = Some((d, Inferred { p, lines: vec![*a, *b] }));
            }
        }
    }
    if let Some((_, hit)) = best {
        return Some(hit);
    }
    // 一樣近時留先給的，呼叫端把重要的線放前面
    let line = near.into_iter().min_by(|a, b| dist2(a.nearest(raw), raw).total_cmp(&dist2(b.nearest(raw), raw)))?;
    Some(Inferred { p: line.nearest_stepped(raw, step, tol), lines: vec![line] })
}

#[cfg(test)]
#[path = "infer_tests.rs"]
mod tests;
