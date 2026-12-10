//! 用編譯器與數值釘住 curvo 0.3.3 的行為；升級 curvo 時這些測試會先壞。
use curvo::prelude::*;
use nalgebra::{Point3, Point4, Vector3};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

fn circle(z: f64, r: f64) -> NurbsCurve3D<f64> {
    NurbsCurve3D::<f64>::try_circle(&Point3::new(0.0, 0.0, z), &Vector3::x(), &Vector3::y(), r).unwrap()
}

fn line(a: [f64; 3], b: [f64; 3]) -> NurbsCurve3D<f64> {
    NurbsCurve3D::<f64>::try_new(
        1,
        vec![Point4::new(a[0], a[1], a[2], 1.0), Point4::new(b[0], b[1], b[2], 1.0)],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap()
}

/// 曲面四個角落的點
fn corners(s: &NurbsSurface3D<f64>) -> [Point3<f64>; 4] {
    let ((u0, u1), (v0, v1)) = s.knots_domain();
    [s.point_at(u0, v0), s.point_at(u1, v0), s.point_at(u0, v1), s.point_at(u1, v1)]
}

#[test]
fn circle_control_points_are_premultiplied_homogeneous() {
    let c = circle(0.0, 10.0);
    assert_eq!(c.degree(), 2);
    for p in c.control_points() {
        println!("控制點 {p:?}");
    }
    // 有理圓一定有權重 √2/2 的角點；若座標是 (x·w, y·w, z·w, w)，除以 w 後角點是 (±10, ±10)
    let corner = c.control_points().iter().find(|p| (p[3] - FRAC_1_SQRT_2).abs() < 1e-9).expect("找不到角點");
    assert!(((corner[0] / corner[3]).abs() - 10.0).abs() < 1e-9);
    assert!(((corner[1] / corner[3]).abs() - 10.0).abs() < 1e-9);
    let (a, b) = c.knots_domain();
    for i in 0..=32 {
        let q = c.point_at(a + (b - a) * f64::from(i) / 32.0);
        assert!((q.x.hypot(q.y) - 10.0).abs() < 1e-9);
    }
}

#[test]
fn surface_control_points_are_indexed_u_then_v() {
    let p = |x: f64, y: f64| Point4::new(x, y, 0.0, 1.0);
    let s = NurbsSurface3D::<f64>::new(
        1,
        1,
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![vec![p(0.0, 0.0), p(0.0, 20.0)], vec![p(10.0, 0.0), p(10.0, 20.0)]],
    );
    assert!((s.point_at(1.0, 0.0) - Point3::new(10.0, 0.0, 0.0)).norm() < 1e-9);
    assert!((s.point_at(0.0, 1.0) - Point3::new(0.0, 20.0, 0.0)).norm() < 1e-9);
}

#[test]
fn loft_two_circles() {
    let s = NurbsSurface::try_loft(&[circle(0.0, 10.0), circle(20.0, 5.0)], Some(1)).unwrap();
    println!("loft 次數 u={} v={}", s.u_degree(), s.v_degree());
    println!("u 節點 {:?}", s.u_knots().to_vec());
    println!("v 節點 {:?}", s.v_knots().to_vec());
    // 假設 u＝沿圓周、v＝放樣方向
    assert_eq!((s.u_degree(), s.v_degree()), (2, 1));
    let ((u0, _), (v0, v1)) = s.knots_domain();
    let (a, m, b) = (s.point_at(u0, v0), s.point_at(u0, (v0 + v1) * 0.5), s.point_at(u0, v1));
    assert!(a.z.abs() < 1e-9 && (a.x.hypot(a.y) - 10.0).abs() < 1e-9);
    assert!((m.z - 10.0).abs() < 1e-9 && (m.x.hypot(m.y) - 7.5).abs() < 1e-9);
    assert!((b.z - 20.0).abs() < 1e-9 && (b.x.hypot(b.y) - 5.0).abs() < 1e-9);
}

#[test]
fn revolve_line_quarter_turn() {
    let s = NurbsSurface::try_revolve(&line([10.0, 0.0, 0.0], [10.0, 0.0, 20.0]), &Point3::origin(), &Vector3::z(), FRAC_PI_2).unwrap();
    println!("revolve 次數 u={} v={}", s.u_degree(), s.v_degree());
    let c = corners(&s);
    println!("角落 {c:?}");
    for q in c {
        assert!((q.x.hypot(q.y) - 10.0).abs() < 1e-9);
    }
    // 必須同時有起始位置與轉 90 度後的位置（±Y 皆可，記錄實際方向）
    assert!(c.iter().any(|q| (q.x - 10.0).abs() < 1e-9 && q.y.abs() < 1e-9));
    assert!(c.iter().any(|q| q.x.abs() < 1e-9 && (q.y.abs() - 10.0).abs() < 1e-9));
}

#[test]
fn sweep_circle_along_straight_line() {
    let s = NurbsSurface::try_sweep(&circle(0.0, 2.0), &line([0.0, 0.0, 0.0], [0.0, 0.0, 30.0]), None).unwrap();
    println!("sweep 次數 u={} v={}", s.u_degree(), s.v_degree());
    let c = corners(&s);
    println!("角落 {c:?}");
    assert!(c.iter().any(|q| q.z.abs() < 1e-6));
    assert!(c.iter().any(|q| (q.z - 30.0).abs() < 1e-6));
}

#[test]
fn sweep_offset_profile_behaviour() {
    // 只記錄行為：斷面中心在 (5,0,0)、路徑從原點出發時，curvo 把斷面放在哪裡
    let profile = NurbsCurve3D::<f64>::try_circle(&Point3::new(5.0, 0.0, 0.0), &Vector3::x(), &Vector3::y(), 2.0).unwrap();
    let s = NurbsSurface::try_sweep(&profile, &line([0.0, 0.0, 0.0], [0.0, 0.0, 30.0]), None).unwrap();
    println!("偏心斷面掃掠角落 {:?}", corners(&s));
}

#[test]
fn adaptive_tessellation_of_cylinder() {
    let s = NurbsSurface::try_loft(&[circle(0.0, 10.0), circle(20.0, 10.0)], Some(1)).unwrap();
    let opts: AdaptiveTessellationOptions<f64> = AdaptiveTessellationOptions::default()
        .with_norm_tolerance(1e-2)
        .with_min_divs_u(16)
        .with_min_divs_v(2);
    let t = s.tessellate(Some(opts));
    println!("頂點 {} 三角形 {}", t.points().len(), t.faces().len());
    assert_eq!(t.points().len(), t.normals().len());
    assert!(t.faces().len() >= 32);
    for p in t.points() {
        assert!((p.x.hypot(p.y) - 10.0).abs() < 1e-6);
    }
    // 側面積 2πrh ≈ 1256.6；網格內接，略小
    let area: f64 = t
        .faces()
        .iter()
        .map(|f| {
            let (a, b, c) = (t.points()[f[0]], t.points()[f[1]], t.points()[f[2]]);
            (b - a).cross(&(c - a)).norm() * 0.5
        })
        .sum();
    assert!(area > 1230.0 && area < 1260.0, "面積 {area}");
}

/// 速度量測，平常略過。執行：cargo test -p nurbs --release --offline --test curvo_api -- --ignored --nocapture
#[test]
#[ignore]
fn timing_1024_control_points() {
    let n = 32;
    let degree = 3;
    let mut knots = vec![0.0; degree + 1];
    knots.extend((1..n - degree).map(|i| i as f64));
    knots.extend(vec![(n - degree) as f64; degree + 1]);
    let cps: Vec<Vec<Point4<f64>>> = (0..n)
        .map(|i| (0..n).map(|j| Point4::new(i as f64 * 5.0, j as f64 * 5.0, ((i + j) as f64 * 0.7).sin() * 8.0, 1.0)).collect())
        .collect();
    let s = NurbsSurface3D::<f64>::new(degree, degree, knots.clone(), knots, cps);
    let t0 = std::time::Instant::now();
    let a = s.regular_tessellate(64, 64);
    println!("均勻 64×64：{:?}，三角形 {}", t0.elapsed(), a.faces().len());
    let opts: AdaptiveTessellationOptions<f64> = AdaptiveTessellationOptions::default()
        .with_norm_tolerance(5e-2)
        .with_min_divs_u(32)
        .with_min_divs_v(32);
    let t0 = std::time::Instant::now();
    let b = s.tessellate(Some(opts));
    println!("自適應：{:?}，三角形 {}", t0.elapsed(), b.faces().len());
}
