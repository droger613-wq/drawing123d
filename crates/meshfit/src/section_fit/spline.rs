//! 樣條擬合：尖角之間的直線段保留直線，其餘用通過少數點的樣條取代一串小圓弧。
//! 樣條的形式與草圖的 `SketchEntity::Spline` 相同（`spline_beziers`）。

use super::{fit_section, SectionFit, SectionFitError, DEFAULT_SECTION_TOLERANCE};
use crate::section_cut::SectionChain;
use geom::sketch::{closest_point_on_seg, dist2, spline_beziers};
use geom::SketchEntity;

type P2 = [f64; 2];

/// 折線在一點轉超過這個角度（度）就當尖角。
const CORNER_DEGREES: f64 = 30.0;
/// 一段重新取樣的點數範圍。
const SAMPLES: (usize, usize) = (16, 400);
/// 一條樣條最多幾個控制點。
const MAX_POINTS: usize = 120;
/// 比對時每段貝茲取幾點。
const BEZIER_STEPS: usize = 12;

fn turn_degrees(a: P2, b: P2, c: P2) -> f64 {
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs().to_degrees()
}

/// 尖角的索引。
fn corners(p: &[P2], closed: bool) -> Vec<usize> {
    let n = p.len();
    let range = if closed { 0..n } else { 1..n.saturating_sub(1) };
    range.filter(|&i| turn_degrees(p[(i + n - 1) % n], p[i], p[(i + 1) % n]) > CORNER_DEGREES).collect()
}

/// 依尖角切成幾段開口折線；封閉且沒有尖角時回傳 `None`。
fn runs(p: &[P2], closed: bool) -> Option<Vec<Vec<P2>>> {
    let n = p.len();
    let mut cuts = corners(p, closed);
    if closed {
        let &first = cuts.first()?;
        cuts.push(first + n);
    } else {
        cuts.insert(0, 0);
        cuts.push(n - 1);
    }
    Some(cuts.windows(2).map(|w| (w[0]..=w[1]).map(|i| p[i % n]).collect()).collect())
}

/// 沿折線等距重新取樣；`closed` 時不重複起點，否則兩端都保留。
fn resample(p: &[P2], closed: bool) -> Vec<P2> {
    let mut path = p.to_vec();
    if closed {
        path.push(p[0]);
    }
    let total: f64 = path.windows(2).map(|w| dist2(w[0], w[1])).sum();
    let count = (p.len() * 4).clamp(SAMPLES.0, SAMPLES.1);
    let step = total / count as f64;
    let mut out = Vec::with_capacity(count + 1);
    let (mut seg, mut before) = (0, 0.0);
    for k in 0..count {
        let at = step * k as f64;
        while seg + 2 < path.len() && before + dist2(path[seg], path[seg + 1]) < at {
            before += dist2(path[seg], path[seg + 1]);
            seg += 1;
        }
        let (a, b) = (path[seg], path[seg + 1]);
        let len = dist2(a, b);
        let t = if len > 0.0 { ((at - before) / len).clamp(0.0, 1.0) } else { 0.0 };
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    if !closed {
        out.push(p[p.len() - 1]);
    }
    out
}

fn distance_to_path(q: P2, path: &[P2]) -> f64 {
    path.windows(2).map(|w| dist2(q, closest_point_on_seg(q, w[0], w[1]))).fold(f64::INFINITY, f64::min)
}

fn curve(pts: &[P2], closed: bool) -> Vec<P2> {
    let mut out = Vec::new();
    for b in spline_beziers(pts, closed) {
        for i in usize::from(!out.is_empty())..=BEZIER_STEPS {
            let t = i as f64 / BEZIER_STEPS as f64;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            out.push(std::array::from_fn(|c| (0..4).map(|k| w[k] * b[k][c]).sum()));
        }
    }
    out
}

/// 一段的擬合結果與誤差（均方和、點數、最大）。
struct Piece {
    pts: Vec<P2>,
    sum: f64,
    count: usize,
    max: f64,
}

/// 從少數點開始，每次把誤差最大的取樣點加進控制點，直到兩個方向都在容差內。
fn spline_through(samples: &[P2], closed: bool, tol: f64) -> Option<Piece> {
    let n = samples.len();
    let mut chosen: Vec<usize> = if closed { (0..4).map(|k| k * n / 4).collect() } else { vec![0, n / 2, n - 1] };
    chosen.dedup();
    let mut path = samples.to_vec();
    if closed {
        path.push(samples[0]);
    }
    loop {
        let pts: Vec<P2> = chosen.iter().map(|&i| samples[i]).collect();
        let fitted = curve(&pts, closed);
        let errors: Vec<f64> = samples.iter().map(|&q| distance_to_path(q, &fitted)).collect();
        let max = errors.iter().copied().fold(0.0, f64::max);
        // 曲線在兩個取樣點之間鼓出去，只看取樣點量不到
        let bulge = fitted
            .iter()
            .map(|&q| (distance_to_path(q, &path), q))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, samples[0]));
        if max <= tol && bulge.0 <= tol {
            let sum = errors.iter().map(|e| e * e).sum();
            return Some(Piece { pts, sum, count: n, max: max.max(bulge.0) });
        }
        if chosen.len() >= MAX_POINTS.min(n) {
            return None;
        }
        let worst = if max > tol {
            (0..n).filter(|i| !chosen.contains(i)).max_by(|&a, &b| errors[a].total_cmp(&errors[b]))
        } else {
            (0..n)
                .filter(|i| !chosen.contains(i))
                .min_by(|&a, &b| dist2(samples[a], bulge.1).total_cmp(&dist2(samples[b], bulge.1)))
        }?;
        chosen.push(worst);
        chosen.sort_unstable();
    }
}

