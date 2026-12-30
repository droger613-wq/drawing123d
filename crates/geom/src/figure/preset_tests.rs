use super::*;

/// 手往兩邊張開，或垂在身邊的人。
fn people() -> [Rig; 2] {
    [900.0, 260.0].map(|x| Body::guess([-x, -150.0, 0.0], [x, 150.0, 1800.0]).rig("人".into()))
}

fn at(rig: &Rig, keys: &[Key], secs: f64, role: Role) -> DVec3 {
    let m = rig.motion_from_keys("動作".into(), keys).unwrap();
    rig.placed(&rig.pose(&m.tracks().unwrap(), secs))[role as usize].w_axis.truncate()
}

fn rest(rig: &Rig, role: Role) -> DVec3 {
    rig.placed(&rig.rest())[role as usize].w_axis.truncate()
}

#[test]
fn arms_go_where_the_angles_say_from_any_rest_pose() {
    for rig in people() {
        let shoulder = rest(&rig, Role::RightUpperArm);
        let hand = at(&rig, &[key(0.0, &[])], 0.0, Role::RightHand);
        assert!(hand.z < shoulder.z - 300.0 && (hand.x - shoulder.x).abs() < 120.0, "垂下 {hand}");
        let front = at(&rig, &[key(0.0, &[(Role::RightUpperArm, [-90.0, 0.0, 0.0])])], 0.0, Role::RightHand);
        assert!(front.y < shoulder.y - 300.0 && (front.z - shoulder.z).abs() < 30.0, "往前 {front}");
        let wave = at(&rig, &Preset::Wave.keys(), 0.4, Role::RightHand);
        assert!(wave.z > shoulder.z + 150.0 && wave.x < shoulder.x, "舉起 {wave}");
    }
}

#[test]
fn walking_steps_forward_and_keeps_a_foot_on_the_ground() {
    let [_, rig] = people();
    let walk = Preset::Walk.keys();
    let (left, right) = (at(&rig, &walk, 0.0, Role::LeftFoot), at(&rig, &walk, 0.0, Role::RightFoot));
    assert!(left.y < right.y - 200.0, "左腳在前（-Y） {left} {right}");
    let (left, right) = (at(&rig, &walk, 0.5, Role::LeftFoot), at(&rig, &walk, 0.5, Role::RightFoot));
    assert!(right.y < left.y - 200.0, "換右腳");
    assert!(at(&rig, &walk, 0.0, Role::LeftFoot).distance(at(&rig, &walk, 1.0, Role::LeftFoot)) < 1e-2, "接得起來");
    let hand = at(&rig, &walk, 0.0, Role::LeftHand);
    assert!(hand.y > rest(&rig, Role::LeftUpperArm).y, "手和腳相反 {hand}");
}

#[test]
fn squatting_leaves_the_feet_where_they_are() {
    for rig in people() {
        for preset in [Preset::PickUp, Preset::Sit] {
            let keys = preset.keys();
            for foot in [Role::LeftFoot, Role::RightFoot] {
                let far = at(&rig, &keys, keys[1].secs, foot).distance(rest(&rig, foot));
                assert!(far < 1.0, "{preset:?} {far}");
            }
            let drop = rest(&rig, Role::Hips).z - at(&rig, &keys, keys[1].secs, Role::Hips).z;
            assert!(drop > 250.0, "{preset:?} {drop}");
        }
    }
}

#[test]
fn every_preset_is_a_valid_motion_and_unknown_bones_are_refused() {
    let [mut rig, _] = people();
    for p in Preset::ALL {
        assert_eq!(Preset::from_name(p.name()), Some(p));
        let m = rig.motion_from_keys(p.name().into(), &p.keys()).unwrap();
        assert!(m.secs > 0.5 && !m.tracks().unwrap().is_empty());
        rig.motions.push(m);
    }
    rig.validate().unwrap();
    assert!(rig.motion_from_keys(String::new(), &[]).is_err());
    assert!(rig.motion_from_keys(String::new(), &[key(1.0, &[]), key(0.5, &[])]).is_err());
    rig.bones.truncate(3);
    assert!(rig.motion_from_keys(String::new(), &Preset::Stand.keys()).is_err());
}

#[test]
fn moved_joints_carry_the_body_height_along() {
    let [_, old] = people();
    let mut body = Body::of(&old).unwrap();
    body.points[0][2] += 40.0;
    let mut rig = body.rig("人".into());
    rig.motions = vec![old.motion_from_keys("蹲".into(), &Preset::PickUp.keys()).unwrap()];
    let before = at(&old, &Preset::PickUp.keys(), 0.8, Role::Hips);
    rig.refit(&old);
    let after = rig.placed(&rig.pose(&rig.motions[0].tracks().unwrap(), 0.8))[0].w_axis;
    assert!((after.z - before.z - 40.0).abs() < 1e-2);
}
