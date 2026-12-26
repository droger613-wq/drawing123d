use super::super::tests::{cube, translate};
use super::super::{PhysJoint, PhysJointKind, PhysSettings};
use super::*;

fn body(x: f64, kind: PhysBodyKind) -> PhysBody {
    let mut b = PhysBody::new(cube(100.0), translate(x, 0.0, 200.0), kind);
    b.density = Some(1000.0);
    b
}

fn settings() -> PhysSettings {
    PhysSettings { ground_height_mm: Some(0.0), ..Default::default() }
}

#[test]
fn shapes_are_shared_and_only_movers_get_a_solid_one() {
    let mut slab = body(400.0, PhysBodyKind::Fixed);
    slab.shape = cube(300.0);
    let bodies = vec![body(0.0, PhysBodyKind::Dynamic), body(200.0, PhysBodyKind::Fixed), slab];
    let mut live = Live::new(bodies, &[], &settings()).unwrap();
    let out = live.viewer_scene(&[false, true, false]);
    let used: Vec<_> = out.bodies.iter().map(|b| (b.still, b.solid)).collect();
    assert_eq!(used, [(None, Some(0)), (Some(1), Some(0)), (Some(2), None)]);
    let ShapePart::Solid { points } = &out.shapes[0][0] else { panic!("{:?}", out.shapes[0]) };
    assert_eq!(points.len(), 8);
    assert!(points.iter().flatten().all(|v| (v.abs() - 0.05).abs() < 1e-9), "公尺 {points:?}");
    let ShapePart::Surface { triangles, .. } = &out.shapes[1][0] else { panic!() };
    assert_eq!(triangles.len(), 12);
    assert_eq!(out.bodies[1].density, 1000.0);
}

#[test]
fn a_given_mass_becomes_density_and_bounce_becomes_a_direction() {
    let mut b = body(0.0, PhysBodyKind::Dynamic);
    (b.mass, b.volume_mm3) = (Some(2.0), Some(1e6));
    b.bounce_dir = Some([0.0, 3.0, 4.0]);
    let mut live = Live::new(vec![b], &[], &settings()).unwrap();
    let out = live.viewer_scene(&[true]).bodies.remove(0);
    assert!((out.density - 2000.0).abs() < 1e-6, "{}", out.density);
    let d = out.bounce.unwrap();
    assert!((d[1] - 0.6).abs() < 1e-12 && (d[2] - 0.8).abs() < 1e-12);
}

#[test]
fn joints_keep_the_frames_the_engine_uses() {
    let rail = PhysJoint {
        kind: PhysJointKind::Slide,
        a: 0,
        b: None,
        anchor_mm: [0.0, 0.0, 200.0],
        axis: [0.0, 1.0, 0.0],
        limits: Some([0.0, 0.05]),
        motor: None,
        contacts_enabled: false,
    };
    let door = PhysJoint { kind: PhysJointKind::Hinge, b: Some(1), limits: None, ..rail.clone() };
    let bodies = vec![body(0.0, PhysBodyKind::Dynamic), body(200.0, PhysBodyKind::Fixed)];
    let mut live = Live::new(bodies, &[rail, door], &settings()).unwrap();
    let out = live.viewer_scene(&[true, false]).joints;
    assert_eq!(out.iter().map(|j| (j.hinge, j.a, j.b)).collect::<Vec<_>>(), [(false, 0, None), (true, 0, Some(1))]);
    // 引擎的座標與公開介面反向，見 add_slide
    assert_eq!(out[0].limits.map(|l| l.map(|v| (v * 1000.0).round())), Some([-50.0, 0.0]));
    assert_eq!(out[0].frames[1][..3], [0.0, 0.0, 0.2]);
    assert!(out[1].limits.is_none() && out[1].motor.is_none() && !out[1].contacts);
}
