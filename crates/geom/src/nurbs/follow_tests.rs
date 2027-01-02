use super::{NurbsSurfaceData, joined, sweep_around};
use crate::SketchEntity;
use glam::{DMat4, DVec4};

fn line(a: [f64; 2], b: [f64; 2]) -> SketchEntity {
    SketchEntity::Line { id: "l".into(), a, b }
}

fn ring(p: &[[f64; 2]]) -> Vec<SketchEntity> {
    (0..p.len()).map(|i| line(p[i], p[(i + 1) % p.len()])).collect()
}

fn upright() -> DMat4 {
    DMat4::from_cols(DVec4::Y, DVec4::Z, DVec4::X, DVec4::W)
}

fn sweep(path: &[SketchEntity]) -> Result<Option<NurbsSurfaceData>, String> {
    let profile = ring(&[[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]);
    sweep_around((&profile, &upright()), (path, &DMat4::IDENTITY), 1.0)
}

#[test]
fn the_profile_stays_where_it_was_drawn_and_corners_are_mitred() {
    let s = sweep(&[line([0.0, 0.0], [100.0, 0.0]), line([100.0, 0.0], [100.0, 50.0])]).unwrap().unwrap();
    assert_eq!((s.count_v, s.split), (3, true));
    let inner = (0..s.count_u as usize).find(|&i| s.point(i, 0) == [0.0, 5.0, 5.0]).expect("斷面不動");
    assert_eq!((s.point(inner, 1), s.point(inner, 2)), ([95.0, 5.0, 5.0], [95.0, 50.0, 5.0]));
    assert_eq!(s.split_at(), (vec![0, 1, 2, 3, 4], vec![0, 1, 2]));
}

#[test]
fn a_single_line_keeps_the_old_sweep() {
    assert!(sweep(&[line([0.0, 0.0], [100.0, 0.0])]).unwrap().is_none());
}

#[test]
fn paths_that_cannot_be_mitred_say_why() {
    let start = || line([0.0, 0.0], [100.0, 0.0]);
    let says = |path: Vec<SketchEntity>, what: &str| {
        let e = sweep(&path).unwrap_err();
        assert!(e.contains(what), "{e}");
    };
    says(vec![start(), line([100.0, 0.0], [0.0, 3.0])], "折返");
    says(vec![start(), line([100.0, 0.0], [100.0, 6.0]), line([100.0, 6.0], [0.0, 6.0])], "疊到自己");
    says(vec![start(), line([100.0, 0.0], [100.0, 50.0]), line([100.0, 0.0], [150.0, 0.0])], "分岔");
    says(vec![line([20.0, 0.0], [100.0, 0.0]), line([100.0, 0.0], [100.0, 50.0])], "沒有接觸");
    says(vec![line([0.0, 0.0], [0.0, 50.0]), line([0.0, 50.0], [50.0, 50.0])], "平行");
    let arc = SketchEntity::Arc { id: "a".into(), c: [110.0, 0.0], r: 10.0, a0: 0.0, a1: std::f64::consts::PI };
    says(vec![start(), arc], "相切");
}

#[test]
fn mixed_profiles_keep_exact_arcs() {
    let arc = SketchEntity::Arc { id: "a".into(), c: [0.0, 0.0], r: 5.0, a0: 0.0, a1: std::f64::consts::PI };
    let c = joined(&[line([-5.0, 0.0], [5.0, 0.0]), arc]).unwrap();
    assert!(c.is_closed() && c.degree == 2);
    let (t0, t1) = c.domain();
    let top = (0..=100).map(|k| c.eval(t0 + (t1 - t0) * k as f64 / 100.0)).filter(|p| p[1] > 1e-9);
    assert!(top.into_iter().all(|p| (p[0].hypot(p[1]) - 5.0).abs() < 1e-9));
}

#[test]
fn non_perpendicular_profile_reports_angle_and_reason() {
    let profile = ring(&[[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]);
    let l_path = [line([0.0, 0.0], [100.0, 0.0]), line([100.0, 0.0], [100.0, 50.0])];
    let err_coplanar = sweep_around((&profile, &DMat4::IDENTITY), (&l_path, &DMat4::IDENTITY), 1.0).unwrap_err();
    assert!(err_coplanar.contains("同一或平行"), "{err_coplanar}");

    let along_y = [line([0.0, 0.0], [0.0, 50.0]), line([0.0, 50.0], [50.0, 50.0])];
    let err_along = sweep_around((&profile, &upright()), (&along_y, &DMat4::IDENTITY), 1.0).unwrap_err();
    assert!(err_along.contains("沿著路徑方向平行"), "{err_along}");

    let tilted = DMat4::from_rotation_z(std::f64::consts::FRAC_PI_4) * upright();
    let rect = ring(&[[0.0, 0.0], [100.0, 0.0], [100.0, 80.0], [0.0, 80.0]]);
    let err_closed = sweep_around((&profile, &tilted), (&rect, &DMat4::IDENTITY), 1.0).unwrap_err();
    assert!(err_closed.contains("封閉路徑") && err_closed.contains("45°"), "{err_closed}");

    let arc = SketchEntity::Arc { id: "a".into(), c: [0.0, 50.0], r: 50.0, a0: -std::f64::consts::FRAC_PI_2, a1: 0.0 };
    let arc_path = [arc, line([50.0, 50.0], [50.0, 100.0])];
    let err_arc = sweep_around((&profile, &tilted), (&arc_path, &DMat4::IDENTITY), 1.0).unwrap_err();
    assert!(err_arc.contains("圓弧") && err_arc.contains("45°"), "{err_arc}");

    assert!(sweep_around((&profile, &tilted), (&l_path, &DMat4::IDENTITY), 1.0).unwrap().is_some());
}

