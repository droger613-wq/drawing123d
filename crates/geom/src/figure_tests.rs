use super::*;

fn at(p: Vec3) -> Transform {
    Transform { p, ..Default::default() }
}

/// 上臂直立 100 mm，前臂接在上面。
fn arm() -> Rig {
    let bone = |name: &str, parent, p| Bone { name: name.into(), parent, rest: at(p), ..Default::default() };
    Rig { id: "rig_1".into(), name: "手".into(), bones: vec![bone("上臂", None, [0.0; 3]), bone("前臂", Some(0), [0.0, 0.0, 100.0])], motions: vec![] }
}

/// 前臂一秒內朝 +X 彎 90 度。
fn bend() -> Vec<Track> {
    let q = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    let values = DQuat::IDENTITY.to_array().into_iter().chain(q.to_array()).map(|v| v as f32).collect();
    vec![Track { bone: 1, channel: Channel::Turn, step: false, times: vec![0.0, 1.0], values }]
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-2), "{a:?} {b:?}");
}

#[test]
fn a_motion_moves_the_lower_bone_with_the_upper_one() {
    let mut rig = arm();
    let motion = Motion::new(rig.next_motion_id(), "彎手".into(), 1.0, &bend());
    assert_eq!((motion.id.as_str(), motion.secs), ("mo_1", 1.0));
    rig.motions.push(motion);
    rig.validate().unwrap();
    assert_eq!(rig.next_motion_id(), "mo_2");
    let tracks = rig.motions[0].tracks().unwrap();
    assert_eq!(tracks, bend());

    let start = rig.placed(&rig.rest());
    let hand = Skin::rigid(1, start[1].inverse());
    let whole: VertexBones = [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
    let tip = |secs: f64| carried(&hand.carry(&rig.placed(&rig.pose(&tracks, secs))), &whole, [0.0, 0.0, 150.0]);
    near(tip(0.0), [0.0, 0.0, 150.0]);
    let half = 50.0 * std::f64::consts::FRAC_1_SQRT_2;
    near(tip(0.5), [half, 0.0, 100.0 + half]);
    near(tip(9.0), [50.0, 0.0, 100.0]);
}

#[test]
fn a_vertex_between_two_bones_goes_half_way() {
    let rig = arm();
    let placed = rig.placed(&rig.pose(&bend(), 1.0));
    let still = rig.placed(&rig.rest());
    let binds = [0, 1].map(|b: u16| (b, short(still[usize::from(b)].inverse())));
    let vertices: Vec<VertexBones> = vec![[(0, 0.5), (1, 0.5), (0, 0.0), (0, 0.0)], [(1, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]];
    let skin = Skin { bones: binds.to_vec(), weights: Some(Weights::new("m".into(), &vertices)) };
    let back = skin.weights.as_ref().unwrap().vertices().unwrap();
    assert!(back.iter().flatten().zip(vertices.iter().flatten()).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 1e-4));
    let carry = skin.carry(&placed);
    near(carried(&carry, &back[0], [0.0, 0.0, 150.0]), [25.0, 0.0, 125.0]);
    near(carried(&carry, &back[1], [0.0, 0.0, 150.0]), [50.0, 0.0, 100.0]);
}

#[test]
fn step_tracks_hold_and_wrong_ones_are_skipped() {
    let rig = arm();
    let hop = Track { bone: 0, channel: Channel::Move, step: true, times: vec![0.0, 1.0], values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 9.0] };
    let z = |tracks: &[Track], secs| rig.pose(tracks, secs)[0].p[2];
    assert_eq!((z(&[hop.clone()], 0.9), z(&[hop.clone()], 1.0)), (0.0, 9.0));
    for bad in [Track { bone: 7, ..hop.clone() }, Track { values: vec![1.0], ..hop.clone() }, Track { times: vec![1.0, 1.0], ..hop }] {
        assert_eq!(rig.pose(&[bad], 1.0), rig.rest());
    }
}

#[test]
fn broken_files_are_refused() {
    let mut rig = arm();
    rig.bones[0].parent = Some(1);
    assert!(rig.validate().is_err(), "上一層要排在前面");
    let twice = Motion::new("mo_1".into(), "站".into(), 0.0, &[]);
    assert!(Rig { motions: vec![twice.clone(), twice.clone()], ..arm() }.validate().is_err());
    assert!(Motion { data: "AAAA".into(), ..twice }.tracks().is_err());
}
