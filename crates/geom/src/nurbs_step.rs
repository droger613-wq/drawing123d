//! 封口的 NURBS 曲面轉成實體 STEP 文字（P4-06）。
//! 做法：把曲面的四個邊界（底圈、頂圈、一條接縫）組成三個面（側面加兩個平蓋），
//! 寫成 `MANIFOLD_SOLID_BREP`，再交給引擎既有的 STEP 讀取流程。這裡不直接碰 OCCT，
//! 所以可以在沒有 GUI 與 OCCT 的情況下單元測試。
use crate::dx123::step::{finish_step, flag, ints_list, nums_list, refs_list, Out};
use crate::nurbs::{centroid, loop_normal, NurbsCurveData, NurbsSurfaceData};
use crate::Vec3;

mod split;

/// 把封口曲面寫成 STEP 實體。只接受 `can_cap()` 為真的曲面：u 方向封閉、v 方向開放、兩端為平面圈。
pub fn solid_step(surface: &NurbsSurfaceData) -> Result<String, String> {
    surface.validate()?;
    if !surface.can_cap() {
        return Err("只有沿斷面封閉、且兩端為平面的曲面可以轉成實體".into());
    }
    if surface.split {
        return split::solid(surface);
    }
    let s = outward(surface);
    let bottom = s.curve_at_v_end(false);
    let top = s.curve_at_v_end(true);
    let (cb, ct) = (centroid(&bottom.points), centroid(&top.points));
    let (nb, nt) = (loop_normal(&bottom.points), loop_normal(&top.points));
    let last = s.count_v as usize - 1;

    let mut out = Out::default();
    let side_surface = surface_entity(&mut out, &s)?;
    let v0 = vertex(&mut out, s.point(0, 0))?;
    let v1 = vertex(&mut out, s.point(0, last))?;
    let c_bot = curve_entity(&mut out, &bottom)?;
    let c_top = curve_entity(&mut out, &top)?;
    let c_seam = curve_entity(&mut out, &s.curve_at_u_start())?;
    // 每條邊只建一次；兩個面共用同一個 EDGE_CURVE，方向靠 ORIENTED_EDGE 的旗標區分
    let e_bot = out.add(format!("EDGE_CURVE('',#{v0},#{v0},#{c_bot},.T.)"));
    let e_top = out.add(format!("EDGE_CURVE('',#{v1},#{v1},#{c_top},.T.)"));
    let e_seam = out.add(format!("EDGE_CURVE('',#{v0},#{v1},#{c_seam},.T.)"));

    // 側面：底圈（正向）→ 接縫（上行）→ 頂圈（反向）→ 接縫（下行）
    let side_edges = [oriented(&mut out, e_bot, true), oriented(&mut out, e_seam, true), oriented(&mut out, e_top, false), oriented(&mut out, e_seam, false)];
    let side = face(&mut out, &side_edges, side_surface, true);

    // 底蓋：底圈反向；平面法向朝外（背離頂圈），即 -nb（nb 已保證指向頂圈）
    let bottom_edges = [oriented(&mut out, e_bot, false)];
    let bottom_plane = plane(&mut out, cb, neg(nb), sub(bottom.points[0], cb))?;
    let bottom_face = face(&mut out, &bottom_edges, bottom_plane, true);

    // 頂蓋：頂圈正向；法向 nt 與 nb 同向，即朝外
    let top_edges = [oriented(&mut out, e_top, true)];
    let top_plane = plane(&mut out, ct, nt, sub(top.points[0], ct))?;
    let top_face = face(&mut out, &top_edges, top_plane, true);

    let shell = out.add(format!("CLOSED_SHELL('',({}))", refs_list(&[side, bottom_face, top_face])));
    let brep = out.add(format!("MANIFOLD_SOLID_BREP('nurbs',#{shell})"));
    finish_step(out, "nurbs", &[brep], 1e-6, "Drawing123D nurbs")
}

