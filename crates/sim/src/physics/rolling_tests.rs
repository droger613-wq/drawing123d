use super::super::tests::cube;
use super::super::{Live, PhysBody, PhysBodyKind, PhysSettings};
use crate::{MeshShape, ShapeMode};
use glam::{DMat4, DVec3};

const R: f64 = 12.0;

/// 沿 Z 的柱子，中心在原點。
pub(in super::super) fn prism(sides: u32, r: f64, h: f64) -> MeshShape {
    let ring = |z: f64| (0..sides).map(move |i| {
        let a = f64::from(i) / f64::from(sides) * std::f64::consts::TAU;
        [r * a.cos(), r * a.sin(), z]
    });
    let positions: Vec<[f64; 3]> = ring(-h / 2.0).chain(ring(h / 2.0)).collect();
    let mut indices = Vec::new();
    for i in 0..sides {
        let j = (i + 1) % sides;
        indices.extend([[i, j, sides + j], [i, sides + j, sides + i]]);
        if i > 0 && j > 0 {
            indices.extend([[0, j, i], [sides, sides + i, sides + j]]);
        }
    }
    MeshShape { positions, indices, mode: ShapeMode::Mesh }
}

/// 躺著、軸沿 Y 的圓柱，放在 z = 0 上。
fn lying(speed: f64) -> PhysBody {
    let world = DMat4::from_translation(DVec3::new(0.0, 0.0, R)) * DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2);
    let mut b = PhysBody::new(prism(62, R, 20.0), world.to_cols_array(), PhysBodyKind::Dynamic);
    b.density = Some(1000.0);
    b.linvel = [speed, 0.0, 0.0];
    b
}

/// 上面在 z = 0 的方塊地板。
fn floor() -> PhysBody {
    let world = DMat4::from_scale_rotation_translation(DVec3::new(20.0, 20.0, 1.0), glam::DQuat::IDENTITY, DVec3::new(0.0, 0.0, -50.0));
    PhysBody::new(cube(100.0), world.to_cols_array(), PhysBodyKind::Fixed)
}

fn roll(body: PhysBody, on_floor: bool, gravity: [f64; 3], secs: u32) -> [f64; 3] {
    let mut bodies = vec![body];
    if on_floor {
        bodies.push(floor());
    }
    let ground = (!on_floor).then_some(0.0);
    let settings = PhysSettings { ground_height_mm: ground, gravity_mm_s2: gravity, ..Default::default() };
    let mut l = Live::new(bodies, &[], &settings).unwrap();
    (0..secs * 60).for_each(|_| drop(l.advance(1.0 / 60.0)));
    let w = l.world(0);
    [w[12], w[13], w[14]]
}

const DOWN: [f64; 3] = [0.0, 0.0, -9810.0];

#[test]
fn a_cylinder_rolls_and_then_stops() {
    // 由滑轉滾後速度剩 2/3，之後每秒慢 32.7 mm/s
    for (speed, far) in [(30.0, 6.0), (100.0, 68.0), (200.0, 272.0)] {
        for on_floor in [false, true] {
            let end = roll(lying(speed), on_floor, DOWN, 10);
            assert!((end[0] - far).abs() < 3.0 + far * 0.1, "每秒 {speed} mm、方塊地板 {on_floor}：{end:?}");
            assert!(end[1].abs() < 5.0 && (end[2] - R).abs() < 0.3, "{end:?}");
        }
    }
}

#[test]
fn a_resting_cylinder_stays_and_a_slope_moves_it() {
    for on_floor in [false, true] {
        let still = roll(lying(0.0), on_floor, DOWN, 5);
        assert!(still[0].abs() < 1.0, "方塊地板 {on_floor}：{still:?}");
        // 3 度的坡
        let (s, c) = 3.0_f64.to_radians().sin_cos();
        let down = roll(lying(0.0), on_floor, [9810.0 * s, 0.0, -9810.0 * c], 1);
        assert!((down[0] - 154.0).abs() < 15.0, "方塊地板 {on_floor}：{down:?}");
    }
}

#[test]
fn a_fixed_cylinder_rolls_after_it_is_set_free() {
    let mut b = lying(0.0);
    b.kind = PhysBodyKind::Fixed;
    // 重心離原點 30 mm
    b.shape.positions.iter_mut().for_each(|p| p[2] += 30.0);
    let settings = PhysSettings { ground_height_mm: Some(0.0), ..Default::default() };
    let mut l = Live::new(vec![b], &[], &settings).unwrap();
    l.set_kind(0, PhysBodyKind::Dynamic).unwrap();
    l.push(0, [200.0, 0.0, 0.0]);
    (0..600).for_each(|_| drop(l.advance(1.0 / 60.0)));
    assert!((l.world(0)[12] - 272.0).abs() < 30.0, "{:?}", l.world(0));
}
