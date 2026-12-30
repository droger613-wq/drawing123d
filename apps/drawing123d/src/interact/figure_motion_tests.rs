use super::*;
use geom::figure::{Body, Preset};

fn draft() -> MotionDraft {
    let rig = Body::guess([-500.0, -100.0, 0.0], [500.0, 100.0, 1800.0]).rig("人".into());
    MotionDraft::new("g".into(), rig, "新動作".into(), None).unwrap()
}

#[test]
fn turning_a_bone_keeps_the_pose_at_that_time() {
    let mut d = draft();
    let arm = Role::LeftForearm as usize;
    (d.bone, d.at) = (Some(arm), 0.5);
    let q = DQuat::from_rotation_x(-1.0).to_array();
    d.change(|pose| pose[arm].q = q);
    assert_eq!((d.times().collect::<Vec<_>>(), d.key()), (vec![0.0, 0.5], Some(1)));
    // 中間慢慢轉過去
    d.at = 0.25;
    let half = DQuat::from_array(d.pose()[arm].q).to_axis_angle().1;
    assert!((half.abs() - 0.5).abs() < 1e-6 && d.key().is_none(), "{half}");
    d.close_loop();
    assert_eq!((d.at, d.times().count(), d.shortest()), (1.0, 3, 1.0));

    // 存起來再打開是同一個動作
    let rig = d.finish();
    let id = rig.motions[0].id.clone();
    let mut again = MotionDraft::new("g".into(), rig, String::new(), Some(&id)).unwrap();
    assert_eq!((again.name.as_str(), again.times().count(), again.secs), ("新動作", 3, 1.0));
    again.at = 0.5;
    assert!(again.pose()[arm].q.iter().zip(&q).all(|(a, b)| (a - b).abs() < 1e-6));
    again.remove_key();
    again.set_height(-50.0);
    assert!((again.height() + 50.0).abs() < 1e-9);
    assert_eq!(again.finish().motions.len(), 1, "改原來的，不是多一段");
}

#[test]
fn dragging_a_ring_turns_the_bone_about_itself() {
    let mut d = draft();
    let arm = Role::LeftForearm as usize;
    let place = DMat4::from_scale_rotation_translation(DVec3::splat(2.0), DQuat::from_rotation_z(0.7), DVec3::new(10.0, 20.0, 30.0));
    d.bone = Some(arm);
    // 上臂先轉一點：前臂要照自己的方向轉
    d.change(|pose| pose[arm - 1].q = DQuat::from_rotation_y(0.4).to_array());
    let frame = d.frame(arm, &place);
    let (c, x, y) = (frame.w_axis.truncate(), frame.x_axis.truncate(), frame.y_axis.truncate());
    let ray = |p: DVec3| ((p + frame.z_axis.truncate() * 100.0).as_vec3(), (-frame.z_axis.truncate()).as_vec3());
    d.begin(2, &place, ray(c + x * 50.0));
    d.update(ray(c + (x + y) * 50.0));
    assert!(d.end());
    let (axis, angle) = DQuat::from_array(d.pose()[arm].q).to_axis_angle();
    assert!((angle - std::f64::consts::FRAC_PI_4).abs() < 1e-3 && axis.z > 0.999, "{axis} {angle}");
}

#[test]
fn playing_wraps_around() {
    let mut d = draft();
    d.tick(0.3);
    assert_eq!(d.at, 0.0);
    d.playing = true;
    (0..4).for_each(|_| d.tick(0.3));
    assert!((d.at - 0.2).abs() < 1e-9);
    assert_eq!(super::super::figure_motion_panel::PRESETS.len(), Preset::ALL.len());
}
