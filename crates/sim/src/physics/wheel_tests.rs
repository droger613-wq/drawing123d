use super::super::tests::cube;
use super::super::{Live, MM, PhysBody, PhysBodyKind, PhysSettings};
use super::*;
use glam::DMat4;

const R: f64 = 30.0;
const H: f64 = 12.0;

/// 軸沿 Z 的輪子：外緣倒角 `c`、中心軸孔 `hole`（0 為沒有）。
fn wheel(sides: u32, c: f64, hole: f64) -> MeshShape {
    rounded(sides, c, 1, hole)
}

/// 外緣用 `steps` 段接成圓角；1 段就是倒角。
fn rounded(sides: u32, c: f64, steps: u32, hole: f64) -> MeshShape {
    // 剖面上的 (半徑, 高度)，依序繞一圈
    let corner = |j: u32| {
        let (s, k) = (f64::from(j) / f64::from(steps) * std::f64::consts::FRAC_PI_2).sin_cos();
        (R - c + c * s, H / 2.0 - c + c * k)
    };
    let mut profile: Vec<(f64, f64)> = (0..=steps).map(corner).map(|(r, z)| (r, -z)).collect();
    profile.extend((0..=steps).rev().map(corner));
    if c == 0.0 {
        profile = vec![(R, -H / 2.0), (R, H / 2.0)];
    }
    if hole > 0.0 {
        profile.extend([(hole, H / 2.0), (hole, -H / 2.0)]);
    }
    let rings = profile.len() as u32;
    let mut positions = Vec::new();
    for &(r, z) in &profile {
        positions.extend((0..sides).map(|i| {
            let a = f64::from(i) / f64::from(sides) * std::f64::consts::TAU;
            [r * a.cos(), r * a.sin(), z]
        }));
    }
    let at = |k: u32, i: u32| k * sides + i % sides;
    let mut indices = Vec::new();
    let walls = if hole > 0.0 { rings } else { rings - 1 };
    for k in 0..walls {
        let n = (k + 1) % rings;
        for i in 0..sides {
            indices.extend([[at(k, i), at(k, i + 1), at(n, i + 1)], [at(k, i), at(n, i + 1), at(n, i)]]);
        }
    }
    if hole == 0.0 {
        for i in 1..sides - 1 {
            indices.extend([[at(0, 0), at(0, i + 1), at(0, i)], [at(rings - 1, 0), at(rings - 1, i), at(rings - 1, i + 1)]]);
        }
    }
    MeshShape { positions, indices, mode: ShapeMode::Mesh }
}

/// 立起來、軸沿 Y，放在地面上往 X 滾。
fn standing(mesh: MeshShape, speed: f64) -> PhysBody {
    let world = DMat4::from_translation(DVec3::new(0.0, 0.0, R)) * DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2);
    let mut b = PhysBody::new(mesh, world.to_cols_array(), PhysBodyKind::Dynamic);
    b.density = Some(1000.0);
    b.linvel = [speed, 0.0, 0.0];
    b
}

fn ground() -> PhysSettings {
    PhysSettings { ground_height_mm: Some(0.0), ..Default::default() }
}

#[test]
fn chamfers_and_axle_holes_are_recognised() {
    let scale = DVec3::splat(MM);
    for (c, hole) in [(1.5, 0.0), (0.0, 4.0), (1.5, 4.0)] {
        let w = find(&wheel(63, c, hole), scale).unwrap_or_else(|| panic!("倒角 {c}、孔 {hole}"));
        assert!((w.radius - R * MM).abs() < 1e-5 && (w.border - c * MM).abs() < 1e-5, "{} {}", w.radius, w.border);
        assert!((w.hole - hole * MM).abs() < 1e-5, "{}", w.hole);
    }
    // 圓角：CAD 畫出來的有十幾段，匯入的可能只有幾段
    for (steps, hole) in [(16, 0.0), (16, 4.0), (3, 0.0), (40, 4.0)] {
        let w = find(&rounded(63, 2.0, steps, hole), scale).unwrap_or_else(|| panic!("圓角 {steps} 段、孔 {hole}"));
        assert!((w.border - 2.0 * MM).abs() < 1e-5 && (w.hole - hole * MM).abs() < 1e-5, "{} {}", w.border, w.hole);
    }
    // 六角、十二角、大孔的環都不是
    for (sides, c, hole) in [(6, 0.0, 0.0), (12, 1.5, 0.0), (12, 0.0, 4.0), (63, 0.0, 24.0)] {
        assert!(find(&wheel(sides, c, hole), scale).is_none(), "{sides} 邊、孔 {hole}");
    }
}

#[test]
fn holed_and_chamfered_wheels_roll_and_keep_their_weight() {
    for (c, steps, hole) in [(1.5, 1, 0.0), (0.0, 1, 4.0), (1.5, 1, 4.0), (2.0, 16, 0.0), (2.0, 16, 4.0)] {
        let mut l = Live::new(vec![standing(rounded(63, c, steps, hole), 200.0)], &[], &ground()).unwrap();
        let weight = l.scene.world.rb_set[l.scene.handles[0]].mass();
        let real = solid::volume(&rounded(63, c, steps, hole)) * 1e-9 * 1000.0;
        assert!((weight - real).abs() < real * 0.01, "重量 {weight}，應為 {real}");
        (0..600).for_each(|_| drop(l.advance(1.0 / 60.0)));
        let end = l.world(0);
        assert!((end[12] - 272.0).abs() < 30.0 && (end[14] - R).abs() < 0.5, "倒角 {c}、孔 {hole}：{end:?}");
    }
}

#[test]
fn a_wheel_on_a_peg_keeps_its_hole() {
    let flat = |mesh, z: f64| PhysBody::new(mesh, DMat4::from_translation(DVec3::new(0.0, 0.0, z)).to_cols_array(), PhysBodyKind::Dynamic);
    let mut washer = flat(wheel(63, 0.0, 8.0), H / 2.0);
    washer.density = Some(1000.0);
    // 8×8×40 的插銷穿過軸孔
    let mut peg = flat(cube(100.0), 20.0);
    peg.world = DMat4::from_scale_rotation_translation(DVec3::new(0.08, 0.08, 0.4), glam::DQuat::IDENTITY, DVec3::new(0.0, 0.0, 20.0)).to_cols_array();
    peg.kind = PhysBodyKind::Fixed;
    // 只看有沒有保留孔；拆解出來的外形套在插銷上好不好，是原本就有的行為
    let filled = |bodies| Live::new(bodies, &[], &ground()).unwrap().scene.wheels[0].is_some();
    assert!(filled(vec![washer.clone()]));
    assert!(!filled(vec![washer, peg]));
}