/// 統一朝外：底圈的法向要指向頂圈（即指向實體內側）。反了就把 u 方向反轉，側面法向也跟著朝外。
/// 兩端中心連線落在斷面平面內時（例如部分旋轉），改用 v 方向的切線判斷。
fn outward(surface: &NurbsSurfaceData) -> NurbsSurfaceData {
    let bottom = surface.curve_at_v_end(false);
    let top = surface.curve_at_v_end(true);
    let nb = loop_normal(&bottom.points);
    let mut dir = sub(centroid(&top.points), centroid(&bottom.points));
    let mut turn = dot(nb, dir);
    if turn.abs() < 1e-9 {
        let (u0, v0) = (surface.domain_u().0, surface.domain_v().0);
        let dv = surface.domain_v().1 - v0;
        dir = sub(surface.eval(u0, v0 + 0.01 * dv), surface.eval(u0, v0));
        turn = dot(nb, dir);
    }
    if turn < 0.0 {
        surface.reversed_u()
    } else {
        surface.clone()
    }
}

/// 頂點：指向一個點的 `VERTEX_POINT`。
fn vertex(out: &mut Out, p: Vec3) -> Result<usize, String> {
    let c = out.cartesian(p)?;
    Ok(out.add(format!("VERTEX_POINT('',#{c})")))
}

/// 定向邊：`forward` 為假時沿曲線反向使用，同一條邊在相鄰面中必須一正一反。
fn oriented(out: &mut Out, edge: usize, forward: bool) -> usize {
    out.add(format!("ORIENTED_EDGE('',*,*,#{edge},{})", flag(forward)))
}

/// 邊圈 → 外側邊界 → 面。`surface` 是曲面或平面的實體編號，`same_sense` 為面法向與曲面法向是否同向。
fn face(out: &mut Out, edges: &[usize], surface: usize, same_sense: bool) -> usize {
    let loop_id = out.add(format!("EDGE_LOOP('',({}))", refs_list(edges)));
    let bound = out.add(format!("FACE_OUTER_BOUND('',#{loop_id},.T.)"));
    out.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},{})", flag(same_sense)))
}

/// 平蓋：原點在圈的質心，`normal` 為面法向，`x` 為面內的參考方向。
fn plane(out: &mut Out, origin: Vec3, normal: Vec3, x: Vec3) -> Result<usize, String> {
    let ax = out.placement(origin, normal, x)?;
    Ok(out.add(format!("PLANE('',#{ax})")))
}

/// B 樣條曲線：權重全相同時寫成非有理形式，否則寫成有理形式。
fn curve_entity(out: &mut Out, c: &NurbsCurveData) -> Result<usize, String> {
    let ids = c.points.iter().map(|&p| out.cartesian(p)).collect::<Result<Vec<_>, _>>()?;
    let (ptl, closed, d) = (refs_list(&ids), flag(c.is_closed()), c.degree);
    let (knots, mults) = knot_runs(&c.knots);
    let (kn, mu) = (nums_list(&knots)?, ints_list(&mults));
    let body = if is_rational(&c.weights) {
        format!(
            "( BOUNDED_CURVE() B_SPLINE_CURVE({d},({ptl}),.UNSPECIFIED.,{closed},.F.) B_SPLINE_CURVE_WITH_KNOTS(({mu}),({kn}),.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({})) REPRESENTATION_ITEM('') )",
            nums_list(&c.weights)?
        )
    } else {
        format!("B_SPLINE_CURVE_WITH_KNOTS('',{d},({ptl}),.UNSPECIFIED.,{closed},.F.,({mu}),({kn}),.UNSPECIFIED.)")
    };
    Ok(out.add(body))
}

/// B 樣條曲面：控制點外層為 u、內層為 v，與 `NurbsSurfaceData` 的索引 `i * count_v + j` 一致。
fn surface_entity(out: &mut Out, s: &NurbsSurfaceData) -> Result<usize, String> {
    let (cu, cv) = (s.count_u as usize, s.count_v as usize);
    let (mut rows, mut weight_rows) = (Vec::with_capacity(cu), Vec::with_capacity(cu));
    for i in 0..cu {
        let ids = (0..cv).map(|j| out.cartesian(s.point(i, j))).collect::<Result<Vec<_>, _>>()?;
        rows.push(format!("({})", refs_list(&ids)));
        weight_rows.push(format!("({})", nums_list(&s.weights[i * cv..(i + 1) * cv])?));
    }
    let rows = rows.join(",");
    let (du, dv) = (s.degree_u, s.degree_v);
    let (closed_u, closed_v) = (flag(s.is_closed_u()), flag(s.is_closed_v()));
    let (knots_u, mults_u) = knot_runs(&s.knots_u);
    let (knots_v, mults_v) = knot_runs(&s.knots_v);
    let (ku, kv) = (nums_list(&knots_u)?, nums_list(&knots_v)?);
    let (mu, mv) = (ints_list(&mults_u), ints_list(&mults_v));
    let body = if is_rational(&s.weights) {
        format!(
            "( BOUNDED_SURFACE() B_SPLINE_SURFACE({du},{dv},({rows}),.UNSPECIFIED.,{closed_u},{closed_v},.F.) B_SPLINE_SURFACE_WITH_KNOTS(({mu}),({mv}),({ku}),({kv}),.UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({})) REPRESENTATION_ITEM('') SURFACE() )",
            weight_rows.join(",")
        )
    } else {
        format!("B_SPLINE_SURFACE_WITH_KNOTS('',{du},{dv},({rows}),.UNSPECIFIED.,{closed_u},{closed_v},.F.,({mu}),({mv}),({ku}),({kv}),.UNSPECIFIED.)")
    };
    Ok(out.add(body))
}

