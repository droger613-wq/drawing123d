//! 折線分段：切開、合併、吸收碎段、微調分段位置。
//!
//! 移植自 SurfaceCraft（版本 e8293d0）的 `crates/sketch/src/chains/segment.rs`，已修改，
//! 來源與授權見 `section_fit/mod.rs`。

use super::primitive::{best, fit_arc_raw, force_line, refit_kind, unit, Ctx, Fit, FLAT, P2};
use super::SectionFitError;
use crate::section_cut::SectionChain;
use geom::sketch::{cross2, dist2, sub2};
use std::collections::HashMap;

/// 每條折線最多擬合的點數，超過就均勻抽稀。
const MAX_SAMPLES: usize = 8000;
/// 切開階段的段數上限，避免雜亂輸入拖垮時間。
const MAX_PIECES: usize = 1500;
/// 快速判斷時最多用幾個點。
const FIT_SAMPLES: usize = 256;

/// 折線的取樣點；封閉時首尾循環，最後一點不重複第一點。
pub(super) struct Samples {
    pub(super) q: Vec<P2>,
    pub(super) closed: bool,
}

impl Samples {
    pub(super) fn at(&self, i: usize) -> P2 {
        let m = self.q.len();
        if m == 0 {
            return [0.0, 0.0];
        }
        let k = if self.closed { i % m } else { i.min(m - 1) };
        self.q.get(k).copied().unwrap_or([0.0, 0.0])
    }

    /// 第 `s ..= s + len` 點。
    pub(super) fn pts(&self, s: usize, len: usize) -> Vec<P2> {
        (s..=s + len).map(|i| self.at(i)).collect()
    }

    /// 同上，但抽稀到約 `FIT_SAMPLES` 點（保留兩端），供快速判斷。
    fn pts_fit(&self, s: usize, len: usize) -> Vec<P2> {
        if len < FIT_SAMPLES {
            return self.pts(s, len);
        }
        let stride = len.div_ceil(FIT_SAMPLES - 1);
        let mut v: Vec<P2> = (0..len).step_by(stride).map(|k| self.at(s + k)).collect();
        v.push(self.at(s + len));
        v
    }

    pub(super) fn length(&self, s: usize, len: usize) -> f64 {
        let v = self.pts(s, len);
        v.windows(2).map(|w| dist2(w[0], w[1])).sum()
    }

    fn norm_start(&self, s: usize) -> usize {
        if self.closed && !self.q.is_empty() { s % self.q.len() } else { s }
    }
}

/// 由同一個圖元描述的一段取樣點 `s ..= s + len`。
#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub(super) s: usize,
    pub(super) len: usize,
    pub(super) fit: Fit,
    pub(super) arc: bool,
}

/// 離 `s ..= s + len` 弦線最遠的點的偏移量（1 ..= len − 1）。
fn far_from_chord(sm: &Samples, s: usize, len: usize) -> usize {
    let (a, b) = (sm.at(s), sm.at(s + len));
    let d = unit(sub2(b, a));
    let far = (1..len)
        .map(|k| {
            let p = sm.at(s + k);
            (k, d.map_or_else(|| dist2(p, a), |d| cross2(sub2(p, a), d).abs()))
        })
        .max_by(|x, y| x.1.total_cmp(&y.1))
        .map_or(len / 2, |(k, _)| k);
    far.clamp(1, len.saturating_sub(1).max(1))
}

/// 遞迴切開，直到每段都是容差內的直線或圓弧。
fn split(sm: &Samples, ctx: &Ctx) -> Vec<Piece> {
    let m = sm.q.len();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    if sm.closed {
        let far = (1..m)
            .max_by(|&a, &b| dist2(sm.at(a), sm.at(0)).total_cmp(&dist2(sm.at(b), sm.at(0))))
            .unwrap_or(m / 2)
            .clamp(1, m.saturating_sub(1).max(1));
        stack.push((far, m - far));
        stack.push((0, far));
    } else {
        stack.push((0, m.saturating_sub(1)));
    }
    let mut out: Vec<Piece> = Vec::new();
    while let Some((s, len)) = stack.pop() {
        let pts = sm.pts_fit(s, len);
        if let Some((fit, arc)) = best(&pts, ctx) {
            out.push(Piece { s, len, fit, arc });
            continue;
        }
        if len <= 1 || out.len() + stack.len() >= MAX_PIECES {
            out.push(Piece { s, len, fit: force_line(&pts), arc: false });
            continue;
        }
        let k = far_from_chord(sm, s, len);
        stack.push((sm.norm_start(s + k), len - k));
        stack.push((s, k));
    }
    out
}

