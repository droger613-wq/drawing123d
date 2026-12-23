//! 最小平方樣條：控制點均勻分布，由少到多增加，直到誤差在容差內。

use super::{outline, Errors, P2};
use crate::linalg::solve_spd;
use geom::sketch::dist2;

/// 一條樣條最多幾個控制點。
const MAX_POINTS: usize = 120;
/// 每種點數重新對應參數幾次。
const ROUNDS: usize = 4;
/// 比對誤差時每段曲線切幾份。
const STEPS: usize = 12;
/// 把控制點拉向平滑後折線的微小權重，資料不足的段落才不會亂跑。
const PULL: f64 = 1e-3;

/// 擬合一段折線，回傳控制點與誤差；開口時頭尾就是第一與最後一個控制點。
pub(super) fn fit(points: &[P2], closed: bool, tol: f64) -> Option<(Vec<P2>, Errors)> {
    let raw = outline::resample(points, closed);
    let smooth = outline::smooth(&raw, points, closed, tol);
    let mut n = if closed { 4 } else { 3 };
    while n <= MAX_POINTS.min(raw.len() / 2) {
        let spline = Spline { n, closed };
        let pts = spline.fit(&smooth)?;
        let curve = spline.trace(&pts);
        let mut errors = Errors::default();
        for (i, &q) in raw.iter().enumerate() {
            errors.add(spline.nearest(q, &curve, spline.home(i, raw.len())).0);
        }
        if errors.within(tol) {
            return Some((pts, errors));
        }
        n = (n + 1).max(n * 6 / 5);
    }
    None
}

/// `n` 個控制點的草圖樣條（均勻 Catmull-Rom，與 `geom::sketch::spline_beziers` 相同）。
struct Spline {
    n: usize,
    closed: bool,
}

impl Spline {
    fn segments(&self) -> usize {
        if self.closed { self.n } else { self.n - 1 }
    }

    /// 曲線參數 `u`（整數部分是段）處，各控制點的權重。開口端外側的點由對稱推得，
    /// 所以同一個控制點可能出現兩次。
    fn weights(&self, u: f64) -> [(usize, f64); 8] {
        let k = (u.max(0.0) as usize).min(self.segments() - 1);
        let t = u - k as f64;
        let (t2, t3) = (t * t, t * t * t);
        let w = [
            (-t3 + 2.0 * t2 - t) / 2.0,
            (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
            (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
            (t3 - t2) / 2.0,
        ];
        let mut out = [(0, 0.0); 8];
        for (j, &w) in w.iter().enumerate() {
            let i = k + j; // 實際編號加 1
            let (a, b) = if self.closed {
                (((i + self.n - 1) % self.n, w), (0, 0.0))
            } else if i == 0 {
                ((0, 2.0 * w), (1, -w))
            } else if i > self.n {
                ((self.n - 1, 2.0 * w), (self.n - 2, -w))
            } else {
                ((i - 1, w), (0, 0.0))
            };
            out[2 * j] = a;
            out[2 * j + 1] = b;
        }
        out
    }

    /// 第 `i` 個取樣點一開始對應的參數。
    fn start(&self, i: usize, samples: usize) -> f64 {
        let spans = if self.closed { samples } else { samples - 1 };
        i as f64 * self.segments() as f64 / spans as f64
    }

    fn home(&self, i: usize, samples: usize) -> usize {
        (self.start(i, samples) as usize).min(self.segments() - 1)
    }

    fn fit(&self, q: &[P2]) -> Option<Vec<P2>> {
        let mut u: Vec<f64> = (0..q.len()).map(|i| self.start(i, q.len())).collect();
        let mut pts = self.solve(q, &u)?;
        for _ in 1..ROUNDS {
            let curve = self.trace(&pts);
            let ends = if self.closed { 0..q.len() } else { 1..q.len() - 1 };
            for i in ends {
                u[i] = self.nearest(q[i], &curve, self.home(i, q.len())).1;
            }
            pts = self.solve(q, &u)?;
        }
        Some(pts)
    }

    /// 固定參數後對控制點解最小平方；開口的頭尾固定在資料端點。
    fn solve(&self, q: &[P2], u: &[f64]) -> Option<Vec<P2>> {
        let n = self.n;
        let mut a = vec![0.0; n * n];
        let mut b = vec![[0.0; 2]; n];
        for (&q, &u) in q.iter().zip(u) {
            let w = self.weights(u);
            for &(i, wi) in &w {
                b[i] = [b[i][0] + wi * q[0], b[i][1] + wi * q[1]];
                for &(j, wj) in &w {
                    a[i * n + j] += wi * wj;
                }
            }
        }
        let pull = PULL * q.len() as f64 / n as f64;
        let spans = if self.closed { q.len() } else { q.len() - 1 };
        for i in 0..n {
            let at = q[(i as f64 * spans as f64 / self.segments() as f64).round() as usize % q.len()];
            a[i * n + i] += pull;
            b[i] = [b[i][0] + pull * at[0], b[i][1] + pull * at[1]];
        }
        if !self.closed {
            for (f, at) in [(0, q[0]), (n - 1, q[q.len() - 1])] {
                for i in 0..n {
                    let c = a[i * n + f];
                    b[i] = [b[i][0] - c * at[0], b[i][1] - c * at[1]];
                    a[i * n + f] = 0.0;
                    a[f * n + i] = 0.0;
                }
                a[f * n + f] = 1.0;
                b[f] = at;
            }
        }
        solve_spd(n, &a, &b)
    }

    /// 曲線切成折線，每段 `STEPS` 份，含最後一點。
    fn trace(&self, pts: &[P2]) -> Vec<P2> {
        (0..=self.segments() * STEPS)
            .map(|j| {
                let mut p = [0.0; 2];
                for (i, w) in self.weights(j as f64 / STEPS as f64) {
                    p = [p[0] + w * pts[i][0], p[1] + w * pts[i][1]];
                }
                p
            })
            .collect()
    }

    /// 在第 `home` 段與前後各一段找最近點，回傳距離與參數。
    fn nearest(&self, q: P2, curve: &[P2], home: usize) -> (f64, f64) {
        let total = (self.segments() * STEPS) as isize;
        let (first, steps) = ((home * STEPS) as isize, STEPS as isize);
        let mut best = (f64::INFINITY, home as f64);
        for j in first - steps..first + 2 * steps {
            let j = if self.closed { j.rem_euclid(total) } else { j };
            if j < 0 || j >= total {
                continue;
            }
            let (a, b) = (curve[j as usize], curve[j as usize + 1]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let len2 = d[0] * d[0] + d[1] * d[1];
            let t = if len2 > 0.0 {
                (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let e = dist2(q, [a[0] + d[0] * t, a[1] + d[1] * t]);
            if e < best.0 {
                best = (e, (j as f64 + t) / STEPS as f64);
            }
        }
        best
    }
}
