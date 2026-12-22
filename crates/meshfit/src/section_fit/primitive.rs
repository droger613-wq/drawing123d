//! 單一段的擬合：直線、圓與圓弧，以及兩段之間的接點與切點。
//!
//! 移植自 SurfaceCraft（版本 e8293d0）的 `crates/sketch/src/chains/primitive.rs`，已修改，
//! 來源與授權見 `section_fit/mod.rs`。

use crate::linalg::solve3;
use geom::sketch::{cross2, dist2, dot2, sub2};
use std::f64::consts::{PI, TAU};

pub(super) type P2 = [f64; 2];

/// 均方根誤差上限是容差的幾倍。
const RMS_FACTOR: f64 = 1.0;
/// 單點誤差上限是容差的幾倍。
const MAX_FACTOR: f64 = 3.0;
/// 圓弧離弦線的最大距離要超過容差的幾倍，否則視為直線。
pub(super) const FLAT: f64 = 2.0;
/// 圓弧上相鄰兩點最多相隔的圓心角（12 邊形的圓剛好可以）。稀疏的角點常會剛好共圓，
/// 例如矩形的四角，只看頂點誤差會把幾條長直線誤認成一段圓弧。
const MAX_STEP: f64 = 30.5 * PI / 180.0;

pub(super) fn unit(v: P2) -> Option<P2> {
    let n = v[0].hypot(v[1]);
    (n > 1e-12 && n.is_finite()).then(|| [v[0] / n, v[1] / n])
}

fn midpoint(p: P2, q: P2) -> P2 {
    [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0]
}

/// 擬合出的曲線：直線（線上一點與單位方向）或圓。
#[derive(Clone, Copy, Debug)]
pub(super) enum Prim {
    Line { o: P2, d: P2 },
    Circle { c: P2, r: f64 },
}

impl Prim {
    pub(super) fn dist(&self, q: P2) -> f64 {
        self.signed(q).0.abs()
    }

    /// 帶號距離與它在 `q` 的梯度。
    fn signed(&self, q: P2) -> (f64, P2) {
        match *self {
            Prim::Line { o, d } => (cross2(sub2(q, o), d), [d[1], -d[0]]),
            Prim::Circle { c, r } => {
                let v = sub2(q, c);
                let n = v[0].hypot(v[1]).max(1e-12);
                (n - r, [v[0] / n, v[1] / n])
            }
        }
    }

    /// 曲線上離 `q` 最近的點。
    pub(super) fn project(&self, q: P2) -> P2 {
        match *self {
            Prim::Line { o, d } => {
                let t = dot2(sub2(q, o), d);
                [o[0] + d[0] * t, o[1] + d[1] * t]
            }
            Prim::Circle { c, r } => match unit(sub2(q, c)) {
                Some(u) => [c[0] + u[0] * r, c[1] + u[1] * r],
                None => [c[0] + r, c[1]],
            },
        }
    }
}

/// 從 `p0` 出發找同時最靠近兩條曲線的點（交點，或相切時的切點）。
/// 跑得比 `limit` 遠就改用兩個投影點的中點。
pub(super) fn junction(a: &Prim, b: &Prim, p0: P2, limit: f64) -> P2 {
    let mut p = p0;
    for _ in 0..40 {
        let ((ra, ga), (rb, gb)) = (a.signed(p), b.signed(p));
        let lam = 1e-6;
        let m00 = ga[0] * ga[0] + gb[0] * gb[0] + lam;
        let m01 = ga[0] * ga[1] + gb[0] * gb[1];
        let m11 = ga[1] * ga[1] + gb[1] * gb[1] + lam;
        let (b0, b1) = (-(ga[0] * ra + gb[0] * rb), -(ga[1] * ra + gb[1] * rb));
        let det = m00 * m11 - m01 * m01;
        if det.abs() < 1e-18 {
            break;
        }
        let (dx, dy) = ((b0 * m11 - b1 * m01) / det, (m00 * b1 - m01 * b0) / det);
        p = [p[0] + dx, p[1] + dy];
        if dx.hypot(dy) < 1e-12 {
            break;
        }
    }
    if p.iter().all(|v| v.is_finite()) && dist2(p, p0) <= limit {
        p
    } else {
        midpoint(a.project(p0), b.project(p0))
    }
}