/// 相鄰兩段合起來仍是同一圖元時合併，每次挑誤差最小的一對。
pub(super) fn merge(sm: &Samples, ctx: &Ctx, mut pieces: Vec<Piece>) -> Vec<Piece> {
    let m = sm.q.len();
    let mut cache: HashMap<(usize, usize), Option<(Fit, bool)>> = HashMap::new();
    loop {
        let n = pieces.len();
        if n < 2 {
            break;
        }
        let pairs = match (sm.closed, n) {
            (true, 2) => 1,
            (true, n) => n,
            (false, n) => n - 1,
        };
        let mut pick: Option<(usize, usize, usize, Fit, bool)> = None;
        for i in 0..pairs {
            let j = (i + 1) % n;
            let (Some(a), Some(b)) = (pieces.get(i), pieces.get(j)) else { continue };
            let len = a.len + b.len;
            if sm.closed && len > m {
                continue;
            }
            let key = (a.s, len);
            let res = *cache.entry(key).or_insert_with(|| best(&sm.pts_fit(a.s, len), ctx));
            if let Some((fit, arc)) = res
                && pick.is_none_or(|p| fit.rms < p.3.rms)
            {
                pick = Some((i, j, len, fit, arc));
            }
        }
        let Some((i, j, len, fit, arc)) = pick else { break };
        if let Some(p) = pieces.get_mut(i) {
            *p = Piece { s: p.s, len, fit, arc };
        }
        pieces.remove(j);
    }
    pieces
}

/// 短於 4 倍容差的段併入合起來誤差較小的鄰段。
fn absorb_tiny(sm: &Samples, ctx: &Ctx, pieces: &mut Vec<Piece>) {
    let min_len = 4.0 * ctx.tol;
    loop {
        let n = pieces.len();
        if n < 2 {
            return;
        }
        let Some((i, l)) =
            pieces.iter().enumerate().map(|(i, p)| (i, sm.length(p.s, p.len))).min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            return;
        };
        if l >= min_len {
            return;
        }
        let Some(tiny) = pieces.get(i).copied() else { return };
        let mut options: Vec<(usize, Piece, f64)> = Vec::new();
        let prev = (sm.closed || i > 0).then(|| (i + n - 1) % n);
        let next = (sm.closed || i + 1 < n).then(|| (i + 1) % n);
        for (nb, before) in [(prev, true), (next, false)] {
            let Some(nb) = nb else { continue };
            let Some(o) = pieces.get(nb).copied() else { continue };
            let (s, len) = if before { (o.s, o.len + tiny.len) } else { (tiny.s, tiny.len + o.len) };
            if sm.closed && len > sm.q.len() {
                continue;
            }
            if let Some(fit) = refit_kind(&sm.pts(s, len), o.arc) {
                let cost = fit.rms * fit.rms * (len + 1) as f64;
                options.push((nb, Piece { s: sm.norm_start(s), len, fit, arc: o.arc }, cost));
            }
        }
        let Some((nb, merged, _)) = options.into_iter().min_by(|a, b| a.2.total_cmp(&b.2)) else { return };
        if let Some(slot) = pieces.get_mut(nb) {
            *slot = merged;
        }
        pieces.remove(i);
    }
}

