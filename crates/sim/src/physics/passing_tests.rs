use super::super::tests::{cube, dynamic_cube, translate, wake_cube};
use super::super::{Live, PhysBody, PhysBodyKind, PhysSettings, simulate};

const STEP: f64 = 1.0 / 240.0;

fn no_gravity(duration: f64) -> PhysSettings {
    PhysSettings { gravity_mm_s2: [0.0; 3], ground_height_mm: None, duration, dt: STEP, ..Default::default() }
}

#[test]
fn flying_past_goes_straight() {
    for speed in [600.0, 1500.0] {
        for (k, gap) in [10.0, 5.0, 1.0].into_iter().cycle().take(12).enumerate() {
            let mut flying = dynamic_cube(translate(-300.0 - k as f64, 100.0 + gap, 0.0));
            flying.linvel = [speed, 0.0, 0.0];
            let other = match k % 2 {
                0 => dynamic_cube(translate(0.0, 0.0, 0.0)),
                _ => wake_cube(translate(0.0, 0.0, 0.0)),
            };
            let r = simulate(&[flying, other], &[], &no_gravity(600.0 / speed), None).unwrap();
            let last = r.poses.last().unwrap();
            assert!((last[0][13] - 100.0 - gap).abs() < 0.01 && last[0][12] > 200.0, "{gap} mm、{speed}：{:?}", last[0]);
            assert!(last[1][12].abs() < 0.01 && last[1][13].abs() < 0.01, "{gap} mm、{speed}：{:?}", last[1]);
        }
    }
}

#[test]
fn a_turning_door_moves_only_what_it_reaches() {
    // 100 mm 方塊繞中心轉，角離中心 70.7 mm
    for (gap, moves) in [(10.0, false), (2.0, false), (-5.0, true)] {
        let bodies = vec![PhysBody::new(cube(100.0), translate(0.0, 0.0, 0.0), PhysBodyKind::Fixed), dynamic_cube(translate(0.0, 120.72 + gap, 0.0))];
        let mut l = Live::new(bodies, &[], &no_gravity(1.0)).unwrap();
        for k in 1..=240 {
            let turn = glam::DMat4::from_rotation_z(f64::from(k) / 240.0 * std::f64::consts::TAU);
            l.carry(0, &turn.to_cols_array());
            l.advance(STEP);
        }
        let off = (l.world(1)[13] - 120.72 - gap).abs() + l.world(1)[12].abs();
        assert_eq!(off > 1.0, moves, "間隔 {gap}：移動 {off}");
    }
}