/// 兩條曲線在 3 倍容差內相切時的切點；沒有相切或是轉角時回傳 `None`。
/// 直線與圓弧的切點沿直線方向不受取樣點約束，所以只用曲線本身計算。
pub(super) fn tangent_point(a: &Prim, b: &Prim, tol: f64) -> Option<P2> {
    let touch = 3.0 * tol;
    match (a, b) {
        (line @ Prim::Line { .. }, Prim::Circle { c, r }) | (Prim::Circle { c, r }, line @ Prim::Line { .. }) => {
            let foot = line.project(*c);
            if (dist2(foot, *c) - r).abs() > touch {
                return None;
            }
            let u = unit(sub2(foot, *c))?;
            Some(midpoint(foot, [c[0] + u[0] * r, c[1] + u[1] * r]))
        }
        (Prim::Circle { c: c1, r: r1 }, Prim::Circle { c: c2, r: r2 }) => {
            let u = unit(sub2(*c2, *c1))?;
            let d = dist2(*c1, *c2);
            let (ext, int) = ((d - (r1 + r2)).abs(), (d - (r1 - r2).abs()).abs());
            if ext.min(int) > touch {
                return None;
            }
            let at = |c: &P2, r: f64, s: f64| [c[0] + s * u[0] * r, c[1] + s * u[1] * r];
            Some(if ext <= int {
                midpoint(at(c1, *r1, 1.0), at(c2, *r2, -1.0))
            } else if r1 >= r2 {
                midpoint(at(c1, *r1, 1.0), at(c2, *r2, 1.0))
            } else {
                midpoint(at(c1, *r1, -1.0), at(c2, *r2, -1.0))
            })
        }
        _ => None,
    }
}

/// 一段的擬合結果與符合程度。
#[derive(Clone, Copy, Debug)]
pub(super) struct Fit {
    pub(super) prim: Prim,
    pub(super) rms: f64,
    pub(super) max: f64,
    /// 圓弧離弦線的最大距離（直線為 0）。
    pub(super) sagitta: f64,
    /// 取樣點繞圓心轉過的帶號角度（直線為 0）。
    pub(super) sweep: f64,
}

fn stats(prim: &Prim, pts: &[P2]) -> (f64, f64) {
    let (mut sum, mut max) = (0.0, 0.0_f64);
    for p in pts {
        let d = prim.dist(*p);
        sum += d * d;
        max = max.max(d);
    }
    ((sum / pts.len().max(1) as f64).sqrt(), max)
}

fn mean(pts: &[P2]) -> P2 {
    let n = pts.len() as f64;
    [pts.iter().map(|p| p[0]).sum::<f64>() / n, pts.iter().map(|p| p[1]).sum::<f64>() / n]
}

/// 正交距離最小平方直線。
fn fit_line(pts: &[P2]) -> Option<Fit> {
    if pts.len() < 2 {
        return None;
    }
    let o = mean(pts);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (u, v) = (p[0] - o[0], p[1] - o[1]);
        sxx += u * u;
        syy += v * v;
        sxy += u * v;
    }
    let spread = sxx + syy;
    if spread.is_nan() || spread <= 1e-24 {
        return None;
    }
    let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let prim = Prim::Line { o, d: [th.cos(), th.sin()] };
    let (rms, max) = stats(&prim, pts);
    (rms.is_finite() && max.is_finite()).then_some(Fit { prim, rms, max, sagitta: 0.0, sweep: 0.0 })
}

/// 代數圓擬合（Kåsa），當作起始值。
fn algebraic_circle(pts: &[P2]) -> Option<(P2, f64)> {
    if pts.len() < 3 {
        return None;
    }
    let [mx, my] = mean(pts);
    let (mut suu, mut svv, mut suv, mut sz, mut szu, mut szv) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let (u, v) = (p[0] - mx, p[1] - my);
        let z = u * u + v * v;
        suu += u * u;
        svv += v * v;
        suv += u * v;
        sz += z;
        szu += z * u;
        szv += z * v;
    }
    let det: f64 = suu * svv - suv * suv;
    if !det.is_finite() || det.abs() <= 1e-14 * (suu + svv).powi(2) {
        return None;
    }
    let a = 0.5 * (szu * svv - szv * suv) / det;
    let b = 0.5 * (szv * suu - szu * suv) / det;
    let r2 = a * a + b * b + sz / pts.len() as f64;
    (r2 > 0.0 && r2.is_finite()).then(|| ([mx + a, my + b], r2.sqrt()))
}

