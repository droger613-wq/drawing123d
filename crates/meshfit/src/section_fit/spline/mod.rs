//! 樣條擬合：尖角之間的直線段用直線，其餘用一條樣條，不切成一串小圓弧。
//!
//! 樣條不必穿過取樣點：先平滑雜訊，再用最小平方調整控制點，讓曲線以較少的點貼近資料。
//! 「平滑、找尖角、最小平方擬合」的流程參考 VectorCraft
//! （<https://github.com/storytold/vectorcraft>）的 `crates/trace`，程式是自己寫的。
//! 樣條形式與草圖的 `SketchEntity::Spline` 相同（`geom::sketch::spline_beziers`）。

mod lsq;
mod outline;
#[cfg(test)]
mod tests;

use super::segment::clean;
use super::{fit_section, SectionFit, SectionFitError, DEFAULT_SECTION_TOLERANCE};
use crate::section_cut::SectionChain;
use geom::sketch::{closest_point_on_seg, cross2, dist2, sub2};
use geom::SketchEntity;
use outline::StraightLine;

type P2 = [f64; 2];

/// 尖角改放到相鄰直線的交點時，最多移動幾倍容差。
const CORNER_REACH: f64 = 8.0;

/// 誤差累計。
#[derive(Default)]
struct Errors {
    sum: f64,
    count: usize,
    max: f64,
}

impl Errors {
    fn add(&mut self, e: f64) {
        self.sum += e * e;
        self.count += 1;
        self.max = self.max.max(e);
    }

    fn join(&mut self, other: &Self) {
        self.sum += other.sum;
        self.count += other.count;
        self.max = self.max.max(other.max);
    }

    fn rms(&self) -> f64 {
        (self.sum / self.count.max(1) as f64).sqrt()
    }

    /// 與直線、圓弧相同的標準：均方根在容差內，單點最多 3 倍。
    fn within(&self, tol: f64) -> bool {
        self.rms() <= tol && self.max <= 3.0 * tol
    }
}

/// 把剖面折線擬合成直線、圓與樣條。
///
/// 整圈就是一個圓時輸出圓；尖角之間是直線的輸出直線，其餘每段一條樣條。相鄰段共用尖角
/// 那一點，封閉輪廓保持首尾相接。`tolerance` 的意義與 [`fit_section`] 相同。
pub fn fit_section_spline(
    chain: &SectionChain,
    tolerance: f64,
    next_id: &mut impl FnMut() -> String,
) -> Result<SectionFit, SectionFitError> {
    let tol = if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { DEFAULT_SECTION_TOLERANCE };
    let points = clean(chain)?.q;
    let closed = chain.closed && points.len() > 2;
    if chain.length() < 4.0 * tol {
        return Err(SectionFitError::TooShort);
    }
    // 真正的圓仍輸出圓，之後才能直接改半徑
    if let Ok(fit) = fit_section(chain, tol, next_id)
        && matches!(fit.entities.as_slice(), [SketchEntity::Circle { .. }])
    {
        return Ok(fit);
    }
    let cuts = cuts(&points, closed, tol);
    if cuts.is_empty() {
        let (pts, errors) = lsq::fit(&points, true, tol).ok_or(SectionFitError::NotFitted)?;
        let entities = vec![SketchEntity::Spline { id: next_id(), pts, closed: true }];
        return Ok(SectionFit { entities, rms: errors.rms(), max: errors.max });
    }
    fit_runs(&points, &cuts, closed, tol, next_id)
}

/// 分段位置；開口折線含頭尾，封閉且沒有尖角時是空的。
fn cuts(p: &[P2], closed: bool, tol: f64) -> Vec<usize> {
    let mut cuts = outline::corners(p, closed, tol);
    if !closed {
        cuts.insert(0, 0);
        cuts.push(p.len() - 1);
    } else if let [only] = cuts[..] {
        // 只有一個尖角（水滴形）時在最遠處再切一刀：頭尾同一點的單一樣條接不成封閉輪廓
        let far = (0..p.len()).max_by(|&a, &b| dist2(p[a], p[only]).total_cmp(&dist2(p[b], p[only])));
        cuts.extend(far);
        cuts.sort_unstable();
    }
    cuts
}

fn fit_runs(
    p: &[P2],
    cuts: &[usize],
    closed: bool,
    tol: f64,
    next_id: &mut impl FnMut() -> String,
) -> Result<SectionFit, SectionFitError> {
    let n = p.len();
    let count = if closed { cuts.len() } else { cuts.len() - 1 };
    let mut runs: Vec<Vec<P2>> = (0..count)
        .map(|i| {
            let end = if i + 1 < cuts.len() { cuts[i + 1] } else { cuts[0] + n };
            (cuts[i]..=end).map(|k| p[k % n]).collect()
        })
        .collect();
    let lines: Vec<Option<StraightLine>> = runs.iter().map(|r| outline::straight(r, tol)).collect();
    let joints: Vec<P2> = (0..cuts.len())
        .map(|i| {
            let before = if i > 0 { lines[i - 1] } else if closed { lines[count - 1] } else { None };
            joint(p[cuts[i]], before, lines.get(i).copied().flatten(), tol)
        })
        .collect();
    let mut entities = Vec::with_capacity(count);
    let mut total = Errors::default();
    for (i, run) in runs.iter_mut().enumerate() {
        let (a, b) = (joints[i], joints[(i + 1) % joints.len()]);
        let last = run.len() - 1;
        run[0] = a;
        run[last] = b;
        if lines[i].is_some() && dist2(a, b) > 1e-9 {
            let mut errors = Errors::default();
            for q in outline::resample(run, false) {
                errors.add(dist2(q, closest_point_on_seg(q, a, b)));
            }
            if errors.within(tol) {
                total.join(&errors);
                entities.push(SketchEntity::Line { id: next_id(), a, b });
                continue;
            }
        }
        let (pts, errors) = lsq::fit(run, false, tol).ok_or(SectionFitError::NotFitted)?;
        total.join(&errors);
        entities.push(SketchEntity::Spline { id: next_id(), pts, closed: false });
    }
    Ok(SectionFit { entities, rms: total.rms(), max: total.max })
}

/// 尖角的位置：兩側都是直線時取交點，一側是直線時投影到直線上，否則用原本的點。
fn joint(at: P2, before: Option<StraightLine>, after: Option<StraightLine>, tol: f64) -> P2 {
    let moved = match (before, after) {
        (Some(a), Some(b)) => {
            let sin = cross2(a.dir, b.dir);
            if sin.abs() < 0.1 {
                return at;
            }
            a.at(cross2(sub2(b.origin, a.origin), b.dir) / sin)
        }
        (Some(l), None) | (None, Some(l)) => l.project(at),
        (None, None) => return at,
    };
    if dist2(moved, at) <= CORNER_REACH * tol { moved } else { at }
}
