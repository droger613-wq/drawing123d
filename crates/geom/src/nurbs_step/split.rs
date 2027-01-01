//! 分面的曲面寫成實體：每一片一個面，相鄰的兩片共用同一條邊。

use super::{curve_entity, face, neg, oriented, plane, sub, surface_entity, vertex};
use crate::Vec3;
use crate::dx123::step::{Out, finish_step, refs_list};
use crate::nurbs::{NurbsCurveData, NurbsSurfaceData, centroid, loop_normal, straight};
use glam::DVec3;

pub(super) fn solid(surface: &NurbsSurfaceData) -> Result<String, String> {
    let s = outward(surface);
    let (us, vs) = spots(&s);
    let (nu, nv) = (us.len() - 1, vs.len() - 1);
    let round = s.is_closed_v();
    // u 方向一定繞回起點；v 方向繞一圈時也是
    let col = |i: usize| i % nu;
    let row = |j: usize| if round { j % nv } else { j };
    let rows = if round { nv } else { nv + 1 };

    let mut out = Out::default();
    let mut corners = Vec::new();
    for i in 0..nu {
        for j in 0..rows {
            corners.push(vertex(&mut out, s.point(us[i], vs[j]))?);
        }
    }
    let corner = |i: usize, j: usize| corners[col(i) * rows + row(j)];
    // 沿斷面的邊、沿前進方向的邊
    let (mut across, mut along) = (Vec::new(), Vec::new());
    for i in 0..nu {
        for j in 0..rows {
            let c = s.patch([us[i], us[i + 1]], whole(&s, 1)).curve_at_row(vs[j]);
            across.push(edge(&mut out, &c, corner(i, j), corner(i + 1, j))?);
        }
        for j in 0..nv {
            let c = s.patch(whole(&s, 0), [vs[j], vs[j + 1]]).curve_at_column(us[i]);
            along.push(edge(&mut out, &c, corner(i, j), corner(i, j + 1))?);
        }
    }
    let across = |i: usize, j: usize| across[col(i) * rows + row(j)];
    let along = |i: usize, j: usize| along[col(i) * nv + j];

    let mut faces = Vec::new();
    for i in 0..nu {
        for j in 0..nv {
            let patch = s.patch([us[i], us[i + 1]], [vs[j], vs[j + 1]]);
            let on = match patch.flat() {
                Some((c, n)) => plane(&mut out, c, n, sub(patch.point(0, 0), c))?,
                None => surface_entity(&mut out, &patch)?,
            };
            let ring = [(across(i, j), true), (along(i + 1, j), true), (across(i, j + 1), false), (along(i, j), false)];
            let ring = ring.map(|(e, forward)| oriented(&mut out, e, forward));
            faces.push(face(&mut out, &ring, on, true));
        }
    }
    if !round {
        for end in [false, true] {
            let points = s.curve_at_v_end(end).points;
            let (c, n) = (centroid(&points), loop_normal(&points));
            let on = plane(&mut out, c, if end { n } else { neg(n) }, sub(points[0], c))?;
            let j = if end { nv } else { 0 };
            let order: Vec<usize> = if end { (0..nu).collect() } else { (0..nu).rev().collect() };
            let ring: Vec<usize> = order.into_iter().map(|i| oriented(&mut out, across(i, j), end)).collect();
            faces.push(face(&mut out, &ring, on, true));
        }
    }
    let shell = out.add(format!("CLOSED_SHELL('',({}))", refs_list(&faces)));
    let brep = out.add(format!("MANIFOLD_SOLID_BREP('nurbs',#{shell})"));
    finish_step(out, "nurbs", &[brep], 1e-6, "Drawing123D nurbs")
}

/// 分開的位置；繞一圈又完全平滑時從中間多分一次，頭尾才不會是同一條邊。
fn spots(s: &NurbsSurfaceData) -> (Vec<usize>, Vec<usize>) {
    let (us, mut vs) = s.split_at();
    if s.is_closed_v() && vs.len() == 2 {
        let p = s.degree_v as usize;
        vs.insert(1, (vs[1] / p / 2).max(1) * p);
    }
    (us, vs)
}

fn whole(s: &NurbsSurfaceData, axis: usize) -> [usize; 2] {
    [0, [s.count_u, s.count_v][axis] as usize - 1]
}

fn edge(out: &mut Out, c: &NurbsCurveData, from: usize, to: usize) -> Result<usize, String> {
    let points: Vec<DVec3> = c.points.iter().map(|p| DVec3::from_array(*p)).collect();
    let curve = if straight(&points) {
        out.line(c.points[0], sub(c.points[points.len() - 1], c.points[0]))?
    } else {
        curve_entity(out, c)?
    };
    Ok(out.add(format!("EDGE_CURVE('',#{from},#{to},#{curve},.T.)")))
}

/// 每一片的法向都朝外；反了就把斷面反過來走。
fn outward(s: &NurbsSurfaceData) -> NurbsSurfaceData {
    let inward = if s.is_closed_v() {
        volume(s) < 0.0
    } else {
        // 看斷面往哪裡前進，不看兩端的連線：路徑會轉彎
        let ring = |j: usize| -> Vec<Vec3> { (0..s.count_u as usize).map(|i| s.point(i, j)).collect() };
        let ahead = DVec3::from_array(centroid(&ring(1))) - DVec3::from_array(centroid(&ring(0)));
        ahead.dot(DVec3::from_array(loop_normal(&ring(0)))) < 0.0
    };
    if inward { s.reversed_u() } else { s.clone() }
}

/// 控制網圍起來的體積（六倍），只用來看正負。
fn volume(s: &NurbsSurfaceData) -> f64 {
    let p = |i: usize, j: usize| DVec3::from_array(s.point(i, j));
    let mut sum = 0.0;
    for i in 0..s.count_u as usize - 1 {
        for j in 0..s.count_v as usize - 1 {
            let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
            sum += a.dot(b.cross(c)) + a.dot(c.cross(d));
        }
    }
    sum
}

impl NurbsSurfaceData {
    /// 第 `j` 排控制點沿斷面的曲線（曲面真的通過的那幾排）。
    fn curve_at_row(&self, j: usize) -> NurbsCurveData {
        let (points, weights) = (0..self.count_u as usize).map(|i| (self.point(i, j), self.w(i, j))).unzip();
        NurbsCurveData { degree: self.degree_u, knots: self.knots_u.clone(), points, weights }
    }

    fn curve_at_column(&self, i: usize) -> NurbsCurveData {
        let (points, weights) = (0..self.count_v as usize).map(|j| (self.point(i, j), self.w(i, j))).unzip();
        NurbsCurveData { degree: self.degree_v, knots: self.knots_v.clone(), points, weights }
    }
}