/// 以 Gauss–Newton 最小化取樣點到圓的距離，最多 15 步；沒有變好就停。
fn refine_circle(pts: &[P2], c0: P2, r0: f64) -> (P2, f64) {
    let (mut c, mut r) = (c0, r0);
    let cost = |c: P2, r: f64| pts.iter().map(|p| (dist2(*p, c) - r).powi(2)).sum::<f64>();
    let mut best = cost(c, r);
    for _ in 0..15 {
        let mut jtj = [[0.0_f64; 3]; 3];
        let mut jtr = [0.0_f64; 3];
        for p in pts {
            let v = sub2(*p, c);
            let rho = v[0].hypot(v[1]).max(1e-12);
            let row = [-v[0] / rho, -v[1] / rho, -1.0];
            for i in 0..3 {
                for j in 0..3 {
                    jtj[i][j] += row[i] * row[j];
                }
                jtr[i] -= row[i] * (rho - r);
            }
        }
        let Some(step) = solve3(jtj, jtr) else { break };
        let (cn, rn) = ([c[0] + step[0], c[1] + step[1]], r + step[2]);
        let next = cost(cn, rn);
        if rn <= 0.0 || !next.is_finite() || next >= best {
            break;
        }
        let small = step[0].hypot(step[1]).hypot(step[2]) < 1e-12 * r.max(1.0);
        (c, r, best) = (cn, rn, next);
        if small {
            break;
        }
    }
    (c, r)
}

/// 相鄰取樣點繞 `c` 轉過的帶號總角度、每步角度絕對值的總和，以及最大的一步。
fn sweep(pts: &[P2], c: P2) -> (f64, f64, f64) {
    let (mut net, mut abs, mut step) = (0.0, 0.0, 0.0_f64);
    let angle = |p: &P2| (p[1] - c[1]).atan2(p[0] - c[0]);
    for w in pts.windows(2) {
        let mut d = angle(&w[1]) - angle(&w[0]);
        if d > PI {
            d -= TAU;
        } else if d <= -PI {
            d += TAU;
        }
        net += d;
        abs += d.abs();
        step = step.max(d.abs());
    }
    (net, abs, step)
}

/// 通過取樣點的圓與轉過的角度，不判斷它算不算圓弧。
pub(super) fn fit_arc_raw(pts: &[P2]) -> Option<Fit> {
    let (c, r) = algebraic_circle(pts)?;
    let (c, r) = refine_circle(pts, c, r);
    let prim = Prim::Circle { c, r };
    let (rms, max) = stats(&prim, pts);
    let (net, ..) = sweep(pts, c);
    let sagitta = r * (1.0 - (net.abs().min(PI) / 2.0).cos());
    (rms.is_finite() && max.is_finite() && r > 0.0).then_some(Fit { prim, rms, max, sagitta, sweep: net })
}

pub(super) struct Ctx {
    pub(super) tol: f64,
    /// 圓弧半徑上限。
    pub(super) rmax: f64,
}

/// 圓弧要有 5 點以上、朝同一方向轉、最多一圈，而且相鄰點不能隔太遠。
fn fit_arc(pts: &[P2], ctx: &Ctx) -> Option<Fit> {
    if pts.len() < 5 {
        return None;
    }
    let f = fit_arc_raw(pts)?;
    let Prim::Circle { c, r } = f.prim else { return None };
    let (net, abs, step) = sweep(pts, c);
    (r <= ctx.rmax && step <= MAX_STEP && abs > 1e-9 && net.abs() >= 0.8 * abs && net.abs() <= TAU * 1.02).then_some(f)
}

/// 取樣點符合的圖元：直線，或明顯彎曲的圓弧（第二項為真）；都不符合回傳 `None`。
pub(super) fn best(pts: &[P2], ctx: &Ctx) -> Option<(Fit, bool)> {
    let tol = ctx.tol;
    let accepts = |f: &Fit| f.rms <= RMS_FACTOR * tol && f.max <= MAX_FACTOR * tol;
    let line = fit_line(pts).filter(accepts);
    if let Some(l) = line
        && (pts.len() < 5 || l.max <= 0.6 * tol)
    {
        return Some((l, false));
    }
    let arc = fit_arc(pts, ctx).filter(|f| accepts(f) && f.sagitta > FLAT * tol);
    match (line, arc) {
        (Some(l), Some(a)) if l.rms > 1.5 * a.rms => Some((a, true)),
        (Some(l), _) => Some((l, false)),
        (None, Some(a)) => Some((a, true)),
        (None, None) => None,
    }
}

pub(super) fn force_line(pts: &[P2]) -> Fit {
    fit_line(pts).unwrap_or_else(|| {
        let o = pts.first().copied().unwrap_or([0.0, 0.0]);
        Fit { prim: Prim::Line { o, d: [1.0, 0.0] }, rms: 0.0, max: 0.0, sagitta: 0.0, sweep: 0.0 }
    })
}

pub(super) fn refit_kind(pts: &[P2], arc: bool) -> Option<Fit> {
    if arc { fit_arc_raw(pts) } else { fit_line(pts) }
}
