use super::*;
use glam::DVec2;

fn area(pts: &[Vec2]) -> f64 {
    let p = |i: usize| DVec2::from_array(pts[i % pts.len()]);
    (0..pts.len()).map(|i| p(i).perp_dot(p(i + 1))).sum::<f64>().abs() / 2.0
}

fn stairs(shape: StairShape) -> Stairs {
    Stairs { steps: 10, h: 1800.0, going: 300.0, shape, ..Stairs::new(1800.0) }
}

#[test]
fn a_straight_flight_stops_one_riser_below_the_floor() {
    let s = stairs(StairShape::Straight);
    let (f, landing) = s.layout();
    assert!(landing.is_none() && f.len() == 1);
    let side = s.side(&f[0]);
    let top = side.iter().map(|p| p[1]).fold(0.0, f64::max);
    assert!((top - 9.0 * 180.0).abs() < 1e-9 && side.iter().all(|p| p[1] >= 0.0), "{side:?}");
    // 鋸齒部分加上斜板，扣掉斜板在地板下面的三角形
    let (run, waist) = (2700.0, s.waist());
    let under = waist * waist * 300.0 / 180.0 / 2.0;
    assert!((area(&side) - (9.0 * 300.0 * 180.0 / 2.0 + run * waist - under)).abs() < 1e-6);
    assert_eq!(s.footprint(), ([-500.0, 0.0], [500.0, 2700.0]));
}

#[test]
fn turning_stairs_reach_the_same_height() {
    for (shape, min, max) in [
        (StairShape::Left, [-1700.0, 0.0], [500.0, 2200.0]),
        (StairShape::Right, [-500.0, 0.0], [1700.0, 2200.0]),
        (StairShape::BackLeft, [-1600.0, 0.0], [500.0, 2200.0]),
        (StairShape::BackRight, [-500.0, 0.0], [1600.0, 2200.0]),
    ] {
        let s = stairs(shape);
        let (f, landing) = s.layout();
        assert_eq!((f[0].treads, f[1].treads), (4, 4));
        assert_eq!((landing.unwrap().0.z, f[1].from.z), (900.0, 900.0));
        let top = s.side(&f[1]).iter().map(|p| p[1]).fold(0.0, f64::max);
        assert!((top - 9.0 * 180.0).abs() < 1e-9);
        assert_eq!(s.footprint(), (min, max), "{shape:?}");
        assert!(s.geom().is_ok());
    }
}

#[test]
fn impossible_stairs_are_refused() {
    let s = stairs(StairShape::Left);
    for bad in [Stairs { steps: 3, ..s.clone() }, Stairs { steps: 999, ..s.clone() }, Stairs { w: 0.0, ..s.clone() }, Stairs { going: f64::NAN, ..s.clone() }] {
        assert!(bad.geom().is_err(), "{bad:?}");
    }
    // 梯板厚到整段都碰到地板也做得出來
    let low = Stairs { steps: 2, h: 200.0, t: 900.0, ..stairs(StairShape::Straight) };
    assert!(low.side(&low.layout().0[0]).iter().all(|p| p[1] >= 0.0));
    assert_eq!(Stairs::steps_for(3000.0), 17);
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
fn opening_polygons_and_handrails_work_for_all_shapes() {
    for (shape, want_len, want_area) in [
        (StairShape::Straight, 4, 1000.0 * 2700.0),
        (StairShape::Left, 6, 1000.0 * 2200.0 + 1200.0 * 1000.0),
        (StairShape::Right, 6, 1000.0 * 2200.0 + 1200.0 * 1000.0),
        (StairShape::BackLeft, 4, 2100.0 * 2200.0),
        (StairShape::BackRight, 4, 2100.0 * 2200.0),
    ] {
        let s = stairs(shape);
        let poly = s.opening_polygon();
        assert_eq!(poly.len(), want_len, "{shape:?}");
        let signed = crate::sketch::signed_area_2d(&poly);
        assert!(signed > 0.0 && (signed - want_area).abs() < 1e-3, "{shape:?} {signed} vs {want_area}");
        for rail in [RailSide::Left, RailSide::Right, RailSide::Both] {
            let with_rail = Stairs { rail, ..s.clone() };
            let geom = with_rail.geom().unwrap_or_else(|e| panic!("{shape:?} {rail:?}: {e}"));
            assert_right_handed(&geom);
        }
    }
    let plain_json = serde_json::to_string(&stairs(StairShape::Straight)).unwrap();
    assert!(!plain_json.contains("rail"), "{plain_json}");
    let back: Stairs = serde_json::from_str(&plain_json).unwrap();
    assert_eq!((back.rail, back.rail_h), (RailSide::None, DEFAULT_RAIL_H));
    for bad_h in [100.0, 3000.0, f64::NAN] {
        assert!(Stairs { rail: RailSide::Both, rail_h: bad_h, ..stairs(StairShape::Straight) }.geom().is_err());
    }
}


#[test]
fn area_and_volume_match_flights_and_landing() {
    let straight = stairs(StairShape::Straight);
    assert!((straight.area() - 9.0 * 300.0 * 1000.0).abs() < 1e-6);
    let side_a = area(&straight.side(&straight.layout().0[0]));
    assert!((straight.volume() - side_a * 1000.0).abs() < 1e-3);

    let turn = stairs(StairShape::Left);
    // 4 + 4 treads of 300x1000 plus 1000x1000 landing
    assert!((turn.area() - (8.0 * 300.0 * 1000.0 + 1000.0 * 1000.0)).abs() < 1e-6);
    let (flights, landing) = turn.layout();
    let expected_v = flights.iter().map(|f| area(&turn.side(f)) * 1000.0).sum::<f64>()
        + 1000.0 * 1000.0 * (turn.t + turn.riser()).min(landing.unwrap().0.z);
    assert!((turn.volume() - expected_v).abs() < 1e-3);

    let bad = Stairs { w: 0.0, ..straight };
    assert_eq!(bad.area(), 0.0);
    assert_eq!(bad.volume(), 0.0);
}