/// 節點向量拆成（不重複的值，重數），STEP 的 `B_SPLINE_*_WITH_KNOTS` 用這種寫法。
fn knot_runs(knots: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let (mut values, mut mults): (Vec<f64>, Vec<usize>) = (Vec::new(), Vec::new());
    for &k in knots {
        if let (Some(&last), Some(m)) = (values.last(), mults.last_mut()) {
            if (k - last).abs() < 1e-9 {
                *m += 1;
                continue;
            }
        }
        values.push(k);
        mults.push(1);
    }
    (values, mults)
}

/// 權重全相同時等同非有理曲線（控制點本身不乘權重），不必寫有理形式。
fn is_rational(w: &[f64]) -> bool {
    let first = w.first().copied().unwrap_or(1.0);
    w.iter().any(|&x| (x - first).abs() > 1e-12)
}

fn neg(v: Vec3) -> Vec3 {
    [-v[0], -v[1], -v[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 圓柱：底圓在 z=0、頂圓在 z=h，半徑 r。用標準的 9 點有理二次圓（四段圓弧）。
    fn cylinder(r: f64, h: f64) -> NurbsSurfaceData {
        let k = std::f64::consts::FRAC_1_SQRT_2;
        let ring = [
            (r, 0.0, 1.0),
            (r, r, k),
            (0.0, r, 1.0),
            (-r, r, k),
            (-r, 0.0, 1.0),
            (-r, -r, k),
            (0.0, -r, 1.0),
            (r, -r, k),
            (r, 0.0, 1.0),
        ];
        let (mut points, mut weights) = (Vec::new(), Vec::new());
        for (x, y, w) in ring {
            points.push([x, y, 0.0]);
            points.push([x, y, h]);
            weights.extend([w, w]);
        }
        NurbsSurfaceData {
            split: false,
            degree_u: 2,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 9,
            count_v: 2,
            points,
            weights,
        }
    }

    #[test]
    fn cylinder_step_has_expected_entities() {
        let text = solid_step(&cylinder(10.0, 20.0)).unwrap();
        assert!(text.starts_with("ISO-10303-21;"));
        assert!(text.contains("RATIONAL_B_SPLINE_SURFACE") && text.contains("MANIFOLD_SOLID_BREP"));
        assert_eq!(text.matches("ADVANCED_FACE(").count(), 3, "側面加上底、頂兩個蓋");
        assert_eq!(text.matches("EDGE_CURVE(").count(), 3, "底圈、頂圈、接縫");
        assert_eq!(text.matches("ORIENTED_EDGE(").count(), 6, "側面 4 條加底蓋 1 條、頂蓋 1 條");
    }

    #[test]
    fn open_surface_is_rejected() {
        // 只動 u 方向最後一列的一個點：u 不再封閉，不能封口
        let mut s = cylinder(10.0, 20.0);
        s.set_point(8, 0, [11.0, 0.0, 0.0]);
        let err = solid_step(&s).unwrap_err();
        assert!(err.contains("封閉"), "{err}");
    }

    #[test]
    fn knot_runs_groups_repeated_values() {
        let (values, mults) = knot_runs(&[0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
        assert_eq!(values, [0.0, 1.0, 2.0]);
        assert_eq!(mults, [3, 2, 3]);
    }
}
