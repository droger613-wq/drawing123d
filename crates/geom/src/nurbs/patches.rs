//! `split` 曲面：在轉折處分成一片一片，平的那幾片就是真正的平面。

use super::follow::in_order;
use super::{KNOT_EPS, NurbsCurveData, NurbsSurfaceData, centroid, loop_normal};
use crate::{BBox, DisplayMesh, FaceRange, SketchEntity, Vec3};
use glam::DVec3;

/// 一段曲線（或一片曲面的一個方向）取幾段來畫。
const STEPS: usize = 8;

fn v3(p: Vec3) -> DVec3 {
    DVec3::from_array(p)
}

/// 首尾相接的圖元接成一條曲線，圓弧仍是精確的圓弧。
pub fn joined(ents: &[SketchEntity]) -> Result<NurbsCurveData, String> {
    if ents.is_empty() {
        return Err("草圖沒有圖元".into());
    }
    let (order, closed) = in_order(ents).ok_or("斷面要是一條首尾相接、沒有分岔的線")?;
    let curves = order
        .into_iter()
        .map(|(e, back)| NurbsCurveData::from_entity(e).map(|c| if back { c.reversed() } else { c }))
        .collect::<Result<Vec<_>, _>>()?;
    if curves.len() == 1 {
        return Ok(curves.into_iter().next().expect("剛檢查過有一條"));
    }
    let degree = curves.iter().map(|c| c.degree).max().unwrap_or(1);
    let p = degree as usize;
    let mut out = NurbsCurveData { degree, knots: vec![0.0; p + 1], points: Vec::new(), weights: Vec::new() };
    let count = curves.len();
    for (k, c) in curves.iter().enumerate() {
        let c = c.elevated(degree)?;
        let (a, b) = c.domain();
        let skip = usize::from(k > 0);
        out.points.extend_from_slice(&c.points[skip..]);
        out.weights.extend_from_slice(&c.weights[skip..]);
        out.knots.extend(c.knots[p + 1..c.points.len()].iter().map(|t| k as f64 + (t - a) / (b - a)));
        let end = if k + 1 == count { p + 1 } else { p };
        out.knots.extend(std::iter::repeat_n((k + 1) as f64, end));
    }
    if closed {
        let last = out.points.len() - 1;
        out.points[last] = out.points[0];
    }
    out.validate()?;
    Ok(out)
}

/// 曲線往 `by` 拉出去的面。
pub fn pulled(curve: &NurbsCurveData, by: Vec3) -> Result<NurbsSurfaceData, String> {
    if v3(by).length() < 1e-6 {
        return Err("拉伸距離不可為 0".into());
    }
    let s = NurbsSurfaceData {
        degree_u: curve.degree,
        degree_v: 1,
        knots_u: curve.knots.clone(),
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        count_u: curve.points.len() as u32,
        count_v: 2,
        points: curve.points.iter().flat_map(|p| [*p, (v3(*p) + v3(by)).to_array()]).collect(),
        weights: curve.weights.iter().flat_map(|w| [*w, *w]).collect(),
        split: true,
    };
    s.validate()?;
    Ok(s)
}

/// 一排控制點是不是在同一條直線上。
pub(crate) fn straight(row: &[DVec3]) -> bool {
    let (a, b) = (row[0], row[row.len() - 1]);
    let len = a.distance(b);
    let dir = (b - a) / len.max(1e-12);
    row.iter().all(|p| (*p - a).cross(dir).length() <= 1e-7 * len.max(1.0)) && len > 1e-9
}

