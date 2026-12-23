//! 擬合前處理：等距取樣、平滑、找尖角、判斷直線段。

use super::{Errors, P2};
use geom::sketch::{cross2, dist2};

/// 一段重新取樣的間隔數範圍。
const SAMPLES: (usize, usize) = (32, 800);
/// 超過這個轉角（度）就可能是尖角；兩種尺度都超過才算，避免把雜訊當尖角。
const CORNER: f64 = 30.0;
/// 超過這個轉角（度）時只看小尺度，保留短台階。
const SHARP: f64 = 60.0;
/// 估計方向時每側的取樣間隔數。
const SIDE: usize = 8;

/// 可用弧長查點的折線。
struct Path {
    p: Vec<P2>,
    along: Vec<f64>,
    closed: bool,
}

impl Path {
    fn new(points: &[P2], closed: bool) -> Self {
        let mut p = points.to_vec();
        if closed {
            p.extend(points.first());
        }
        let mut along = vec![0.0];
        let mut total = 0.0;
        for w in p.windows(2) {
            total += dist2(w[0], w[1]);
            along.push(total);
        }
        Self { p, along, closed }
    }

    fn length(&self) -> f64 {
        self.along[self.along.len() - 1]
    }

    fn at(&self, s: f64) -> P2 {
        let s = if self.closed { s.rem_euclid(self.length()) } else { s.clamp(0.0, self.length()) };
        let i = self.along.partition_point(|&a| a <= s).clamp(1, self.p.len() - 1) - 1;
        let (a, b, len) = (self.p[i], self.p[i + 1], self.along[i + 1] - self.along[i]);
        let t = if len > 0.0 { ((s - self.along[i]) / len).clamp(0.0, 1.0) } else { 0.0 };
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    /// 從弧長 `from` 起、長 `len` 一段的平均前進方向（未正規化），比只看兩點不怕雜訊。
    fn direction(&self, from: f64, len: f64) -> P2 {
        let mut d = [0.0; 2];
        for k in 0..=SIDE {
            let q = self.at(from + len * k as f64 / SIDE as f64);
            let w = k as f64 - SIDE as f64 / 2.0;
            d = [d[0] + w * q[0], d[1] + w * q[1]];
        }
        d
    }

    /// 在弧長 `s` 處、每側看 `w` 長的轉角（度）。
    fn turn(&self, s: f64, w: f64) -> f64 {
        let (u, v) = (self.direction(s - w, w), self.direction(s, w));
        cross2(u, v).atan2(u[0] * v[0] + u[1] * v[1]).abs().to_degrees()
    }
}

/// 尖角的點索引，由小到大。
pub(super) fn corners(p: &[P2], closed: bool, tol: f64) -> Vec<usize> {
    let path = Path::new(p, closed);
    let total = path.length();
    let w = (8.0 * tol).min(total / 8.0);
    let mut found: Vec<(f64, usize)> = (0..p.len())
        .filter(|&i| closed || (path.along[i] >= w / 2.0 && total - path.along[i] >= w / 2.0))
        .filter_map(|i| {
            let turn = path.turn(path.along[i], w);
            let real = turn > SHARP || (turn > CORNER && path.turn(path.along[i], 2.0 * w) > CORNER);
            real.then_some((turn, i))
        })
        .collect();
    // 同一個尖角附近會有好幾點超過門檻，只留轉得最多的
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<usize> = Vec::new();
    for (_, i) in found {
        let apart = out.iter().all(|&j| {
            let gap = (path.along[i] - path.along[j]).abs();
            (if closed { gap.min(total - gap) } else { gap }) > w
        });
        if apart {
            out.push(i);
        }
    }
    out.sort_unstable();
    out
}

/// 沿折線等距取樣；封閉時不重複起點，開口時兩端都保留。
pub(super) fn resample(p: &[P2], closed: bool) -> Vec<P2> {
    let path = Path::new(p, closed);
    let n = (4 * p.len()).clamp(SAMPLES.0, SAMPLES.1);
    let count = if closed { n } else { n + 1 };
    (0..count).map(|k| if k == n { p[p.len() - 1] } else { path.at(path.length() * k as f64 / n as f64) }).collect()
}

/// 平滑等距取樣點 `raw`；`source` 是取樣前的折線。開口時兩端不動。
///
/// 每點最多移動 3 倍容差，超過就減少平滑，避免磨掉真正的形狀。
pub(super) fn smooth(raw: &[P2], source: &[P2], closed: bool, tol: f64) -> Vec<P2> {
    let path = Path::new(source, closed);
    let mut edges: Vec<f64> = path.along.windows(2).map(|w| w[1] - w[0]).collect();
    edges.sort_by(f64::total_cmp);
    let step = path.length() / if closed { raw.len() } else { raw.len() - 1 } as f64;
    if step <= 0.0 {
        return raw.to_vec();
    }
    let mut sigma = ((4.0 * tol).max(edges[edges.len() / 2]) / step).min(raw.len() as f64 / 16.0);
    while sigma > 0.5 {
        let once = gaussian(raw, sigma, closed);
        let twice = gaussian(&once, sigma, closed);
        // 加回一次平滑造成的內縮，曲線才不會變小
        let out: Vec<P2> =
            once.iter().zip(&twice).map(|(a, b)| [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]]).collect();
        if out.iter().zip(raw).all(|(a, b)| dist2(*a, *b) <= 3.0 * tol) {
            return out;
        }
        sigma /= 2.0;
    }
    raw.to_vec()
}

