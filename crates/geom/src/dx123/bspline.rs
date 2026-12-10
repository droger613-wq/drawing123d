//! ASM 內嵌的 B 樣條（nubs／nurbs）解析與週期曲線夾緊。
//! `{ 名稱 ... }` 是子型別群組；`{ ref N }` 指向檔案內第 N 個（依 `{` 出現順序、不含 ref）群組。
use super::asm::{Rec, Tok};
use std::collections::HashMap;

const NOT_NUMBER: &str = "B 樣條欄位不是數字";
const MAX_ITEMS: usize = 1_000_000;

#[derive(Default)]
pub(super) struct SubtypeTable {
    /// 群組內容：（記錄索引, 起, 迄）
    groups: Vec<(usize, usize, usize)>,
    own: HashMap<usize, usize>,
}

impl SubtypeTable {
    pub(super) fn build(recs: &[Rec]) -> Self {
        let mut table = Self::default();
        for (ri, r) in recs.iter().enumerate() {
            let mut stack: Vec<(Option<usize>, usize)> = Vec::new();
            for (i, t) in r.f.iter().enumerate() {
                if t.is("{") {
                    if r.f.get(i + 1).and_then(Tok::word).is_some_and(|w| w.trim() == "ref") {
                        stack.push((None, i));
                        if stack.len() == 1
                            && let Some(n) = r.f.get(i + 2).and_then(Tok::num)
                        {
                            table.own.entry(ri).or_insert(n as usize);
                        }
                    } else {
                        let gi = table.groups.len();
                        table.groups.push((ri, i + 1, i + 1));
                        stack.push((Some(gi), i));
                        if stack.len() == 1 {
                            table.own.entry(ri).or_insert(gi);
                        }
                    }
                } else if t.is("}")
                    && let Some((Some(gi), _)) = stack.pop()
                {
                    table.groups[gi].2 = i;
                }
            }
        }
        table
    }

    /// 記錄自己的子型別群組內容（解開 ref）。
    pub(super) fn tokens<'a>(&self, recs: &'a [Rec], rec: usize) -> Option<&'a [Tok]> {
        let &(r, a, b) = self.groups.get(*self.own.get(&rec)?)?;
        recs.get(r)?.f.get(a..b)
    }
}

pub(super) struct BsCurve {
    pub(super) degree: usize,
    pub(super) closed: bool,
    pub(super) knots: Vec<f64>,
    pub(super) mults: Vec<usize>,
    pub(super) pts: Vec<[f64; 3]>,
    pub(super) w: Option<Vec<f64>>,
}

pub(super) struct BsSurface {
    pub(super) du: usize,
    pub(super) dv: usize,
    pub(super) closed_u: bool,
    pub(super) closed_v: bool,
    pub(super) ku: Vec<f64>,
    pub(super) mu: Vec<usize>,
    pub(super) kv: Vec<f64>,
    pub(super) mv: Vec<usize>,
    pub(super) nu: usize,
    pub(super) nv: usize,
    /// u 方向變化最快。
    pub(super) pts: Vec<[f64; 3]>,
    pub(super) w: Option<Vec<f64>>,
}

fn num_at(t: &[Tok], i: usize) -> Result<f64, String> {
    t.get(i).and_then(Tok::num).ok_or_else(|| NOT_NUMBER.to_owned())
}

fn count_at(t: &[Tok], i: usize) -> Result<usize, String> {
    let v = num_at(t, i)?;
    if v.fract() == 0.0 && (0.0..=MAX_ITEMS as f64).contains(&v) { Ok(v as usize) } else { Err("B 樣條數量欄位不合理".into()) }
}

struct Knots {
    k: Vec<f64>,
    m: Vec<usize>,
    next: usize,
}

/// 讀（值, 重數）成對的節點向量；ACIS 端點重數是 degree，STEP 要 degree+1（週期性的另外夾緊）。
fn read_knots(t: &[Tok], mut p: usize, n: usize, degree: usize, periodic: bool) -> Result<Knots, String> {
    let (mut k, mut m) = (Vec::new(), Vec::new());
    for _ in 0..n {
        k.push(num_at(t, p)?);
        m.push(count_at(t, p + 1)?);
        p += 2;
    }
    if n == 0 {
        return Err("B 樣條沒有節點".into());
    }
    if !periodic {
        if m[0] == degree {
            m[0] += 1;
        }
        if m[n - 1] == degree {
            m[n - 1] += 1;
        }
    }
    if m.iter().sum::<usize>() > MAX_ITEMS {
        return Err("B 樣條節點過多".into());
    }
    Ok(Knots { k, m, next: p })
}