/// 一個方向上要分開的控制點編號，含頭尾；`lines` 是這個方向的每一排控制點。
fn breaks(degree: usize, knots: &[f64], lines: &[Vec<DVec3>]) -> Vec<usize> {
    let n = lines[0].len();
    // 曲線真的通過的控制點
    let joint = |i: usize| i == 0 || i == n - 1 || (knots[i + degree] - knots[i + 1]).abs() <= KNOT_EPS;
    let joints: Vec<usize> = (0..n).filter(|&i| joint(i)).collect();
    let mut out = vec![0];
    for w in joints.windows(3) {
        let (a, i, b) = (w[0], w[1], w[2]);
        let turns = |l: &Vec<DVec3>| {
            let (before, after) = ((l[i] - l[i - 1]).normalize_or_zero(), (l[i + 1] - l[i]).normalize_or_zero());
            before.cross(after).length() > 0.01 || before.dot(after) < 0.0
        };
        let all_straight = |a: usize, b: usize| lines.iter().all(|l| straight(&l[a..=b]));
        if lines.iter().any(turns) || all_straight(a, i) != all_straight(i, b) {
            out.push(i);
        }
    }
    out.push(n - 1);
    out
}

/// 從第 `a` 到第 `b` 個控制點的節點。
fn cut(degree: usize, knots: &[f64], a: usize, b: usize) -> Vec<f64> {
    let clamp = |v: f64| std::iter::repeat_n(v, degree + 1);
    let inner = knots.get(a + degree + 1..b + 1).unwrap_or(&[]).iter().copied();
    clamp(knots[a + degree]).chain(inner).chain(clamp(knots[b + 1])).collect()
}

impl NurbsSurfaceData {
    /// 沿斷面與沿前進方向，各要在哪些控制點分開。
    pub(crate) fn split_at(&self) -> (Vec<usize>, Vec<usize>) {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        let p = |i: usize, j: usize| v3(self.point(i, j));
        let along_u: Vec<Vec<DVec3>> = (0..cv).map(|j| (0..cu).map(|i| p(i, j)).collect()).collect();
        let along_v: Vec<Vec<DVec3>> = (0..cu).map(|i| (0..cv).map(|j| p(i, j)).collect()).collect();
        (breaks(self.degree_u as usize, &self.knots_u, &along_u), breaks(self.degree_v as usize, &self.knots_v, &along_v))
    }

    /// 控制點 `u`、`v` 範圍內的那一片。
    pub(crate) fn patch(&self, u: [usize; 2], v: [usize; 2]) -> Self {
        let cells = (u[0]..=u[1]).flat_map(|i| (v[0]..=v[1]).map(move |j| (i, j)));
        Self {
            degree_u: self.degree_u,
            degree_v: self.degree_v,
            knots_u: cut(self.degree_u as usize, &self.knots_u, u[0], u[1]),
            knots_v: cut(self.degree_v as usize, &self.knots_v, v[0], v[1]),
            count_u: (u[1] - u[0] + 1) as u32,
            count_v: (v[1] - v[0] + 1) as u32,
            points: cells.clone().map(|(i, j)| self.point(i, j)).collect(),
            weights: cells.map(|(i, j)| self.w(i, j)).collect(),
            split: false,
        }
    }

    /// 平的那一片：中心與法向（和曲面的朝向一致）。
    pub(crate) fn flat(&self) -> Option<(Vec3, Vec3)> {
        let (cu, cv) = (self.count_u as usize, self.count_v as usize);
        let ring: Vec<Vec3> = (0..cu)
            .map(|i| (i, 0))
            .chain((1..cv).map(|j| (cu - 1, j)))
            .chain((0..cu - 1).rev().map(|i| (i, cv - 1)))
            .chain((1..cv - 1).rev().map(|j| (0, j)))
            .map(|(i, j)| self.point(i, j))
            .collect();
        let (n, c) = (v3(loop_normal(&ring)).try_normalize()?, v3(centroid(&ring)));
        let size = ring.iter().map(|p| v3(*p).distance(c)).fold(1.0, f64::max);
        self.points.iter().all(|p| (v3(*p) - c).dot(n).abs() < 1e-7 * size).then(|| (c.to_array(), n.to_array()))
    }

    fn normal_at(&self, u: f64, v: f64) -> DVec3 {
        let slope = |(a, b): (f64, f64), at: f64, f: &dyn Fn(f64) -> Vec3| {
            let h = (b - a) * 1e-4;
            v3(f((at + h).min(b))) - v3(f((at - h).max(a)))
        };
        let du = slope(self.domain_u(), u, &|t| self.eval(t, v));
        let dv = slope(self.domain_v(), v, &|t| self.eval(u, t));
        du.cross(dv).normalize_or(DVec3::Z)
    }
}

