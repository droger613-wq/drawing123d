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
fn non_rectangular_walls_keep_outline_and_build_all_kinds() {
    let rect_w = wall(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 3000.0], [0.0, 3000.0]]);
    let (rect_r, _) = Roof::over_wall(&rect_w).unwrap();
    assert!(rect_r.outline.is_empty());

    let l_path = [[0.0, 0.0], [6000.0, 0.0], [6000.0, 3000.0], [3000.0, 3000.0], [3000.0, 5000.0], [0.0, 5000.0]];
    let (l_r, _) = Roof::over_wall(&wall(&l_path)).unwrap();
    assert_eq!(l_r.outline.len(), 6);
    assert_eq!(l_r.overhang_outline().len(), 6);
    let bbox_area = (l_r.w + 2.0 * l_r.over) * (l_r.d + 2.0 * l_r.over) / l_r.angle.to_radians().cos();
    assert!(l_r.area() < bbox_area * 0.9, "{} vs {bbox_area}", l_r.area());
    for kind in [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed] {
        assert!(Roof { kind, ..l_r.clone() }.geom().is_ok(), "L {kind:?}");
    }

    let t_path = [
        [0.0, 0.0], [6000.0, 0.0], [6000.0, 3000.0], [4000.0, 3000.0],
        [4000.0, 6000.0], [2000.0, 6000.0], [2000.0, 3000.0], [0.0, 3000.0],
    ];
    let u_path = [
        [0.0, 0.0], [6000.0, 0.0], [6000.0, 5000.0], [4500.0, 5000.0],
        [4500.0, 2000.0], [1500.0, 2000.0], [1500.0, 5000.0], [0.0, 5000.0],
    ];
    let hex: Vec<Vec2> = (0..6)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 6.0;
            [a.cos() * 3000.0, a.sin() * 3000.0]
        })
        .collect();
    for pts in [t_path.as_slice(), u_path.as_slice(), hex.as_slice()] {
        let (r, _) = Roof::over_wall(&wall(pts)).unwrap();
        assert!(!r.outline.is_empty());
        for kind in [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed] {
            assert!(Roof { kind, ..r.clone() }.geom().is_ok(), "{kind:?}");
        }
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

fn assert_right_handed(geom: &Geom) {
    if let Geom::Bool { groups, .. } = geom {
        for group in groups {
            for op in group {
                let det = glam::DMat4::from_cols_array(&op.m).determinant();
                assert!(det > 0.5, "operand transform must be right-handed, got det={det}");
                assert_right_handed(&op.geom);
            }
        }
    }
}

#[test]
fn cw_hex_roof_matches_ccw_and_is_right_handed() {
    let radius = 3000.0;
    let ccw_hex: Vec<Vec2> = (0..6)
        .map(|i| {
            let a = (i as f64) * std::f64::consts::FRAC_PI_3;
            [radius * a.cos(), radius * a.sin()]
        })
        .collect();
    let mut cw_hex = ccw_hex.clone();
    cw_hex.reverse();

    let ccw_roof = Roof { kind: RoofKind::Hip, outline: ccw_hex, ..Roof::new(6000.0, 5196.0) };
    let cw_roof = Roof { kind: RoofKind::Hip, outline: cw_hex, ..Roof::new(6000.0, 5196.0) };

    assert!(ccw_roof.area() > 0.0);
    assert!((cw_roof.area() - ccw_roof.area()).abs() < 1e-3);
    assert_right_handed(&ccw_roof.geom().unwrap());
    assert_right_handed(&cw_roof.geom().unwrap());
}