fn control_count(m: &[usize], degree: usize, periodic: bool) -> usize {
    let sum: usize = m.iter().sum();
    if periodic { sum - m[m.len() - 1] } else { (sum + 1).saturating_sub(2 + degree) }
}

/// 在平坦節點向量插入節點 `t` 一次（Piegl & Tiller A5.1）。
fn insert_knot(u: &mut Vec<f64>, p: &mut Vec<Vec<f64>>, degree: usize, t: f64, tol: f64) -> Result<(), String> {
    let out_of_range = || "節點插入位置超出範圍".to_owned();
    let k = (0..u.len().saturating_sub(1)).rev().find(|&i| u[i] <= t + tol).ok_or_else(out_of_range)?;
    let s = u.iter().filter(|&&x| (x - t).abs() <= tol).count();
    if k < degree || k - degree >= p.len() || k + 1 < s {
        return Err(out_of_range());
    }
    let mut q = vec![Vec::new(); p.len() + 1];
    for i in 0..=k - degree {
        q[i] = p[i].clone();
    }
    for i in k - degree + 1..(k + 1).saturating_sub(s) {
        if i == 0 || i >= p.len() || i + degree >= u.len() {
            return Err(out_of_range());
        }
        let a = (t - u[i]) / (u[i + degree] - u[i]);
        q[i] = p[i].iter().zip(&p[i - 1]).map(|(&v, &w)| a * v + (1.0 - a) * w).collect();
    }
    for i in (k + 1 - s).max(1)..=p.len() {
        q[i] = p[i - 1].clone();
    }
    u.insert(k + 1, t);
    *p = q;
    Ok(())
}

pub struct Clamped {
    pub knots: Vec<f64>,
    pub mults: Vec<usize>,
    pub poles: Vec<Vec<f64>>,
}

/// 週期性 → 夾緊 B 樣條。`knots`／`mults` 是 ACIS 的（值,重數），控制點數 N = Σmults − 末重數；
/// 控制點可用齊次座標。回傳 STEP 慣例（端點重數 degree+1）。
pub fn periodic_to_clamped(degree: usize, knots: &[f64], mults: &[usize], poles: &[Vec<f64>]) -> Result<Clamped, String> {
    let n = knots.len();
    let count = poles.len();
    if n < 2 || mults.len() != n || count == 0 || degree == 0 || degree > 64 {
        return Err("週期性 B 樣條資料不完整".into());
    }
    let base: Vec<f64> = (0..n - 1).flat_map(|i| std::iter::repeat_n(knots[i], mults[i])).collect();
    if base.len() != count {
        return Err("週期性 B 樣條的控制點數與節點不符".into());
    }
    let (k0, k1) = (knots[0], knots[n - 1]);
    let period = k1 - k0;
    let tol = 1e-9 * period.abs().max(k0.abs()).max(1.0);
    let len = count as i64;
    let knot = |j: i64| base[j.rem_euclid(len) as usize] + j.div_euclid(len) as f64 * period;
    let mut u: Vec<f64> = (0..=count + 2 * degree).map(|j| knot(j as i64 - degree as i64)).collect();
    // 週期延伸時控制點視窗的對齊量（V16 已用 OCCT 驗證）
    let offset = (len - mults[0] as i64 + 1).rem_euclid(len);
    let mut p: Vec<Vec<f64>> = (0..count + degree).map(|j| poles[(j as i64 + offset).rem_euclid(len) as usize].clone()).collect();
    for end in [k0, k1] {
        for _ in 0..20 {
            if u.iter().filter(|&&x| (x - end).abs() <= tol).count() > degree {
                break;
            }
            insert_knot(&mut u, &mut p, degree, end, tol)?;
        }
    }
    let failed = || "週期性 B 樣條夾緊失敗".to_owned();
    let a = u.iter().position(|&x| (x - k0).abs() <= tol).ok_or_else(failed)?;
    let b = u.iter().rposition(|&x| (x - k1).abs() <= tol).ok_or_else(failed)?;
    if b < a || b < degree || b - degree < a || b - degree > p.len() {
        return Err(failed());
    }
    let flat = &u[a..=b];
    let poles = p[a..b - degree].to_vec();
    if poles.len() + degree + 1 != flat.len() {
        return Err("週期性 B 樣條夾緊後的控制點數不符".into());
    }
    let (mut dk, mut dm): (Vec<f64>, Vec<usize>) = (Vec::new(), Vec::new());
    for (i, &x) in flat.iter().enumerate() {
        let v = if i == 0 { k0 } else if i + 1 == flat.len() { k1 } else { x };
        match (dk.last(), dm.last_mut()) {
            (Some(&last), Some(m)) if (last - v).abs() <= tol => *m += 1,
            _ => {
                dk.push(v);
                dm.push(1);
            }
        }
    }
    Ok(Clamped { knots: dk, mults: dm, poles })
}