/// 移動每個分段位置，讓兩側重新擬合後的平方誤差最小。
fn refine(sm: &Samples, pieces: &mut [Piece]) {
    const W: usize = 8;
    let m = sm.q.len();
    for _ in 0..3 {
        let n = pieces.len();
        if n < 2 {
            return;
        }
        let pairs = if sm.closed { n } else { n - 1 };
        let mut changed = false;
        for i in 0..pairs {
            let j = (i + 1) % n;
            let (Some(a), Some(b)) = (pieces.get(i).copied(), pieces.get(j).copied()) else { continue };
            let total = a.len + b.len;
            if total < 4 {
                continue;
            }
            let lo = 2.max(a.len.saturating_sub(W));
            let hi = (total - 2).min(a.len + W);
            let cost = |la: usize| -> f64 {
                match (refit_kind(&sm.pts(a.s, la), a.arc), refit_kind(&sm.pts(a.s + la, total - la), b.arc)) {
                    (Some(fa), Some(fb)) => {
                        fa.rms * fa.rms * (la + 1) as f64 + fb.rms * fb.rms * (total - la + 1) as f64
                    }
                    _ => f64::INFINITY,
                }
            };
            let costs: Vec<(usize, f64)> = (lo..=hi).map(|la| (la, cost(la))).collect();
            let Some((la, c)) = costs.into_iter().min_by(|x, y| x.1.total_cmp(&y.1)) else { continue };
            if la != a.len && c.is_finite() {
                if let Some(p) = pieces.get_mut(i) {
                    p.len = la;
                }
                if let Some(p) = pieces.get_mut(j) {
                    p.s = if sm.closed { (a.s + la) % m } else { a.s + la };
                    p.len = total - la;
                }
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// 用全部取樣點重新擬合每段；圓弧擬合不出來就改成直線。
pub(super) fn refit_pieces(sm: &Samples, pieces: &mut [Piece]) {
    for p in pieces.iter_mut() {
        let pts = sm.pts(p.s, p.len);
        if let Some(f) = refit_kind(&pts, p.arc) {
            p.fit = f;
        } else {
            p.arc = false;
            p.fit = force_line(&pts);
        }
    }
}

/// 去掉重複點並限制點數；不能擬合時回傳原因。
pub(super) fn clean(chain: &SectionChain) -> Result<Samples, SectionFitError> {
    if chain.points.iter().flatten().any(|v| !v.is_finite()) {
        return Err(SectionFitError::NotFinite);
    }
    let mut q: Vec<P2> = Vec::with_capacity(chain.points.len());
    for p in &chain.points {
        if q.last().is_none_or(|l| dist2(*l, *p) > 1e-9) {
            q.push(*p);
        }
    }
    let mut closed = chain.closed;
    if closed
        && q.len() > 1
        && let (Some(a), Some(b)) = (q.first().copied(), q.last().copied())
        && dist2(a, b) <= 1e-9
    {
        q.pop();
    }
    if closed && q.len() < 4 {
        closed = false;
    }
    if q.len() > MAX_SAMPLES {
        let stride = q.len().div_ceil(MAX_SAMPLES);
        let last = q.last().copied();
        let mut t: Vec<P2> = q.iter().step_by(stride).copied().collect();
        if !closed
            && let Some(l) = last
            && t.last() != Some(&l)
        {
            t.push(l);
        }
        q = t;
    }
    if q.len() < 2 {
        return Err(SectionFitError::TooShort);
    }
    Ok(Samples { q, closed })
}

fn extent(q: &[P2]) -> f64 {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in q {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    dist2(lo, hi)
}

/// 把一條折線分成直線段與圓弧段。
pub(super) fn segment(chain: &SectionChain, tol: f64) -> Result<(Samples, Vec<Piece>), SectionFitError> {
    let sm = clean(chain)?;
    let ctx = Ctx { tol, rmax: 20.0 * extent(&sm.q).max(1.0) };
    if sm.length(0, sm.q.len() - 1) < 4.0 * tol {
        return Err(SectionFitError::TooShort);
    }
    let mut pieces = split(&sm, &ctx);
    for _ in 0..4 {
        let before = pieces.len();
        pieces = merge(&sm, &ctx, pieces);
        absorb_tiny(&sm, &ctx, &mut pieces);
        refine(&sm, &mut pieces);
        refit_pieces(&sm, &mut pieces);
        // 分段位置移動過：變平的圓弧改成直線，鄰段可能又能合併
        let mut flat = false;
        for p in pieces.iter_mut().filter(|p| p.arc && p.fit.sagitta <= FLAT * tol) {
            flat = true;
            p.arc = false;
        }
        if flat {
            refit_pieces(&sm, &mut pieces);
        }
        if !flat && pieces.len() == before {
            break;
        }
    }
    // 封閉折線只剩一段直線，其實是圓
    if sm.closed
        && pieces.len() == 1
        && let Some(p) = pieces.first_mut()
        && !p.arc
    {
        let all = sm.pts(0, sm.q.len());
        let f = fit_arc_raw(&all).ok_or(SectionFitError::NotFitted)?;
        *p = Piece { s: 0, len: sm.q.len(), fit: f, arc: true };
    }
    Ok((sm, pieces))
}