/// 把剖面折線擬合成直線、圓與樣條。
///
/// 整圈就是一個圓時輸出圓；尖角之間在容差內是直線的輸出直線，其餘每段一條樣條。
/// 相鄰段共用尖角那一點，封閉輪廓保持首尾相接。
pub fn fit_section_spline(
    chain: &SectionChain,
    tolerance: f64,
    next_id: &mut impl FnMut() -> String,
) -> Result<SectionFit, SectionFitError> {
    let tol = if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { DEFAULT_SECTION_TOLERANCE };
    let p = &chain.points;
    if p.iter().flatten().any(|v| !v.is_finite()) {
        return Err(SectionFitError::NotFinite);
    }
    if p.len() < 2 || chain.length() < 4.0 * tol {
        return Err(SectionFitError::TooShort);
    }
    // 真正的圓仍輸出圓，之後才能直接改半徑
    if let Ok(fit) = fit_section(chain, tol, next_id)
        && matches!(fit.entities.as_slice(), [SketchEntity::Circle { .. }])
    {
        return Ok(fit);
    }
    let mut entities = Vec::new();
    let (mut sum, mut count, mut max) = (0.0, 0usize, 0.0f64);
    match runs(p, chain.closed) {
        None => {
            let samples = resample(p, true);
            let piece = spline_through(&samples, true, tol).ok_or(SectionFitError::NotFitted)?;
            (sum, count, max) = (piece.sum, piece.count, piece.max);
            entities.push(SketchEntity::Spline { id: next_id(), pts: piece.pts, closed: true });
        }
        Some(runs) => {
            for run in runs {
                let (a, b) = (run[0], run[run.len() - 1]);
                let off = run.iter().map(|&q| dist2(q, closest_point_on_seg(q, a, b))).fold(0.0, f64::max);
                if off <= tol && dist2(a, b) > 0.0 {
                    max = max.max(off);
                    count += run.len();
                    entities.push(SketchEntity::Line { id: next_id(), a, b });
                    continue;
                }
                let samples = resample(&run, false);
                let piece = spline_through(&samples, false, tol).ok_or(SectionFitError::NotFitted)?;
                sum += piece.sum;
                count += piece.count;
                max = max.max(piece.max);
                entities.push(SketchEntity::Spline { id: next_id(), pts: piece.pts, closed: false });
            }
        }
    }
    let rms = (sum / count.max(1) as f64).sqrt();
    Ok(SectionFit { entities, rms, max })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn fit(points: Vec<P2>, closed: bool) -> SectionFit {
        let mut n = 0;
        fit_section_spline(&SectionChain { points, closed }, 0.05, &mut || {
            n += 1;
            format!("e{n}")
        })
        .expect("應能擬合")
    }

    #[test]
    fn a_smooth_loop_becomes_one_closed_spline() {
        // 非圓的花生形
        let points = (0..200)
            .map(|i| {
                let t = TAU * f64::from(i) / 200.0;
                let r = 20.0 + 4.0 * (2.0 * t).cos();
                [r * t.cos(), r * t.sin()]
            })
            .collect();
        let out = fit(points, true);
        let [SketchEntity::Spline { pts, closed: true, .. }] = out.entities.as_slice() else {
            panic!("{:?}", out.entities)
        };
        assert!(pts.len() < 40, "{}", pts.len());
        assert!(out.max <= 0.05, "{}", out.max);
    }

    #[test]
    fn corners_split_straight_and_curved_runs() {
        // 半圓蓋在三條直線上：底與兩側是直線，頂端是曲線
        let mut points: Vec<P2> = vec![[0.0, 0.0], [40.0, 0.0], [40.0, 20.0]];
        points.extend((1..40).map(|i| {
            let x = 40.0 - f64::from(i);
            [x, 20.0 + 8.0 * (std::f64::consts::PI * f64::from(i) / 40.0).sin()]
        }));
        points.push([0.0, 20.0]);
        let out = fit(points, true);
        let lines = out.entities.iter().filter(|e| matches!(e, SketchEntity::Line { .. })).count();
        let splines = out.entities.iter().filter(|e| matches!(e, SketchEntity::Spline { .. })).count();
        assert_eq!((lines, splines), (3, 1), "{:?}", out.entities);
        assert_eq!(geom::sketch::profile_chains(&out.entities).len(), 1, "要接成一個封閉輪廓");
        assert!(geom::nurbs::NurbsCurveData::from_profile_entities(&out.entities).is_ok());
    }

    #[test]
    fn a_circle_stays_a_circle() {
        let points = (0..90)
            .map(|i| {
                let t = TAU * f64::from(i) / 90.0;
                [10.0 * t.cos(), 10.0 * t.sin()]
            })
            .collect();
        assert!(matches!(fit(points, true).entities.as_slice(), [SketchEntity::Circle { .. }]));
    }
}