fn word_at(t: &[Tok], i: usize) -> Option<&str> {
    t.get(i).and_then(Tok::word).map(str::trim)
}

fn spline_tag(t: &[Tok], i: usize) -> Option<bool> {
    match word_at(t, i)? {
        "nubs" => Some(false),
        "nurbs" => Some(true),
        _ => None,
    }
}

fn is_form(w: Option<&str>) -> bool {
    matches!(w, Some("open" | "closed" | "periodic"))
}

/// 找第一個曲線型 B 樣條（`nubs`／`nurbs` 後接次數與形式）。
pub(super) fn find_curve(t: &[Tok]) -> Result<Option<BsCurve>, String> {
    for i in 0..t.len().saturating_sub(3) {
        let Some(rational) = spline_tag(t, i) else { continue };
        if t[i + 1].num().is_none() || !is_form(word_at(t, i + 2)) {
            continue;
        }
        let form = word_at(t, i + 2).unwrap_or_default();
        let degree = count_at(t, i + 1)?;
        let periodic = form == "periodic";
        let knots = read_knots(t, i + 4, count_at(t, i + 3)?, degree, periodic)?;
        let mut p = knots.next;
        let (mut pts, mut w) = (Vec::new(), Vec::new());
        for _ in 0..control_count(&knots.m, degree, periodic) {
            pts.push([num_at(t, p)?, num_at(t, p + 1)?, num_at(t, p + 2)?]);
            if rational {
                w.push(num_at(t, p + 3)?);
                p += 4;
            } else {
                p += 3;
            }
        }
        if !periodic {
            let closed = form == "closed";
            return Ok(Some(BsCurve { degree, closed, knots: knots.k, mults: knots.m, pts, w: rational.then_some(w) }));
        }
        let hom: Vec<Vec<f64>> = pts
            .iter()
            .enumerate()
            .map(|(c, q)| if rational { vec![q[0] * w[c], q[1] * w[c], q[2] * w[c], w[c]] } else { q.to_vec() })
            .collect();
        let r = periodic_to_clamped(degree, &knots.k, &knots.m, &hom)?;
        let (pts, w) = split_homogeneous(&r.poles, rational);
        return Ok(Some(BsCurve { degree, closed: true, knots: r.knots, mults: r.mults, pts, w }));
    }
    Ok(None)
}

fn split_homogeneous(poles: &[Vec<f64>], rational: bool) -> (Vec<[f64; 3]>, Option<Vec<f64>>) {
    let pts = poles
        .iter()
        .map(|h| if rational { [h[0] / h[3], h[1] / h[3], h[2] / h[3]] } else { [h[0], h[1], h[2]] })
        .collect();
    (pts, rational.then(|| poles.iter().map(|h| h[3]).collect()))
}

