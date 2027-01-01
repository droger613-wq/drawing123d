//! NURBS 曲線與曲面的資料、求值與草圖轉換（純 L0）。
//! 座標存「未乘權重」的直角座標，權重另存；曲面 u 沿斷面、v 沿前進方向。
//! 本模組不依賴 curvo、nalgebra；這些只會出現在 `nurbs` 套件內。
use crate::sketch::{dist2, profile_chains, sample_entity, spline_beziers};
use crate::{SketchEntity, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, TAU};

mod follow;
mod lines;
mod patches;
pub use lines::pulled_lines;
pub use patches::{joined, patch_mesh, pulled};
pub(crate) use patches::straight;

pub const NURBS_TOL: f64 = 1e-6;
/// 多圖元輪廓取樣時，每個全圓的分段數。圓弧的取樣誤差約為 r(1 - cos(π / 段數))，128 段時 r = 50 mm 約 0.03 mm。
const LOOP_SEGS: usize = 128;
/// 圖元首尾相接的判定距離（草圖單位 mm），和 `profile_chains` 相同。
const LOOP_JOIN_TOL: f64 = 1e-4;
/// 節點相等的判定。節點由我們的建構函式產生，容差只需吸收浮點誤差。
const KNOT_EPS: f64 = 1e-12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NurbsCurveData {
    pub degree: u32,
    pub knots: Vec<f64>,
    pub points: Vec<Vec3>,
    pub weights: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NurbsSurfaceData {
    pub degree_u: u32,
    pub degree_v: u32,
    pub knots_u: Vec<f64>,
    pub knots_v: Vec<f64>,
    pub count_u: u32,
    pub count_v: u32,
    /// 長度 count_u × count_v，索引 `i * count_v + j`。
    pub points: Vec<Vec3>,
    pub weights: Vec<f64>,
    /// 在轉折處分成各自獨立的面（平的就是平面），不是整片一個面。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split: bool,
}

/// 找參數所在的節點區間；`n` 為控制點數。
fn find_span(n: usize, p: usize, t: f64, k: &[f64]) -> usize {
    if t >= k[n] {
        return n - 1;
    }
    if t <= k[p] {
        return p;
    }
    let (mut lo, mut hi) = (p, n);
    let mut mid = (lo + hi) / 2;
    while t < k[mid] || t >= k[mid + 1] {
        if t < k[mid] {
            hi = mid;
        } else {
            lo = mid;
        }
        mid = (lo + hi) / 2;
    }
    mid
}

fn basis(span: usize, t: f64, p: usize, k: &[f64]) -> Vec<f64> {
    let mut n = vec![0.0; p + 1];
    let (mut left, mut right) = (vec![0.0; p + 1], vec![0.0; p + 1]);
    n[0] = 1.0;
    for j in 1..=p {
        left[j] = t - k[span + 1 - j];
        right[j] = k[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let temp = n[r] / (right[r + 1] + left[j - r]);
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    n
}

fn bad(what: &str, msg: &str) -> String {
    format!("{what}資料不正確：{msg}")
}

/// 單一方向的次數、節點檢查；回傳 Ok 表示次數與節點都合法。
fn check_axis(degree: u32, count: usize, knots: &[f64], what: &str) -> Result<(), String> {
    let p = degree as usize;
    if p < 1 {
        return Err(bad(what, "次數至少為 1"));
    }
    if count <= p {
        return Err(bad(what, "控制點數必須大於次數"));
    }
    if knots.len() != count + p + 1 {
        return Err(bad(what, "節點數量與控制點數、次數不符"));
    }
    if knots.iter().any(|k| !k.is_finite()) {
        return Err(bad(what, "節點含有非有限數值"));
    }
    if knots.windows(2).any(|w| w[1] < w[0]) {
        return Err(bad(what, "節點必須不遞減"));
    }
    let (a, b) = (knots[0], knots[knots.len() - 1]);
    let head_ok = (0..=p).all(|i| (knots[i] - a).abs() <= NURBS_TOL);
    let tail_ok = (count..knots.len()).all(|i| (knots[i] - b).abs() <= NURBS_TOL);
    if !head_ok || !tail_ok {
        return Err(bad(what, "節點首尾未夾緊"));
    }
    Ok(())
}

fn check_points_weights(points: &[Vec3], weights: &[f64], what: &str) -> Result<(), String> {
    if weights.len() != points.len() {
        return Err(bad(what, "權重數量與控制點數量不符"));
    }
    if points.iter().any(|p| p.iter().any(|v| !v.is_finite())) {
        return Err(bad(what, "控制點含有非有限數值"));
    }
    if weights.iter().any(|w| !(w.is_finite() && *w > 0.0)) {
        return Err(bad(what, "權重必須為正的有限數值"));
    }
    Ok(())
}

fn dist(a: Vec3, b: Vec3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn z3(p: Vec2) -> Vec3 {
    [p[0], p[1], 0.0]
}

/// 半徑 r、起角 a0、掃角 sweep 的有理二次圓弧（每段不超過 90°）。
/// `full` 為整圓時，把最後一點設成與第一點完全相同，讓曲線首尾重合。
fn arc_curve(c: Vec2, r: f64, a0: f64, sweep: f64, full: bool) -> NurbsCurveData {
    let n = ((sweep / FRAC_PI_2 - 1e-9).ceil() as usize).max(1);
    let d = sweep / n as f64;
    let w = (d / 2.0).cos();
    let on = |a: f64| [c[0] + r * a.cos(), c[1] + r * a.sin(), 0.0];
    let mut points = vec![on(a0)];
    let mut weights = vec![1.0];
    for i in 0..n {
        let am = a0 + (i as f64 + 0.5) * d;
        points.push([c[0] + (r / w) * am.cos(), c[1] + (r / w) * am.sin(), 0.0]);
        weights.push(w);
        points.push(on(a0 + (i as f64 + 1.0) * d));
        weights.push(1.0);
    }
    if full {
        let last = points.len() - 1;
        points[last] = points[0];
    }
    let mut knots = vec![0.0; 3];
    for i in 1..n {
        let t = i as f64 / n as f64;
        knots.push(t);
        knots.push(t);
    }
    knots.extend([1.0, 1.0, 1.0]);
    NurbsCurveData { degree: 2, knots, points, weights }
}

/// 齊次座標的控制點 (x·w, y·w, z·w, w)。升次與插入節點都是控制點的線性組合，
/// 在齊次座標上做，有理曲線（圓弧）的權重才會正確跟著變。
type HPoint = [f64; 4];

/// 曲線的弧長取樣表（參數、座標、累積長度），用來依「弧長比例」找點與參數。
struct ArcTable {
    ts: Vec<f64>,
    pts: Vec<Vec3>,
    cum: Vec<f64>,
}

impl ArcTable {
    fn total(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    /// 弧長比例 `f`（0..1）所在的取樣區間與區間內的比例。
    fn locate(&self, f: f64) -> (usize, f64) {
        let target = f.clamp(0.0, 1.0) * self.total();
        let i = self.cum.partition_point(|&c| c < target).clamp(1, self.cum.len() - 1);
        let (c0, c1) = (self.cum[i - 1], self.cum[i]);
        let w = if c1 > c0 { ((target - c0) / (c1 - c0)).clamp(0.0, 1.0) } else { 0.0 };
        (i - 1, w)
    }

    fn point_at(&self, f: f64) -> Vec3 {
        let (i, w) = self.locate(f);
        let (a, b) = (self.pts[i], self.pts[i + 1]);
        [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w, a[2] + (b[2] - a[2]) * w]
    }

    fn param_at(&self, f: f64) -> f64 {
        let (i, w) = self.locate(f);
        self.ts[i] + (self.ts[i + 1] - self.ts[i]) * w
    }
}

fn to_homogeneous(c: &NurbsCurveData) -> Vec<HPoint> {
    c.points.iter().zip(&c.weights).map(|(p, w)| [p[0] * w, p[1] * w, p[2] * w, *w]).collect()
}

/// t·a + (1-t)·b（齊次座標）
fn lerp_h(a: HPoint, b: HPoint, t: f64) -> HPoint {
    std::array::from_fn(|k| t * a[k] + (1.0 - t) * b[k])
}

/// 在 `u` 插入一個節點（Piegl & Tiller A5.1）。`u` 必須在定義域內部；回傳新的節點與控制點。
fn insert_knot(p: usize, knots: &[f64], pts: &[HPoint], u: f64) -> Option<(Vec<f64>, Vec<HPoint>)> {
    // 所在區間 k 滿足 U[k] <= u < U[k+1]；重複節點時取最後一個，新節點接在它後面
    let k = (0..knots.len() - 1).rev().find(|&i| knots[i] <= u && u < knots[i + 1])?;
    if k < p {
        return None;
    }
    let n = pts.len();
    let mut q = Vec::with_capacity(n + 1);
    for i in 0..=n {
        if i + p <= k {
            q.push(pts[i]);
        } else if i <= k {
            let denom = knots[i + p] - knots[i];
            if !(denom > 0.0) {
                return None;
            }
            let alpha = (u - knots[i]) / denom;
            q.push(lerp_h(pts[i], pts[i - 1], alpha));
        } else {
            q.push(pts[i - 1]);
        }
    }
    let mut new_knots = knots[..=k].to_vec();
    new_knots.push(u);
    new_knots.extend_from_slice(&knots[k + 1..]);
    Some((new_knots, q))
}

/// 白恩斯坦段升一次（q → q+1 次）：端點不動，中間的控制點依 i/(q+1) 混合（Piegl & Tiller A5.9 的單段版本）。
fn elevate_bezier_once(b: &[HPoint]) -> Vec<HPoint> {
    let q = b.len() - 1;
    let mut out = Vec::with_capacity(q + 2);
    out.push(b[0]);
    for i in 1..=q {
        out.push(lerp_h(b[i - 1], b[i], i as f64 / (q + 1) as f64));
    }
    out.push(b[q]);
    out
}

/// 掃掠的接觸判定與對位。路徑的一端要落在斷面所在的平面上（距離不超過 `tol`）才算接觸。
/// 接觸的那一端當作掃掠起點：只有終點接觸時路徑會反向。斷面保持草圖原來的位置，整條路徑平移，
/// 讓起點落在斷面中心；這樣實體出現在斷面畫的地方，路徑的形狀不變。
/// `origin` 與 `normal` 是斷面平面的原點與法向（世界座標），`tol` 的單位是 mm。
pub fn attach_sweep(
    profile: &NurbsCurveData,
    path: &NurbsCurveData,
    origin: Vec3,
    normal: Vec3,
    tol: f64,
) -> Result<(NurbsCurveData, NurbsCurveData), String> {
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if !(len > 1e-12) {
        return Err("斷面平面的法向量無效".into());
    }
    let n = [normal[0] / len, normal[1] / len, normal[2] / len];
    let dist_to_plane = |p: Vec3| {
        let d = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
        (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).abs()
    };
    let (t0, t1) = path.domain();
    let (s0, s1) = (path.eval(t0), path.eval(t1));
    let (start, path_out) = if dist_to_plane(s0) <= tol {
        (s0, path.clone())
    } else if dist_to_plane(s1) <= tol {
        (s1, path.reversed())
    } else {
        return Err("路徑沒有接觸到斷面所在的面".into());
    };
    // 路徑起點平移到斷面中心：斷面不動，中心線從斷面中心開始，實體才會對齊草圖
    let c = profile_center(profile);
    let d = [c[0] - start[0], c[1] - start[1], c[2] - start[2]];
    let m = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, d[0], d[1], d[2], 1.0];
    Ok((profile.clone(), path_out.transformed(&m)))
}

/// 一張草圖：圖元與它在世界裡的位置。
pub type Placed<'a> = (&'a [SketchEntity], &'a glam::DMat4);

/// 兩張草圖的掃掠：封閉的當斷面、開放的當路徑，同開同閉時第一張是斷面。
/// 路徑有轉角或繞一圈時在這裡算好；單一條線的路徑回傳 `None`，照原本的掃掠。
pub fn sweep_around(first: Placed, second: Placed, tol: f64) -> Result<Option<NurbsSurfaceData>, String> {
    let closed = |s: Placed| follow::in_order(s.0).is_some_and(|(_, closed)| closed);
    let (profile, path) = if !closed(first) && closed(second) { (second, first) } else { (first, second) };
    if matches!(path.0, [only] if !matches!(only, SketchEntity::Circle { .. })) {
        return Ok(None);
    }
    let curve = joined(profile.0)?.transformed(&profile.1.to_cols_array());
    let plane = (profile.1.transform_point3(glam::DVec3::ZERO), profile.1.transform_vector3(glam::DVec3::Z));
    let s = follow::follow(&curve, plane, path.0, path.1, tol)?;
    s.validate()?;
    Ok(Some(s))
}

/// 斷面的中心：控制點的平均；閉合曲線不計入與起點重複的終點。對多邊形（控制點即頂點）與圓都是精確中心。
fn profile_center(c: &NurbsCurveData) -> Vec3 {
    let mut pts = c.points.as_slice();
    if c.is_closed() && pts.len() > 1 {
        pts = &pts[..pts.len() - 1];
    }
    let k = pts.len() as f64;
    let mut sum = [0.0; 3];
    for p in pts {
        for i in 0..3 {
            sum[i] += p[i] / k;
        }
    }
    sum
}

impl NurbsCurveData {
    pub fn validate(&self) -> Result<(), String> {
        check_axis(self.degree, self.points.len(), &self.knots, "曲線")?;
        check_points_weights(&self.points, &self.weights, "曲線")
    }

    pub fn domain(&self) -> (f64, f64) {
        let p = self.degree as usize;
        (self.knots[p], self.knots[self.points.len()])
    }

    pub fn eval(&self, t: f64) -> Vec3 {
        let p = self.degree as usize;
        let n = self.points.len();
        let span = find_span(n, p, t, &self.knots);
        let nb = basis(span, t, p, &self.knots);
        let mut acc = [0.0; 3];
        let mut wsum = 0.0;
        for (r, nr) in nb.iter().enumerate() {
            let idx = span - p + r;
            let w = nr * self.weights[idx];
            for k in 0..3 {
                acc[k] += w * self.points[idx][k];
            }
            wsum += w;
        }
        [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum]
    }

    pub fn is_closed(&self) -> bool {
        match (self.points.first(), self.points.last()) {
            (Some(a), Some(b)) => dist(*a, *b) < NURBS_TOL,
            _ => false,
        }
    }

    pub fn reversed(&self) -> Self {
        let points: Vec<Vec3> = self.points.iter().rev().copied().collect();
        let weights: Vec<f64> = self.weights.iter().rev().copied().collect();
        let (a, b) = (self.knots[0], self.knots[self.knots.len() - 1]);
        let knots: Vec<f64> = self.knots.iter().rev().map(|k| a + b - k).collect();
        Self { degree: self.degree, knots, points, weights }
    }

    /// 閉合曲線換起點：新曲線從原曲線參數 `t` 的位置開始、繞一圈回到同一點，形狀完全不變。
    /// 做法是在 `t` 插入節點到重數等於次數（曲線剛好經過一個控制點），再從那個控制點把環接回來；
    /// 原本的起點因此變成重數為次數的節點（C0），其餘節點保持原有的連續性。
    /// 新曲線的定義域起點是 `t`，長度和原本相同。
    pub fn with_start_at(&self, t: f64) -> Result<Self, String> {
        self.validate()?;
        if !self.is_closed() {
            return Err(bad("曲線", "只有封閉曲線可以換起點"));
        }
        let p = self.degree as usize;
        let (a, b) = self.domain();
        if (t - a).abs() <= KNOT_EPS || (t - b).abs() <= KNOT_EPS {
            return Ok(self.clone());
        }
        if !(t > a && t < b) {
            return Err(bad("曲線", "新起點必須在定義域內"));
        }
        let mut knots = self.knots.clone();
        let mut pts = to_homogeneous(self);
        let mult = knots.iter().filter(|&&x| (x - t).abs() <= KNOT_EPS).count();
        for _ in mult..p {
            let (k2, p2) = insert_knot(p, &knots, &pts, t).ok_or("換起點失敗：無法插入節點")?;
            knots = k2;
            pts = p2;
        }
        // t 的第一個節點位置 s：曲線在 t 的點就是第 s-1 個控制點
        let s = knots.iter().position(|&x| (x - t).abs() <= KNOT_EPS).ok_or("換起點失敗：找不到插入的節點")?;
        if s == 0 || s > pts.len() {
            return Err(bad("曲線", "換起點時節點位置不正確"));
        }
        let idx = s - 1;
        let n = pts.len() - 1;
        // 接回來：idx..=n 接 1..=idx（首尾是同一個點，只留一份）
        let mut new_pts: Vec<HPoint> = pts[idx..=n].to_vec();
        new_pts.extend_from_slice(&pts[1..=idx]);
        // 內部節點（去掉兩端各 p+1 個夾持節點）依落在 t 前或後分開
        let interior = &knots[p + 1..knots.len() - p - 1];
        let after: Vec<f64> = interior.iter().copied().filter(|&k| k > t + KNOT_EPS).collect();
        let before: Vec<f64> = interior.iter().copied().filter(|&k| k < t - KNOT_EPS).collect();
        let len = b - a;
        let mut new_knots: Vec<f64> = Vec::with_capacity(new_pts.len() + p + 1);
        new_knots.extend(std::iter::repeat_n(t, p + 1));
        new_knots.extend(after);
        new_knots.extend(std::iter::repeat_n(b, p));
        new_knots.extend(before.iter().map(|k| k + len));
        new_knots.extend(std::iter::repeat_n(t + len, p + 1));
        let weights: Vec<f64> = new_pts.iter().map(|h| h[3]).collect();
        let points: Vec<Vec3> = new_pts.iter().map(|h| [h[0] / h[3], h[1] / h[3], h[2] / h[3]]).collect();
        let res = Self { degree: self.degree, knots: new_knots, points, weights };
        res.validate()?;
        Ok(res)
    }

    /// 沿曲線密集取樣的弧長表：回傳各取樣點的（參數、座標、累積長度）。
    fn arc_table(&self, m: usize) -> ArcTable {
        let (a, b) = self.domain();
        let mut ts = Vec::with_capacity(m + 1);
        let mut pts = Vec::with_capacity(m + 1);
        let mut cum = Vec::with_capacity(m + 1);
        let mut acc = 0.0;
        for i in 0..=m {
            let t = a + (b - a) * i as f64 / m as f64;
            let p = self.eval(t);
            if let Some(q) = pts.last() {
                acc += dist(*q, p);
            }
            ts.push(t);
            pts.push(p);
            cum.push(acc);
        }
        ArcTable { ts, pts, cum }
    }

    /// 把閉合曲線的起點換到最適合對齊 `reference` 的位置，放樣時才不會扭轉。
    ///
    /// 兩條曲線都沿弧長均勻取樣，扣掉各自的質心後比較對應點的距離平方和，挑最小的起點位置。
    /// 這樣矩形（起點在左下角）配圓時，圓的起點會移到左下角方向，四個角各對一段四分之一圓弧。
    /// 本來就對齊（含起點位置相等的對稱情形）時原樣回傳，不做多餘的改動。
    /// 其中一條不是封閉曲線時原樣回傳。
    pub fn aligned_start_to(&self, reference: &Self) -> Result<Self, String> {
        const N: usize = 64;
        const M: usize = 1024;
        if !(self.is_closed() && reference.is_closed()) {
            return Ok(self.clone());
        }
        let (rt, ct) = (reference.arc_table(M), self.arc_table(M));
        if !(rt.total() > 1e-9 && ct.total() > 1e-9) {
            return Ok(self.clone());
        }
        let mean = |v: &[Vec3]| -> Vec3 {
            let mut c = [0.0; 3];
            for p in v {
                for k in 0..3 {
                    c[k] += p[k];
                }
            }
            [c[0] / v.len() as f64, c[1] / v.len() as f64, c[2] / v.len() as f64]
        };
        let ref_pts: Vec<Vec3> = (0..N).map(|i| rt.point_at(i as f64 / N as f64)).collect();
        let rc = mean(&ref_pts);
        let score = |s: f64| -> f64 {
            let pts: Vec<Vec3> = (0..N).map(|i| ct.point_at((s + i as f64 / N as f64).fract())).collect();
            let c = mean(&pts);
            pts.iter()
                .zip(&ref_pts)
                .map(|(p, r)| (0..3).map(|k| ((p[k] - c[k]) - (r[k] - rc[k])).powi(2)).sum::<f64>())
                .sum()
        };
        let steps = N * 4;
        let (mut best_s, mut best) = (0.0, score(0.0));
        let at_zero = best;
        for k in 1..steps {
            let s = k as f64 / steps as f64;
            let v = score(s);
            if v < best {
                (best_s, best) = (s, v);
            }
        }
        // 粗搜之後在最佳點兩側細搜
        let coarse = 1.0 / steps as f64;
        for j in -16i32..=16 {
            let s = (best_s + coarse * j as f64 / 16.0).rem_euclid(1.0);
            let v = score(s);
            if v < best {
                (best_s, best) = (s, v);
            }
        }
        // 目前起點已經夠好（或同樣好）就不動
        if at_zero <= best * (1.0 + 1e-6) + 1e-9 || best_s < 1e-6 || best_s > 1.0 - 1e-6 {
            return Ok(self.clone());
        }
        self.with_start_at(ct.param_at(best_s))
    }

    /// 升次到 `target`，形狀不變（同一條曲線，只是用更高的次數表示）。
    /// 放樣時圓弧（二次）和多邊形（一次）要先升到同一次數；有理曲線在齊次座標上升次，權重跟著變。
    pub fn elevated(&self, target: u32) -> Result<Self, String> {
        self.validate()?;
        if target < self.degree {
            return Err(bad("曲線", "不能把次數降低"));
        }
        if target == self.degree {
            return Ok(self.clone());
        }
        let p = self.degree as usize;
        let nt = target as usize;
        let (a, b) = self.domain();
        let mut knots = self.knots.clone();
        let mut pts = to_homogeneous(self);
        // 內部節點的重數先補到 p，讓每一段都是白恩斯坦段（相鄰段共用一個端點）
        let mut interior: Vec<f64> = Vec::new();
        for &u in &knots {
            let inside = u > a + KNOT_EPS && u < b - KNOT_EPS;
            let new_value = interior.last().map_or(true, |&last| (u - last).abs() > KNOT_EPS);
            if inside && new_value {
                interior.push(u);
            }
        }
        for &u in &interior {
            let mult = knots.iter().filter(|&&x| (x - u).abs() <= KNOT_EPS).count();
            for _ in mult..p {
                let (k2, p2) = insert_knot(p, &knots, &pts, u).ok_or("升次失敗：無法插入節點")?;
                knots = k2;
                pts = p2;
            }
        }
        if (pts.len() - 1) % p != 0 {
            return Err(bad("曲線", "升次時段數與控制點數不符"));
        }
        // 每一段各自升次；相鄰段共用的端點只保留一次
        let segs = (pts.len() - 1) / p;
        let mut out: Vec<HPoint> = Vec::with_capacity(segs * nt + 1);
        for j in 0..segs {
            let mut seg = pts[j * p..=j * p + p].to_vec();
            for _ in self.degree..target {
                seg = elevate_bezier_once(&seg);
            }
            out.extend_from_slice(if j == 0 { &seg[..] } else { &seg[1..] });
        }
        // 新節點：端點重數 target+1，內部節點重數 target（白恩斯坦形式）
        let mut new_knots = vec![a; nt + 1];
        for &u in &interior {
            new_knots.extend(std::iter::repeat_n(u, nt));
        }
        new_knots.extend(std::iter::repeat_n(b, nt + 1));
        let weights: Vec<f64> = out.iter().map(|h| h[3]).collect();
        let points: Vec<Vec3> = out.iter().map(|h| [h[0] / h[3], h[1] / h[3], h[2] / h[3]]).collect();
        let res = Self { degree: target, knots: new_knots, points, weights };
        res.validate()?;
        Ok(res)
    }

    /// 欄主序的 4×4 仿射矩陣（和 `glam::DMat4::to_cols_array` 相同）。
    /// 只作用在控制點上：有理曲線的仿射變換等同於變換控制點。
    pub fn transformed(&self, m: &[f64; 16]) -> Self {
        let points = self
            .points
            .iter()
            .map(|p| {
                [
                    m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
                    m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
                    m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
                ]
            })
            .collect();
        Self { degree: self.degree, knots: self.knots.clone(), points, weights: self.weights.clone() }
    }

    /// 掃掠用的斷面或路徑：一個圖元照 `from_entity`；多個圖元必須首尾相接成一個封閉輪廓（例如矩形的四條線）。
    /// 多圖元時每個圖元取樣成折線再接起來，結果是次數 1 的閉合折線。弧與圓只是近似，不是精確的圓弧。
    pub fn from_profile_entities(ents: &[SketchEntity]) -> Result<Self, String> {
        match ents {
            [] => Err("草圖沒有圖元".into()),
            [only] => Self::from_entity(only),
            _ => Self::from_closed_loop(ents),
        }
    }

    fn from_closed_loop(ents: &[SketchEntity]) -> Result<Self, String> {
        const NOT_LOOP: &str = "多個圖元必須首尾相接成一個封閉輪廓";
        // `profile_chains` 把首尾相接的圖元依順序排好；只有一條封閉鏈且包含全部圖元才接受
        let chains = profile_chains(ents);
        let [chain] = chains.as_slice() else { return Err(NOT_LOOP.into()) };
        if chain.len() != ents.len() {
            return Err(NOT_LOOP.into());
        }
        let mut pts = sample_entity(&chain[0], LOOP_SEGS);
        for e in &chain[1..] {
            let s = sample_entity(e, LOOP_SEGS);
            let last = pts[pts.len() - 1];
            // 方向與前一段不同就反過來接；兩端都接不上代表輪廓不連續
            if dist2(last, s[0]) < LOOP_JOIN_TOL {
                pts.extend_from_slice(&s[1..]);
            } else if dist2(last, s[s.len() - 1]) < LOOP_JOIN_TOL {
                pts.extend(s.iter().rev().skip(1));
            } else {
                return Err(NOT_LOOP.into());
            }
        }
        if dist2(pts[pts.len() - 1], pts[0]) >= LOOP_JOIN_TOL {
            return Err(NOT_LOOP.into());
        }
        // 首尾設成完全相同，讓曲線的 `is_closed` 判定為真（封口需要）
        let n = pts.len();
        let first = pts[0];
        pts[n - 1] = first;
        let points: Vec<Vec3> = pts.iter().map(|p| z3(*p)).collect();
        Ok(Self::polyline(points))
    }

    /// 次數 1 的折線（夾緊節點，每段的參數長度為 1）；首尾相同時就是閉合折線。
    fn polyline(points: Vec<Vec3>) -> Self {
        let n = points.len();
        let mut knots = vec![0.0, 0.0];
        knots.extend((1..n - 1).map(|i| i as f64));
        knots.extend([(n - 1) as f64; 2]);
        let weights = vec![1.0; n];
        Self { degree: 1, knots, points, weights }
    }

    /// 把草圖圖元轉成曲線，輸出在 z=0 的草圖局部座標。
    pub fn from_entity(e: &SketchEntity) -> Result<Self, String> {
        match e {
            SketchEntity::Line { a, b, .. } => {
                if dist(z3(*a), z3(*b)) < NURBS_TOL {
                    return Err("直線長度太短，無法轉成曲線".into());
                }
                Ok(Self {
                    degree: 1,
                    knots: vec![0.0, 0.0, 1.0, 1.0],
                    points: vec![z3(*a), z3(*b)],
                    weights: vec![1.0, 1.0],
                })
            }
            SketchEntity::Circle { c, r, .. } => {
                if *r <= NURBS_TOL {
                    return Err("圓的半徑必須大於零".into());
                }
                Ok(arc_curve(*c, *r, 0.0, TAU, true))
            }
            SketchEntity::Arc { c, r, a0, a1, .. } => {
                let sweep = a1 - a0;
                if *r <= NURBS_TOL {
                    return Err("圓弧的半徑必須大於零".into());
                }
                if sweep <= 0.0 {
                    return Err("圓弧的掃角必須大於零".into());
                }
                if sweep > TAU + 1e-9 {
                    return Err("圓弧的掃角不可超過一圈".into());
                }
                let full = (sweep - TAU).abs() < 1e-9;
                Ok(arc_curve(*c, *r, *a0, sweep, full))
            }
            SketchEntity::Ellipse { c, rx, ry, rot, .. } => {
                if *rx <= NURBS_TOL || *ry <= NURBS_TOL {
                    return Err("橢圓的半徑必須大於零".into());
                }
                let unit = arc_curve([0.0, 0.0], 1.0, 0.0, TAU, true);
                let (s, co) = rot.sin_cos();
                let points = unit
                    .points
                    .iter()
                    .map(|p| {
                        let x = rx * p[0];
                        let y = ry * p[1];
                        [c[0] + co * x - s * y, c[1] + s * x + co * y, 0.0]
                    })
                    .collect();
                Ok(Self { degree: unit.degree, knots: unit.knots, points, weights: unit.weights })
            }
            SketchEntity::Spline { pts, closed, .. } => {
                let segs = spline_beziers(pts, *closed);
                if segs.is_empty() {
                    return Err("樣條線至少需要兩個點".into());
                }
                let m = segs.len();
                let mut points = vec![z3(segs[0][0])];
                for s in &segs {
                    for k in 1..4 {
                        points.push(z3(s[k]));
                    }
                }
                let mut knots = vec![0.0; 4];
                for i in 1..m {
                    for _ in 0..3 {
                        knots.push(i as f64);
                    }
                }
                knots.extend([m as f64; 4]);
                let weights = vec![1.0; points.len()];
                Ok(Self { degree: 3, knots, points, weights })
            }
        }
    }
}

impl NurbsSurfaceData {
    pub(crate) fn w(&self, i: usize, j: usize) -> f64 {
        self.weights[i * self.count_v as usize + j]
    }

    pub fn point(&self, i: usize, j: usize) -> Vec3 {
        self.points[i * self.count_v as usize + j]
    }

    pub fn set_point(&mut self, i: usize, j: usize, p: Vec3) {
        let idx = i * self.count_v as usize + j;
        self.points[idx] = p;
    }

    pub fn validate(&self) -> Result<(), String> {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        check_axis(self.degree_u, cu, &self.knots_u, "曲面")?;
        check_axis(self.degree_v, cv, &self.knots_v, "曲面")?;
        if self.points.len() != cu * cv {
            return Err(bad("曲面", "控制點數量與 count_u × count_v 不符"));
        }
        check_points_weights(&self.points, &self.weights, "曲面")
    }

    pub fn domain_u(&self) -> (f64, f64) {
        let p = self.degree_u as usize;
        (self.knots_u[p], self.knots_u[self.count_u as usize])
    }

    pub fn domain_v(&self) -> (f64, f64) {
        let p = self.degree_v as usize;
        (self.knots_v[p], self.knots_v[self.count_v as usize])
    }

    pub fn eval(&self, u: f64, v: f64) -> Vec3 {
        let (pu, pv) = (self.degree_u as usize, self.degree_v as usize);
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        let su = find_span(cu, pu, u, &self.knots_u);
        let sv = find_span(cv, pv, v, &self.knots_v);
        let nu = basis(su, u, pu, &self.knots_u);
        let nv = basis(sv, v, pv, &self.knots_v);
        let mut acc = [0.0; 3];
        let mut wsum = 0.0;
        for (a, na) in nu.iter().enumerate() {
            let i = su - pu + a;
            for (b, nb) in nv.iter().enumerate() {
                let j = sv - pv + b;
                let idx = i * cv + j;
                let w = na * nb * self.weights[idx];
                for k in 0..3 {
                    acc[k] += w * self.points[idx][k];
                }
                wsum += w;
            }
        }
        [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum]
    }

    pub fn is_closed_u(&self) -> bool {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        (0..cv).all(|j| {
            dist(self.point(0, j), self.point(cu - 1, j)) < NURBS_TOL
                && (self.w(0, j) - self.w(cu - 1, j)).abs() < NURBS_TOL
        })
    }

    pub fn is_closed_v(&self) -> bool {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        (0..cu).all(|i| {
            dist(self.point(i, 0), self.point(i, cv - 1)) < NURBS_TOL
                && (self.w(i, 0) - self.w(i, cv - 1)).abs() < NURBS_TOL
        })
    }

    /// 沿 u 方向的曲線，位於 v 方向邊界：`end` 為 false 取 j=0，true 取 j=count_v-1。
    pub fn curve_at_v_end(&self, end: bool) -> NurbsCurveData {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        let j = if end { cv - 1 } else { 0 };
        NurbsCurveData {
            degree: self.degree_u,
            knots: self.knots_u.clone(),
            points: (0..cu).map(|i| self.point(i, j)).collect(),
            weights: (0..cu).map(|i| self.w(i, j)).collect(),
        }
    }

    /// 沿 v 方向的曲線，位於 u 方向起點（i=0）。
    pub fn curve_at_u_start(&self) -> NurbsCurveData {
        let cv = self.count_v as usize;
        NurbsCurveData {
            degree: self.degree_v,
            knots: self.knots_v.clone(),
            points: (0..cv).map(|j| self.point(0, j)).collect(),
            weights: (0..cv).map(|j| self.w(0, j)).collect(),
        }
    }

    /// 能不能是實體：兩端都是平面封閉圈、u 方向封閉、v 方向開放；
    /// 分面的曲面繞一圈接回自己也可以（不用封口）。
    pub fn can_cap(&self) -> bool {
        if self.split && self.is_closed_u() && self.is_closed_v() {
            return true;
        }
        if !(self.is_closed_u() && !self.is_closed_v()) {
            return false;
        }
        [false, true].iter().all(|&end| {
            let ring = self.curve_at_v_end(end);
            // 封閉圈的首尾控制點相同，去掉最後一點才是圈上的不重複頂點
            let n = ring.points.len() - 1;
            is_planar_loop(&ring.points[..n])
        })
    }

    pub fn reversed_u(&self) -> Self {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        let mut points = Vec::with_capacity(cu * cv);
        let mut weights = Vec::with_capacity(cu * cv);
        for i in (0..cu).rev() {
            for j in 0..cv {
                points.push(self.point(i, j));
                weights.push(self.w(i, j));
            }
        }
        let (a, b) = (self.knots_u[0], self.knots_u[self.knots_u.len() - 1]);
        let knots_u: Vec<f64> = self.knots_u.iter().rev().map(|k| a + b - k).collect();
        Self {
            degree_u: self.degree_u,
            degree_v: self.degree_v,
            knots_u,
            knots_v: self.knots_v.clone(),
            count_u: self.count_u,
            count_v: self.count_v,
            points,
            weights,
            split: self.split,
        }
    }
}

/// Newell 法向（不正規化，長度約為多邊形面積的兩倍）。a→b 走訪含首尾相接。
pub fn loop_normal(points: &[Vec3]) -> Vec3 {
    let mut n = [0.0; 3];
    let len = points.len();
    for i in 0..len {
        let a = points[i];
        let b = points[(i + 1) % len];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

/// 控制點的平均值；封閉曲線（首尾重複）先去掉重複的最後一點。
pub fn centroid(points: &[Vec3]) -> Vec3 {
    let pts = match (points.first(), points.last()) {
        (Some(a), Some(b)) if points.len() > 1 && dist(*a, *b) < NURBS_TOL => &points[..points.len() - 1],
        _ => points,
    };
    let mut c = [0.0; 3];
    for p in pts {
        for k in 0..3 {
            c[k] += p[k];
        }
    }
    let n = pts.len() as f64;
    [c[0] / n, c[1] / n, c[2] / n]
}

/// 平面判斷：法向長度（面積）要夠大，且所有點離過質心的平面都在容差內。
fn is_planar_loop(points: &[Vec3]) -> bool {
    let n = loop_normal(points);
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len <= 1e-9 {
        return false;
    }
    let nh = [n[0] / len, n[1] / len, n[2] / len];
    let c = centroid(points);
    let mut extent: f64 = 0.0;
    for k in 0..3 {
        let (lo, hi) = points
            .iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        extent = extent.max(hi - lo);
    }
    let tol = 1e-6 * extent.max(1.0);
    points.iter().all(|p| {
        let d = (p[0] - c[0]) * nh[0] + (p[1] - c[1]) * nh[1] + (p[2] - c[2]) * nh[2];
        d.abs() < tol
    })
}

#[cfg(test)]
#[path = "nurbs/follow_tests.rs"]
mod follow_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::sample_entity;

    fn close(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-8)
    }

    fn circle10() -> NurbsCurveData {
        from_arc(10.0, 0.0, TAU)
    }

    /// 以 (cx, cy) 為中心、半寬 h 的矩形，起點在左下角、逆時針（四條線首尾相接的折線）。
    fn rect_at(cx: f64, cy: f64, h: f64, z: f64) -> NurbsCurveData {
        let pts = [[-h, -h], [h, -h], [h, h], [-h, h], [-h, -h]];
        let n = pts.len();
        NurbsCurveData {
            degree: 1,
            knots: std::iter::once(0.0).chain((0..n).map(|i| i as f64)).chain(std::iter::once((n - 1) as f64)).collect(),
            points: pts.iter().map(|p| [cx + p[0], cy + p[1], z]).collect(),
            weights: vec![1.0; n],
        }
    }

    fn circle_at(cx: f64, cy: f64, r: f64, z: f64) -> NurbsCurveData {
        let mut c = from_arc(r, 0.0, TAU);
        for p in &mut c.points {
            *p = [p[0] + cx, p[1] + cy, z];
        }
        c
    }

    #[test]
    fn with_start_at_keeps_the_shape_and_moves_the_start() {
        let c = circle_at(5.0, 7.0, 10.0, 3.0);
        let (a, b) = c.domain();
        let t = a + (b - a) * 0.37;
        let r = c.with_start_at(t).expect("換起點");
        assert!(r.is_closed());
        assert!(close(r.eval(r.domain().0), c.eval(t)));
        let len = b - a;
        for k in 0..40 {
            let x = len * k as f64 / 40.0;
            let old_t = a + (t - a + x).rem_euclid(len);
            assert!(close(r.eval(r.domain().0 + x), c.eval(old_t)), "x = {x}");
        }
    }

    #[test]
    fn with_start_at_works_on_a_polyline_square() {
        let sq = rect_at(0.0, 0.0, 10.0, 0.0);
        // 在第一條邊中點換起點
        let r = sq.with_start_at(0.5).expect("換起點");
        assert!(close(r.eval(r.domain().0), [0.0, -10.0, 0.0]));
        // 起點之後 0.5 是右下角
        assert!(close(r.eval(r.domain().0 + 0.5), [10.0, -10.0, 0.0]));
    }

    #[test]
    fn circle_start_moves_to_the_direction_of_the_square_start() {
        // 起點在左下角的矩形；圓的預設起點在正東，應該移到左下角（225°）的方向，避免扭轉
        let sq = rect_at(100.0, 50.0, 10.0, 0.0);
        let circle = circle_at(100.0, 50.0, 4.0, 20.0);
        let aligned = circle.aligned_start_to(&sq).expect("對齊起點");
        let s = aligned.eval(aligned.domain().0);
        let ang = (s[1] - 50.0).atan2(s[0] - 100.0).to_degrees().rem_euclid(360.0);
        assert!((ang - 225.0).abs() < 2.0, "起點角度 {ang}");
        // 形狀沒變
        for k in 0..16 {
            let p = aligned.eval(aligned.domain().0 + (aligned.domain().1 - aligned.domain().0) * k as f64 / 16.0);
            let d = ((p[0] - 100.0).powi(2) + (p[1] - 50.0).powi(2)).sqrt();
            assert!((d - 4.0).abs() < 1e-6, "半徑 {d}");
        }
    }

    #[test]
    fn already_aligned_sections_are_left_alone() {
        let a = rect_at(0.0, 0.0, 10.0, 0.0);
        let b = rect_at(0.0, 0.0, 6.0, 15.0);
        assert_eq!(b.aligned_start_to(&a).unwrap(), b);
        // 圓的起點本來就對著矩形起點方向時也不動
        let c = circle_at(0.0, 0.0, 4.0, 15.0);
        let once = c.aligned_start_to(&a).unwrap();
        let twice = once.aligned_start_to(&a).unwrap();
        assert_eq!(once, twice);
    }

    fn from_arc(r: f64, a0: f64, a1: f64) -> NurbsCurveData {
        NurbsCurveData::from_entity(&SketchEntity::Arc { id: "a".into(), c: [0.0, 0.0], r, a0, a1 }).unwrap()
    }

    fn cylinder() -> NurbsSurfaceData {
        let c = circle10();
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for i in 0..c.points.len() {
            for z in [0.0, 20.0] {
                points.push([c.points[i][0], c.points[i][1], z]);
                weights.push(c.weights[i]);
            }
        }
        NurbsSurfaceData {
            split: false,
            degree_u: 2,
            degree_v: 1,
            knots_u: c.knots.clone(),
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: c.points.len() as u32,
            count_v: 2,
            points,
            weights,
        }
    }

    fn plane() -> NurbsSurfaceData {
        NurbsSurfaceData {
            split: false,
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![[0.0, 0.0, 0.0], [0.0, 20.0, 0.0], [10.0, 0.0, 0.0], [10.0, 20.0, 0.0]],
            weights: vec![1.0; 4],
        }
    }

    #[test]
    fn circle_is_exact() {
        let c = circle10();
        assert_eq!(c.degree, 2);
        assert_eq!(c.points.len(), 9);
        assert!(c.validate().is_ok());
        assert!(c.is_closed());
        assert!(close(c.eval(0.0), [10.0, 0.0, 0.0]));
        assert!(close(c.eval(0.25), [0.0, 10.0, 0.0]));
        let mid = 10.0 / 2f64.sqrt();
        assert!(close(c.eval(0.125), [mid, mid, 0.0]));
        let (a, b) = c.domain();
        for i in 0..100 {
            let q = c.eval(a + (b - a) * i as f64 / 99.0);
            assert!((q[0].hypot(q[1]) - 10.0).abs() < 1e-9);
        }
    }

    #[test]
    fn quarter_arc() {
        let c = from_arc(5.0, 0.0, FRAC_PI_2);
        assert_eq!(c.points.len(), 3);
        assert!(close(c.points[0], [5.0, 0.0, 0.0]));
        assert!(close(*c.points.last().unwrap(), [0.0, 5.0, 0.0]));
    }

    #[test]
    fn three_quarter_arc() {
        let c = from_arc(5.0, 0.0, 3.0 * FRAC_PI_2);
        assert_eq!(c.points.len(), 7);
        assert!(close(*c.points.last().unwrap(), [0.0, -5.0, 0.0]));
    }

    #[test]
    fn ellipse_axes() {
        let e = SketchEntity::Ellipse { id: "e".into(), c: [1.0, 2.0], rx: 4.0, ry: 2.0, rot: 0.0 };
        let c = NurbsCurveData::from_entity(&e).unwrap();
        assert!(close(c.eval(0.0), [5.0, 2.0, 0.0]));
        assert!(close(c.eval(0.25), [1.0, 4.0, 0.0]));
    }

    #[test]
    fn line_midpoint() {
        let e = SketchEntity::Line { id: "l".into(), a: [0.0, 0.0], b: [10.0, 20.0] };
        let c = NurbsCurveData::from_entity(&e).unwrap();
        assert!(close(c.eval(0.5), [5.0, 10.0, 0.0]));
    }

    #[test]
    fn spline_matches_sketch_sampling() {
        let pts = vec![[0.0, 0.0], [10.0, 5.0], [20.0, 0.0], [30.0, 5.0]];
        for closed in [false, true] {
            let e = SketchEntity::Spline { id: "s".into(), pts: pts.clone(), closed };
            let c = NurbsCurveData::from_entity(&e).unwrap();
            assert!(c.validate().is_ok());
            let samples = sample_entity(&e, 64);
            for (k, p) in samples.iter().enumerate() {
                assert!(close(c.eval(k as f64 / 12.0), [p[0], p[1], 0.0]), "closed={closed} k={k}");
            }
        }
    }

    #[test]
    fn reversed_swaps_ends() {
        let c = from_arc(5.0, 0.0, FRAC_PI_2);
        let r = c.reversed();
        let (d0, d1) = c.domain();
        assert!(close(r.eval(d0), c.eval(d1)));
        assert!(close(r.eval(d1), c.eval(d0)));
        let s = NurbsCurveData::from_entity(&SketchEntity::Spline {
            id: "s".into(),
            pts: vec![[0.0, 0.0], [10.0, 5.0], [20.0, 0.0]],
            closed: false,
        })
        .unwrap();
        let rs = s.reversed();
        let (e0, e1) = s.domain();
        assert!(close(rs.eval(e0), s.eval(e1)));
    }

    #[test]
    fn transform_translate() {
        let c = circle10();
        let m = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 3.0, 1.0];
        let t = c.transformed(&m);
        for (a, b) in c.points.iter().zip(&t.points) {
            assert!(close(*b, [a[0] + 1.0, a[1] + 2.0, a[2] + 3.0]));
        }
    }

    #[test]
    fn cylinder_surface() {
        let s = cylinder();
        assert!(s.validate().is_ok());
        assert!(s.is_closed_u());
        assert!(!s.is_closed_v());
        assert!(s.can_cap());
        assert!(close(s.eval(0.125, 0.5), [7.0710678118, 7.0710678118, 10.0]));
    }

    #[test]
    fn open_surface_cannot_cap() {
        let s = plane();
        assert!(!s.can_cap());
        assert!(close(s.eval(0.5, 0.5), [5.0, 10.0, 0.0]));
    }

    #[test]
    fn invalid_data_rejected() {
        let mut c = circle10();
        c.knots.pop();
        assert!(c.validate().is_err());
        let mut c = circle10();
        c.weights[0] = 0.0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn serde_roundtrip() {
        let s = cylinder();
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"degreeU\""));
        let back: NurbsSurfaceData = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    fn line(id: &str, a: Vec2, b: Vec2) -> SketchEntity {
        SketchEntity::Line { id: id.into(), a, b }
    }

    #[test]
    fn profile_rectangle_of_four_lines_is_a_closed_polyline() {
        // 第二條線方向相反，確認接線時會自動反過來接
        let ents = vec![
            line("1", [0.0, 0.0], [10.0, 0.0]),
            line("2", [10.0, 4.0], [10.0, 0.0]),
            line("3", [10.0, 4.0], [0.0, 4.0]),
            line("4", [0.0, 4.0], [0.0, 0.0]),
        ];
        let c = NurbsCurveData::from_profile_entities(&ents).unwrap();
        c.validate().unwrap();
        assert!(c.is_closed(), "首尾要重合，才能封口");
        assert_eq!(c.degree, 1);
        assert_eq!(c.points.len(), 5, "四個角加上重複的起點");
        for corner in [[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [0.0, 4.0]] {
            assert!(c.points.iter().any(|p| (p[0] - corner[0]).abs() < 1e-9 && (p[1] - corner[1]).abs() < 1e-9), "角 {corner:?} 要在曲線上");
        }
    }

    #[test]
    fn profile_open_chain_is_rejected() {
        let ents = vec![
            line("1", [0.0, 0.0], [10.0, 0.0]),
            line("2", [10.0, 0.0], [10.0, 4.0]),
            line("3", [10.0, 4.0], [0.0, 4.0]),
        ];
        assert!(NurbsCurveData::from_profile_entities(&ents).is_err(), "沒有接回起點的開放鏈不是輪廓");
    }

    #[test]
    fn profile_separate_loops_are_rejected() {
        // 矩形和另一個圓不相連：兩條輪廓，不能當成一個斷面
        let ents = vec![
            line("1", [0.0, 0.0], [10.0, 0.0]),
            line("2", [10.0, 0.0], [10.0, 4.0]),
            line("3", [10.0, 4.0], [0.0, 0.0]),
            SketchEntity::Circle { id: "c".into(), c: [30.0, 0.0], r: 2.0 },
        ];
        assert!(NurbsCurveData::from_profile_entities(&ents).is_err());
    }

    #[test]
    fn profile_single_entity_matches_from_entity() {
        let circle = SketchEntity::Circle { id: "c".into(), c: [1.0, 2.0], r: 4.0 };
        assert_eq!(NurbsCurveData::from_profile_entities(std::slice::from_ref(&circle)).unwrap(), NurbsCurveData::from_entity(&circle).unwrap());
        assert!(NurbsCurveData::from_profile_entities(&[]).is_err());
    }

    /// XY 平面上 4×4 的正方形斷面，中心在 (2,2,0)
    fn square_profile() -> NurbsCurveData {
        let ents = vec![
            line("1", [0.0, 0.0], [4.0, 0.0]),
            line("2", [4.0, 0.0], [4.0, 4.0]),
            line("3", [4.0, 4.0], [0.0, 4.0]),
            line("4", [0.0, 4.0], [0.0, 0.0]),
        ];
        NurbsCurveData::from_profile_entities(&ents).unwrap()
    }

    /// 從 (10,10,from_z) 到 (10,10,to_z) 的直線路徑
    fn vertical_path(from_z: f64, to_z: f64) -> NurbsCurveData {
        NurbsCurveData::polyline(vec![[10.0, 10.0, from_z], [10.0, 10.0, to_z]])
    }

    #[test]
    fn attach_moves_path_to_profile_center_when_start_touches() {
        let (p, q) = attach_sweep(&square_profile(), &vertical_path(0.0, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0).unwrap();
        assert_eq!(p, square_profile(), "斷面不動");
        assert!(close(q.eval(0.0), [2.0, 2.0, 0.0]), "路徑起點移到斷面中心（中心 (2,2,0)）");
        assert!(close(q.eval(1.0), [2.0, 2.0, 20.0]), "整條路徑平移，形狀不變");
    }

    #[test]
    fn attach_reverses_path_when_only_end_touches() {
        let (p, q) = attach_sweep(&square_profile(), &vertical_path(20.0, 0.0), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0).unwrap();
        assert!(close(q.eval(0.0), [2.0, 2.0, 0.0]), "接觸的終點改當起點，再平移到斷面中心");
        assert!(close(q.eval(1.0), [2.0, 2.0, 20.0]));
        assert_eq!(p, square_profile(), "斷面不動");
    }

    #[test]
    fn attach_rejects_path_that_does_not_touch() {
        assert!(attach_sweep(&square_profile(), &vertical_path(5.0, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0).is_err());
    }

    #[test]
    fn attach_uses_tolerance_and_the_profile_plane() {
        let profile = square_profile();
        // 差 0.5 mm 在 1 mm 容許內；差 2 mm 就不算接觸
        let (_, near) = attach_sweep(&profile, &vertical_path(0.5, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0).unwrap();
        assert!(close(near.eval(0.0), [2.0, 2.0, 0.0]), "差 0.5 mm 的起點也會平移到斷面中心");
        assert!(attach_sweep(&profile, &vertical_path(2.0, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0).is_err());
        // 平面在 z=3：路徑起點 z=0 距離 3，不接觸
        assert!(attach_sweep(&profile, &vertical_path(0.0, 20.0), [0.0, 0.0, 3.0], [0.0, 0.0, 1.0], 1.0).is_err());
        // 法向量長度不影響判定；零向量要拒絕
        let (p, q) = attach_sweep(&profile, &vertical_path(0.0, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 7.0], 1.0).unwrap();
        assert_eq!(p, profile);
        assert!(close(q.eval(0.0), [2.0, 2.0, 0.0]));
        assert!(attach_sweep(&profile, &vertical_path(0.0, 20.0), [0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0).is_err());
    }

    /// 兩條曲線在定義域上等距取樣的點相同（形狀不變）
    fn same_shape(a: &NurbsCurveData, b: &NurbsCurveData, n: usize) -> bool {
        let (a0, a1) = a.domain();
        let (b0, b1) = b.domain();
        (0..n).all(|i| {
            let f = i as f64 / (n - 1) as f64;
            close(a.eval(a0 + (a1 - a0) * f), b.eval(b0 + (b1 - b0) * f))
        })
    }

    #[test]
    fn elevate_polyline_to_quadratic_keeps_shape() {
        let tri = NurbsCurveData::polyline(vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [2.0, 3.0, 0.0], [0.0, 0.0, 0.0]]);
        let e = tri.elevated(2).unwrap();
        assert_eq!(e.degree, 2);
        assert_eq!(e.knots, vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0]);
        assert_eq!(e.points.len(), 7, "三段折線升次後每段多一個控制點，相鄰段共用端點");
        assert!(e.is_closed());
        assert!(same_shape(&tri, &e, 97));
    }

    #[test]
    fn elevate_circle_stays_the_same_circle() {
        let c = NurbsCurveData::from_entity(&SketchEntity::Circle { id: "c".into(), c: [1.0, 2.0], r: 4.0 }).unwrap();
        let e = c.elevated(3).unwrap();
        assert_eq!(e.degree, 3);
        assert!(e.is_closed());
        assert!(same_shape(&c, &e, 101));
        let (a, b) = e.domain();
        for i in 0..100 {
            let q = e.eval(a + (b - a) * i as f64 / 99.0);
            assert!((((q[0] - 1.0).powi(2) + (q[1] - 2.0).powi(2)).sqrt() - 4.0).abs() < 1e-9, "仍是半徑 4 的圓");
        }
    }

    #[test]
    fn elevate_inserts_missing_knots_first() {
        // 內部節點 0.5 只有一重，二次曲線要先補成二重才能分段；權重不全是 1，確認齊次座標處理正確
        let c = NurbsCurveData {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            points: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [2.0, 2.0, 0.0], [3.0, 0.0, 0.0]],
            weights: vec![1.0, 0.5, 2.0, 1.0],
        };
        c.validate().unwrap();
        let e = c.elevated(3).unwrap();
        e.validate().unwrap();
        assert!(same_shape(&c, &e, 101));
        assert!(c.elevated(1).is_err(), "不能把次數降低");
        assert_eq!(c.elevated(2).unwrap(), c, "同次數就是原曲線");
    }
}
