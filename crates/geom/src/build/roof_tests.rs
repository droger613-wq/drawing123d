use super::*;
use crate::build::WallAlign;

fn wall(path: &[Vec2]) -> Wall {
    Wall { path: path.to_vec(), closed: true, t: 200.0, h: 3000.0, align: WallAlign::Left, cuts: Vec::new() }
}

#[test]
fn a_roof_sits_on_the_outside_of_the_walls() {
    // 深度比寬度長：屋脊轉成沿著長邊
    let (r, t) = Roof::over_wall(&wall(&[[0.0, 0.0], [4000.0, 0.0], [4000.0, 6000.0], [0.0, 6000.0]])).unwrap();
    assert!((r.w - 6000.0).abs() < 1e-6 && (r.d - 4000.0).abs() < 1e-6);
    assert!(DVec3::from_array(t.p).distance(DVec3::new(2000.0, 3000.0, 3000.0)) < 1e-6, "{:?}", t.p);
    let ridge = DQuat::from_array(t.q) * DVec3::X;
    assert!(ridge.y.abs() > 1.0 - 1e-9);
    // 斜著畫的房子也對得上
    let turn = |p: [f64; 2]| DVec2::from_angle(0.5).rotate(DVec2::from_array(p)).to_array();
    let (r, _) = Roof::over_wall(&wall(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 3000.0], [0.0, 3000.0]].map(turn))).unwrap();
    assert!((r.w - 5000.0).abs() < 1e-6 && (r.d - 3000.0).abs() < 1e-6);
}

#[test]
fn the_underside_goes_through_the_edge_of_the_wall() {
    let r = Roof { angle: 45.0, ..Roof::new(6000.0, 4000.0) };
    let b = r.board();
    // 斜度 45 度：屋簷低 500、屋脊高 2000
    assert!((b[0][1] + 500.0).abs() < 1e-9 && (b[1][1] - 2000.0).abs() < 1e-9);
    assert!((r.top() - (2000.0 + 150.0 * 2f64.sqrt())).abs() < 1e-9);
    for kind in [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed] {
        assert!(Roof { kind, ..r.clone() }.geom().is_ok());
    }
    for bad in [Roof { angle: 0.0, ..r.clone() }, Roof { angle: 80.0, ..r.clone() }, Roof { over: -1.0, ..r.clone() }, Roof { gable: 2000.0, ..r.clone() }, Roof { w: 0.0, ..r.clone() }] {
        assert!(bad.geom().is_err(), "{bad:?}");
    }
}

#[test]
fn area_and_volume_account_for_overhang_and_slope() {
    let r = Roof { angle: 60.0, over: 500.0, t: 200.0, ..Roof::new(4000.0, 3000.0) };
    // (4000+1000) * (3000+1000) / cos(60°) = 5000 * 4000 * 2
    assert!((r.area() - 40_000_000.0).abs() < 1e-3);
    assert!((r.volume() - 40_000_000.0 * 200.0).abs() < 1.0);

    let bad = Roof { angle: 0.0, ..r };
    assert_eq!(bad.area(), 0.0);
    assert_eq!(bad.volume(), 0.0);
}