/// 找最後一個曲面型 B 樣條（`nubs`／`nurbs` 後接兩個次數）。
pub(super) fn find_surface(t: &[Tok]) -> Result<Option<BsSurface>, String> {
    let mut found = None;
    for i in 0..t.len().saturating_sub(8) {
        let Some(rational) = spline_tag(t, i) else { continue };
        if t[i + 1].num().is_none() || t[i + 2].num().is_none() {
            continue;
        }
        let (du, dv) = (count_at(t, i + 1)?, count_at(t, i + 2)?);
        // 兩個次數後可能夾一個多餘標記，然後是 u、v 的形式
        let mut q = i + 3;
        if !is_form(word_at(t, q)) && word_at(t, q).is_some() && is_form(word_at(t, q + 1)) {
            q += 1;
        }
        let (fu, fv) = (word_at(t, q), word_at(t, q + 1));
        if !is_form(fu) || !is_form(fv) {
            continue;
        }
        let (per_u, per_v) = (fu == Some("periodic"), fv == Some("periodic"));
        // 後面是 u、v 的奇異性各一個，然後兩個節點數
        let ru = read_knots(t, q + 6, count_at(t, q + 4)?, du, per_u)?;
        let rv = read_knots(t, ru.next, count_at(t, q + 5)?, dv, per_v)?;
        let nu = control_count(&ru.m, du, per_u);
        let nv = control_count(&rv.m, dv, per_v);
        if nu == 0 || nv == 0 || nu.saturating_mul(nv) > t.len() {
            return Err("B 樣條曲面控制點數不合理".into());
        }
        // 齊次控制點格網 grid[j][i]
        let mut p = rv.next;
        let mut grid: Vec<Vec<Vec<f64>>> = Vec::with_capacity(nv);
        for _ in 0..nv {
            let mut row = Vec::with_capacity(nu);
            for _ in 0..nu {
                let (x, y, z) = (num_at(t, p)?, num_at(t, p + 1)?, num_at(t, p + 2)?);
                if rational {
                    let w = num_at(t, p + 3)?;
                    p += 4;
                    row.push(vec![x * w, y * w, z * w, w]);
                } else {
                    p += 3;
                    row.push(vec![x, y, z]);
                }
            }
            grid.push(row);
        }
        let (mut ku, mut mu, mut kv, mut mv) = (ru.k, ru.m, rv.k, rv.m);
        if per_u {
            let (k, m) = (ku.clone(), mu.clone());
            for row in &mut grid {
                let r = periodic_to_clamped(du, &k, &m, row)?;
                *row = r.poles;
                (ku, mu) = (r.knots, r.mults);
            }
        }
        if per_v {
            let (k, m) = (kv.clone(), mv.clone());
            let mut cols = Vec::new();
            for c in 0..grid[0].len() {
                let column: Vec<Vec<f64>> = grid.iter().map(|row| row[c].clone()).collect();
                let r = periodic_to_clamped(dv, &k, &m, &column)?;
                cols.push(r.poles);
                (kv, mv) = (r.knots, r.mults);
            }
            grid = (0..cols[0].len()).map(|j| cols.iter().map(|c| c[j].clone()).collect()).collect();
        }
        let (nu, nv) = (grid[0].len(), grid.len());
        let flat: Vec<Vec<f64>> = grid.into_iter().flatten().collect();
        let (pts, w) = split_homogeneous(&flat, rational);
        found = Some(BsSurface {
            du,
            dv,
            closed_u: fu == Some("closed") || per_u,
            closed_v: fv == Some("closed") || per_v,
            ku,
            mu,
            kv,
            mv,
            nu,
            nv,
            pts,
            w,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 夾緊 B 樣條在參數 t 的點（de Boor）。
    fn evaluate(degree: usize, c: &Clamped, t: f64) -> Vec<f64> {
        let flat: Vec<f64> = c.knots.iter().zip(&c.mults).flat_map(|(&k, &m)| std::iter::repeat_n(k, m)).collect();
        let mut span = degree;
        while span + 1 < c.poles.len() && t >= flat[span + 1] {
            span += 1;
        }
        let mut d: Vec<Vec<f64>> = (0..=degree).map(|j| c.poles[span - degree + j].clone()).collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let (lo, hi) = (flat[span - degree + j], flat[span + 1 + j - r]);
                let a = if hi == lo { 0.0 } else { (t - lo) / (hi - lo) };
                d[j] = (0..d[j].len()).map(|x| (1.0 - a) * d[j - 1][x] + a * d[j][x]).collect();
            }
        }
        d.swap_remove(degree)
    }

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        deg: usize,
        knots: Vec<f64>,
        mults: Vec<usize>,
        poles: Vec<Vec<f64>>,
        samples: Vec<Vec<f64>>,
    }

    #[test]
    fn periodic_clamping_matches_occt_samples() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("testdata/periodic-occ.json")).unwrap();
        assert!(!cases.is_empty());
        for c in cases {
            let r = periodic_to_clamped(c.deg, &c.knots, &c.mults, &c.poles).unwrap();
            assert_eq!((r.mults[0], r.mults[r.mults.len() - 1]), (c.deg + 1, c.deg + 1), "{}", c.name);
            for s in &c.samples {
                let p = evaluate(c.deg, &r, s[0]);
                let err = (0..3).map(|i| (p[i] - s[i + 1]).powi(2)).sum::<f64>().sqrt();
                assert!(err < 1e-9, "{} t={} err={err}", c.name, s[0]);
            }
        }
    }
}
