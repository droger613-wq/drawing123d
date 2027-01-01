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
