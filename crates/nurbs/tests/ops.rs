//! 放樣、旋轉、掃掠、網格化的行為測試（只用 geom 的型別進出）。
use geom::nurbs::{NurbsCurveData, NurbsSurfaceData};
use geom::{SketchEntity, Vec3};
use nurbs::{DISPLAY_TOLERANCE, loft, revolve, sweep, tessellate};

fn translate(x: f64, y: f64, z: f64) -> [f64; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

/// 半徑 r、圓心在 (0,0,z) 的整圓（草圖圖元轉出的曲線，再平移到 z）。
fn circle_at(r: f64, z: f64) -> NurbsCurveData {
    let c = NurbsCurveData::from_entity(&SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r }).unwrap();
    c.transformed(&translate(0.0, 0.0, z))
}

/// 直線沒有草圖 z 值，直接建一條一次曲線。
fn line(a: Vec3, b: Vec3) -> NurbsCurveData {
    NurbsCurveData { degree: 1, knots: vec![0.0, 0.0, 1.0, 1.0], points: vec![a, b], weights: vec![1.0, 1.0] }
}

fn radius_xy(p: Vec3) -> f64 {
    p[0].hypot(p[1])
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn dist_xy(p: Vec3, c: [f64; 2]) -> f64 {
    (p[0] - c[0]).hypot(p[1] - c[1])
}

#[test]
fn loft_two_circles() {
    let s: NurbsSurfaceData = loft(&[circle_at(10.0, 0.0), circle_at(5.0, 20.0)]).unwrap();
    assert!(s.can_cap());
    let (u0, _) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let a = s.eval(u0, v0);
    assert!(close(radius_xy(a), 10.0, 1e-6) && close(a[2], 0.0, 1e-6), "{a:?}");
    let b = s.eval(u0, v1);
    assert!(close(radius_xy(b), 5.0, 1e-6) && close(b[2], 20.0, 1e-6), "{b:?}");
}

#[test]
fn loft_three_circles_passes_middle() {
    let s = loft(&[circle_at(10.0, 0.0), circle_at(5.0, 10.0), circle_at(10.0, 20.0)]).unwrap();
    let (u0, _) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let found = (0..=400).any(|k| {
        let v = v0 + (v1 - v0) * k as f64 / 400.0;
        let p = s.eval(u0, v);
        (p[2] - 10.0).abs() < 0.1 && (radius_xy(p) - 5.0).abs() < 0.1
    });
    assert!(found, "中間斷面沒有通過");
}

#[test]
fn loft_aligns_reversed_section() {
    // 第二個圓方向相反；放樣前要自動翻回來，否則側面會扭轉
    let a = circle_at(10.0, 0.0);
    let b = circle_at(10.0, 20.0).reversed();
    let s = loft(&[a, b]).unwrap();
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let uq = u0 + (u1 - u0) * 0.25;
    let p0 = s.eval(uq, v0);
    let p1 = s.eval(uq, v1);
    assert!(close(p0[0], p1[0], 1e-6) && close(p0[1], p1[1], 1e-6), "扭轉：{p0:?} / {p1:?}");
}

#[test]
fn loft_mixed_circle_and_spline() {
    let spline = NurbsCurveData::from_entity(&SketchEntity::Spline {
        id: "s".into(),
        pts: vec![[5.0, 0.0], [0.0, 5.0], [-5.0, 0.0], [0.0, -5.0]],
        closed: true,
    })
    .unwrap()
    .transformed(&translate(0.0, 0.0, 20.0));
    let s = loft(&[circle_at(5.0, 0.0), spline]).unwrap();
    let (u0, _) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let a = s.eval(u0, v0);
    let b = s.eval(u0, v1);
    assert!(close(radius_xy(a), 5.0, 1e-6) && close(a[2], 0.0, 1e-6), "{a:?}");
    assert!(close(radius_xy(b), 5.0, 1e-6) && close(b[2], 20.0, 1e-6), "{b:?}");
}

#[test]
fn loft_one_section_is_error() {
    let r = loft(&[circle_at(10.0, 0.0)]);
    assert!(r.is_err());
}

#[test]
fn revolve_quarter() {
    let s = revolve(&line([10.0, 0.0, 0.0], [10.0, 0.0, 20.0]), [0.0; 3], [0.0, 0.0, 1.0], 90.0).unwrap();
    // 轉置後 u 沿斷面（z 從 0 到 20），v 沿旋轉方向
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    for i in 0..=10 {
        for j in 0..=10 {
            let p = s.eval(u0 + (u1 - u0) * i as f64 / 10.0, v0 + (v1 - v0) * j as f64 / 10.0);
            assert!(close(radius_xy(p), 10.0, 1e-6), "{p:?}");
        }
    }
    let start = s.eval(u0, v0);
    let end = s.eval(u0, v1);
    assert!(close(start[0], 10.0, 1e-6) && close(start[1], 0.0, 1e-6), "起點 {start:?}");
    assert!(close(end[0], 0.0, 1e-6) && close(end[1], 10.0, 1e-6), "終點 {end:?}");
    assert!(!s.can_cap());
}

#[test]
fn revolve_full_turn_is_closed_around_axis() {
    // 整圈旋轉的封閉方向是旋轉方向（v），不是斷面方向（u）。
    // can_cap 只認 u 方向封閉（卡片定義），所以這種曲面目前不能封口，見執行回報。
    let s = revolve(&line([10.0, 0.0, 0.0], [10.0, 0.0, 20.0]), [0.0; 3], [0.0, 0.0, 1.0], 360.0).unwrap();
    assert!(s.is_closed_v());
    assert!(!s.is_closed_u());
    assert!(!s.can_cap());
}

#[test]
fn sweep_straight() {
    let s = sweep(&circle_at(2.0, 0.0), &line([0.0, 0.0, 0.0], [0.0, 0.0, 30.0])).unwrap();
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    for i in 0..=8 {
        let u = u0 + (u1 - u0) * i as f64 / 8.0;
        let a = s.eval(u, v0);
        let b = s.eval(u, v1);
        assert!(close(a[2], 0.0, 1e-6) && close(radius_xy(a), 2.0, 1e-6), "{a:?}");
        assert!(close(b[2], 30.0, 1e-6) && close(radius_xy(b), 2.0, 1e-6), "{b:?}");
    }
}

#[test]
fn sweep_offset_profile_stays_where_drawn() {
    // 斷面中心在 (5,0,0)，路徑從原點出發。斷面應停在畫的位置，並隨路徑平移到 (5,0,30)
    let profile = circle_at(2.0, 0.0).transformed(&translate(5.0, 0.0, 0.0));
    let s = sweep(&profile, &line([0.0, 0.0, 0.0], [0.0, 0.0, 30.0])).unwrap();
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    for i in 0..=8 {
        let u = u0 + (u1 - u0) * i as f64 / 8.0;
        let a = s.eval(u, v0);
        let b = s.eval(u, v1);
        assert!(close(a[2], 0.0, 1e-6) && close(dist_xy(a, [5.0, 0.0]), 2.0, 1e-6), "起始斷面 {a:?}");
        assert!(close(b[2], 30.0, 1e-6) && close(dist_xy(b, [5.0, 0.0]), 2.0, 1e-6), "結束斷面 {b:?}");
    }
}

#[test]
fn tessellate_cylinder() {
    let s = loft(&[circle_at(10.0, 0.0), circle_at(10.0, 20.0)]).unwrap();
    let m = tessellate(&s, DISPLAY_TOLERANCE).unwrap();
    assert!(m.faces[0].count >= 32, "三角形太少：{}", m.faces[0].count);
    assert_eq!(m.faces[0].count as usize * 3, m.indices.len());
    assert_eq!(m.edges.len() % 6, 0);
    for k in 0..m.positions.len() / 3 {
        let (x, y) = (m.positions[k * 3] as f64, m.positions[k * 3 + 1] as f64);
        assert!((x.hypot(y) - 10.0).abs() < 1e-3, "頂點半徑 {}", x.hypot(y));
    }
    assert!(close(m.bbox.min[0], -10.0, 0.05) && close(m.bbox.max[0], 10.0, 0.05), "bbox {:?}", m.bbox);
    assert!(close(m.bbox.min[2], 0.0, 1e-6) && close(m.bbox.max[2], 20.0, 1e-6), "bbox {:?}", m.bbox);
}

/// 邊長 2h、中心 (0,0,z)、起點在左下角逆時針的矩形（四條草圖線接成輪廓）。
fn rect_at(h: f64, z: f64) -> NurbsCurveData {
    let corners = [[-h, -h], [h, -h], [h, h], [-h, h]];
    let lines: Vec<SketchEntity> = (0..4)
        .map(|i| SketchEntity::Line { id: format!("l{i}"), a: corners[i], b: corners[(i + 1) % 4] })
        .collect();
    NurbsCurveData::from_profile_entities(&lines).unwrap().transformed(&translate(0.0, 0.0, z))
}

fn angle_deg(p: Vec3) -> f64 {
    p[1].atan2(p[0]).to_degrees().rem_euclid(360.0)
}

fn angle_gap(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[test]
fn loft_rectangle_to_circle_does_not_twist() {
    // 矩形起點在左下角（225°），圓預設起點在正東：不對齊起點就會整個扭轉約 135°
    let s = loft(&[rect_at(10.0, 0.0), circle_at(4.0, 20.0)]).unwrap();
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let start_bottom = s.eval(u0, v0);
    let start_top = s.eval(u0, v1);
    assert!(angle_gap(angle_deg(start_bottom), 225.0) < 1.0, "{start_bottom:?}");
    assert!(angle_gap(angle_deg(start_top), 225.0) < 3.0, "起點頂端角度 {}", angle_deg(start_top));
    // 沿整圈每個位置，上下兩端的方位角差距都不大（有扭轉時會到一百多度）
    for k in 0..=32 {
        let u = u0 + (u1 - u0) * k as f64 / 32.0;
        let gap = angle_gap(angle_deg(s.eval(u, v0)), angle_deg(s.eval(u, v1)));
        assert!(gap < 20.0, "u = {u}：上下方位角差 {gap}");
    }
}

#[test]
fn loft_two_identical_rectangles_keeps_the_start() {
    let s = loft(&[rect_at(10.0, 0.0), rect_at(6.0, 15.0)]).unwrap();
    let (u0, _) = s.domain_u();
    let (v0, v1) = s.domain_v();
    assert!(angle_gap(angle_deg(s.eval(u0, v0)), 225.0) < 1.0);
    assert!(angle_gap(angle_deg(s.eval(u0, v1)), 225.0) < 1.0);
}

/// 使用者實測檔（矩形面 20×20 放樣到偏心的小圓）：兩個斷面不同軸時也要對齊，不能扭轉。
#[test]
fn loft_rectangle_to_off_center_circle_matches_the_other_software() {
    let rect = rect_at(10.0, 0.0).transformed(&translate(115.0, 86.0, 0.0));
    let circle = NurbsCurveData::from_entity(&SketchEntity::Circle { id: "c".into(), c: [10.0, -9.0], r: 4.123105625617661 })
        .unwrap()
        .transformed(&translate(104.0, 97.0, 20.0));
    let s = loft(&[rect, circle]).unwrap();
    let (u0, u1) = s.domain_u();
    let (v0, v1) = s.domain_v();
    let rel = |p: Vec3, c: [f64; 2]| [p[0] - c[0], p[1] - c[1], 0.0];
    let (rc, cc) = ([115.0, 86.0], [114.0, 88.0]);
    // 左下角（225°）對到圓上左下方向的點，和對方軟體一致
    assert!(angle_gap(angle_deg(rel(s.eval(u0, v0), rc)), 225.0) < 1.0);
    assert!(angle_gap(angle_deg(rel(s.eval(u0, v1), cc)), 225.0) < 3.0);
    for k in 0..=32 {
        let u = u0 + (u1 - u0) * k as f64 / 32.0;
        let gap = angle_gap(angle_deg(rel(s.eval(u, v0), rc)), angle_deg(rel(s.eval(u, v1), cc)));
        assert!(gap < 20.0, "u = {u}：上下方位角差 {gap}");
    }
}