/// 高斯平滑，`sigma` 以取樣間隔為單位；開口的兩端以點對稱延伸並保持不動。
fn gaussian(p: &[P2], sigma: f64, closed: bool) -> Vec<P2> {
    let n = p.len() as isize;
    let r = ((3.0 * sigma).ceil() as isize).clamp(1, n - 2);
    let weights: Vec<f64> = (-r..=r).map(|k| (-0.5 * (k as f64 / sigma).powi(2)).exp()).collect();
    let norm: f64 = weights.iter().sum();
    let at = |i: isize| -> P2 {
        let mirror = |end: P2, q: P2| [2.0 * end[0] - q[0], 2.0 * end[1] - q[1]];
        if closed {
            p[i.rem_euclid(n) as usize]
        } else if i < 0 {
            mirror(p[0], p[(-i) as usize])
        } else if i >= n {
            mirror(p[(n - 1) as usize], p[(2 * (n - 1) - i) as usize])
        } else {
            p[i as usize]
        }
    };
    (0..n)
        .map(|i| {
            if !closed && (i == 0 || i == n - 1) {
                return p[i as usize];
            }
            let mut sum = [0.0; 2];
            for (k, w) in (-r..=r).zip(&weights) {
                let q = at(i + k);
                sum = [sum[0] + w * q[0], sum[1] + w * q[1]];
            }
            [sum[0] / norm, sum[1] / norm]
        })
        .collect()
}

/// 最小平方直線：重心與單位方向。
#[derive(Clone, Copy, Debug)]
pub(super) struct StraightLine {
    pub(super) origin: P2,
    pub(super) dir: P2,
}

impl StraightLine {
    pub(super) fn at(&self, t: f64) -> P2 {
        [self.origin[0] + self.dir[0] * t, self.origin[1] + self.dir[1] * t]
    }

    pub(super) fn project(&self, q: P2) -> P2 {
        self.at((q[0] - self.origin[0]) * self.dir[0] + (q[1] - self.origin[1]) * self.dir[1])
    }
}

/// 一段在容差內是直線時回傳那條線。整段往同一側彎的淺弧不算直線。
pub(super) fn straight(run: &[P2], tol: f64) -> Option<StraightLine> {
    let q = resample(run, false);
    let n = q.len() as f64;
    let origin: P2 = std::array::from_fn(|k| q.iter().map(|p| p[k]).sum::<f64>() / n);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in &q {
        let (x, y) = (p[0] - origin[0], p[1] - origin[1]);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    let (sin, cos) = (0.5 * (2.0 * xy).atan2(xx - yy)).sin_cos();
    let dir = [cos, sin];
    let offsets: Vec<f64> = q.iter().map(|p| cross2(dir, [p[0] - origin[0], p[1] - origin[1]])).collect();
    let mut errors = Errors::default();
    offsets.iter().for_each(|h| errors.add(h.abs()));
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let third = offsets.len() / 3;
    let end = offsets.len() - third;
    let bow = mean(&offsets[third..end]) - (mean(&offsets[..third]) + mean(&offsets[end..])) / 2.0;
    (errors.within(tol) && bow.abs() <= 0.5 * tol).then_some(StraightLine { origin, dir })
}