/// 每一片各自一個面、轉折處有邊線的顯示網格（不含兩端的封口）。
pub fn patch_mesh(s: &NurbsSurfaceData) -> DisplayMesh {
    let (us, vs) = s.split_at();
    let mut m = Builder::new();
    let (closed_u, closed_v) = (s.is_closed_u(), s.is_closed_v());
    for u in us.windows(2) {
        for v in vs.windows(2) {
            let p = s.patch([u[0], u[1]], [v[0], v[1]]);
            let (nu, nv) = (steps(u, s.degree_u), steps(v, s.degree_v));
            let (su, sv) = (p.domain_u(), p.domain_v());
            let at = |(a, b): (f64, f64), k: usize, n: usize| a + (b - a) * k as f64 / n as f64;
            m.face(&p, nu, nv);
            m.edge((0..=nu).map(|k| p.eval(at(su, k, nu), sv.0)));
            m.edge((0..=nv).map(|k| p.eval(su.0, at(sv, k, nv))));
            if !closed_v && v[1] == vs[vs.len() - 1] {
                m.edge((0..=nu).map(|k| p.eval(at(su, k, nu), sv.1)));
            }
            if !closed_u && u[1] == us[us.len() - 1] {
                m.edge((0..=nv).map(|k| p.eval(su.1, at(sv, k, nv))));
            }
        }
    }
    m.0
}

/// 直的（一次）一段就夠，彎的每段取 `STEPS` 份。
fn steps(range: &[usize], degree: u32) -> usize {
    let spans = ((range[1] - range[0]) / degree as usize).max(1);
    if degree == 1 { spans } else { spans * STEPS }
}

struct Builder(DisplayMesh);

impl Builder {
    fn new() -> Self {
        Self(DisplayMesh {
            positions: Vec::new(),
            normals: Vec::new(),
            uv: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
            edges: Vec::new(),
            edge_ranges: Vec::new(),
            volume: 0.0,
            bbox: BBox { min: [f64::MAX; 3], max: [f64::MIN; 3] },
        })
    }

    fn face(&mut self, p: &NurbsSurfaceData, nu: usize, nv: usize) {
        let flat = p.flat().map(|(_, n)| v3(n));
        let ((u0, u1), (v0, v1)) = (p.domain_u(), p.domain_v());
        let m = &mut self.0;
        let base = (m.positions.len() / 3) as u32;
        let first = (m.indices.len() / 3) as u32;
        for a in 0..=nu {
            for b in 0..=nv {
                let (u, v) = (u0 + (u1 - u0) * a as f64 / nu as f64, v0 + (v1 - v0) * b as f64 / nv as f64);
                let at = p.eval(u, v);
                let n = flat.unwrap_or_else(|| p.normal_at(u, v)).to_array();
                for k in 0..3 {
                    m.bbox.min[k] = m.bbox.min[k].min(at[k]);
                    m.bbox.max[k] = m.bbox.max[k].max(at[k]);
                }
                m.positions.extend(at.map(|x| x as f32));
                m.normals.extend(n.map(|x| x as f32));
            }
        }
        let row = (nv + 1) as u32;
        for a in 0..nu as u32 {
            for b in 0..nv as u32 {
                let i = base + a * row + b;
                m.indices.extend([i, i + row, i + row + 1, i, i + row + 1, i + 1]);
            }
        }
        m.faces.push(FaceRange { start: first, count: (nu * nv * 2) as u32 });
    }

    fn edge(&mut self, line: impl Iterator<Item = Vec3>) {
        let line: Vec<Vec3> = line.collect();
        let m = &mut self.0;
        let start = (m.edges.len() / 6) as u32;
        for w in line.windows(2) {
            m.edges.extend(w[0].iter().chain(&w[1]).map(|x| *x as f32));
        }
        m.edge_ranges.push(FaceRange { start, count: line.len() as u32 - 1 });
    }
}
