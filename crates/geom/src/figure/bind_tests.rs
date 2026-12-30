use super::*;
use crate::figure::{POINTS, Rig, carried};
use glam::DQuat;

/// 站著、手往兩邊張開的人（mm）。
fn person() -> Body {
    Body::guess([-900.0, -150.0, 0.0], [900.0, 150.0, 1800.0])
}

/// 從 `a` 到 `b` 的方柱，沿長邊切 `n` 段。
fn post(a: DVec3, b: DVec3, half: f64, n: u32) -> WeldedMesh {
    let along = (b - a).normalize();
    let (u, v) = along.any_orthonormal_pair();
    let mut mesh = WeldedMesh { positions: vec![], indices: vec![] };
    for i in 0..=n {
        let at = a.lerp(b, f64::from(i) / f64::from(n));
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.positions.extend((at + (u * x + v * y) * half).to_array().map(|c| c as f32));
        }
    }
    for i in 0..n {
        for k in 0..4 {
            let (p, q) = (i * 4 + k, i * 4 + (k + 1) % 4);
            mesh.indices.extend([p, q, q + 4, p, q + 4, p + 4]);
        }
    }
    let top = n * 4;
    mesh.indices.extend([0, 2, 1, 0, 3, 2, top, top + 1, top + 2, top, top + 2, top + 3]);
    mesh
}

fn mine(skin: &Skin) -> Vec<VertexBones> {
    skin.weights.as_ref().unwrap().vertices().unwrap()
}

#[test]
fn the_guess_stands_inside_the_box_and_is_symmetric() {
    let b = person();
    for i in 0..POINTS {
        let (p, q) = (b.points[i], b.points[Body::twin(i)]);
        assert!(p[0].abs() <= 900.0 && (0.0..=1800.0).contains(&p[2]), "{i} {p:?}");
        assert!((p[0] + q[0]).abs() < 1e-9 && p[2] == q[2] && Body::twin(Body::twin(i)) == i, "{i}");
    }
    // 左手在 +X，面朝 -Y
    assert!(b.points[Role::LeftHand as usize][0] > 0.0 && b.points[18][1] < 0.0);
}

#[test]
fn open_arms_show_where_the_shoulders_are() {
    // 大頭矮身：手臂平舉在身高一半的地方；耳朵也很寬
    let arm = post(DVec3::new(150.0, 0.0, 500.0), DVec3::new(500.0, 0.0, 500.0), 40.0, 12);
    let mut points: Vec<DVec3> = arm.positions.chunks_exact(3).map(|p| DVec3::new(p[0].into(), p[1].into(), p[2].into())).collect();
    points.push(DVec3::new(430.0, 0.0, 800.0));
    points.extend([DVec3::ZERO, DVec3::new(0.0, 0.0, 1000.0)]);
    points.extend(points.clone().iter().map(|p| DVec3::new(-p.x, p.y, p.z)));
    let b = Body::fit(&points);
    let z = |r: Role| b.points[r as usize][2];
    assert!((z(Role::LeftUpperArm) - 500.0).abs() < 1.0 && (z(Role::RightHand) - 500.0).abs() < 1.0, "{b:?}");
    assert!(z(Role::Head) > 500.0 && z(Role::Head) < 600.0 && z(Role::Hips) < 400.0);
    // 斜斜張開的大人
    let arm = post(DVec3::new(200.0, 0.0, 1450.0), DVec3::new(700.0, 0.0, 950.0), 40.0, 20);
    let mut points: Vec<DVec3> = arm.positions.chunks_exact(3).map(|p| DVec3::new(p[0].into(), p[1].into(), p[2].into())).collect();
    points.extend(points.clone().iter().map(|p| DVec3::new(-p.x, p.y, p.z)));
    points.extend([DVec3::ZERO, DVec3::new(0.0, 0.0, 1800.0)]);
    let b = Body::fit(&points);
    assert!((b.points[Role::LeftUpperArm as usize][2] - 1450.0).abs() < 120.0, "{b:?}");
    // 沒有張開手：照大人的比例
    let plain = [DVec3::new(-200.0, -100.0, 0.0), DVec3::new(200.0, 100.0, 1800.0)];
    assert_eq!(Body::fit(&plain), Body::guess(plain[0].to_array(), plain[1].to_array()));
}

#[test]
fn a_rig_gives_the_same_joints_back() {
    let mut body = person();
    body.move_point(Role::LeftHand as usize, [600.0, -50.0, 1200.0], true);
    assert_eq!(body.points[Role::RightHand as usize], [-600.0, -50.0, 1200.0]);
    let mut rig = body.rig("工人".into());
    rig.validate().unwrap();
    let back = Body::of(&rig).unwrap();
    assert!(back.points.iter().flatten().zip(body.points.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-9));
    rig.bones[3].role = None;
    assert!(Body::of(&rig).is_none() && Body::of(&Rig::default()).is_none());
}

#[test]
fn an_arm_bends_at_the_elbow() {
    let body = person();
    let at = |r: Role| DVec3::from(body.points[r as usize]);
    let (shoulder, elbow, hand) = (at(Role::LeftUpperArm), at(Role::LeftForearm), at(Role::LeftHand));
    let mesh = post(shoulder, hand, 40.0, 40);
    let skin = bind_mesh(&body, &mesh, "m", DMat4::IDENTITY);
    let vertices = mine(&skin);
    assert_eq!(vertices.len() * 3, mesh.positions.len());
    assert!(vertices.iter().all(|v| (v.iter().map(|(_, w)| w).sum::<f32>() - 1.0).abs() < 1e-3));
    let strongest = |i: usize| Role::ALL[usize::from(vertices[i][0].0)];
    // 前臂轉 90 度：上臂中間不動，靠近手的地方跟著轉
    let rig = body.rig(String::new());
    let mut pose = rig.rest();
    pose[Role::LeftForearm as usize].q = DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2).to_array();
    let carry = skin.carry(&rig.placed(&pose));
    let moved = |i: usize| {
        let p = &mesh.positions[i * 3..][..3];
        let p = [p[0], p[1], p[2]].map(f64::from);
        (DVec3::from(carried(&carry, &vertices[i], p)), DVec3::from(p))
    };
    let near_elbow = elbow.distance(shoulder) / hand.distance(shoulder);
    let ring = |f: f64| (f * 40.0) as usize * 4;
    assert_eq!((strongest(ring(near_elbow * 0.5)), strongest(ring(0.75))), (Role::LeftUpperArm, Role::LeftForearm));
    let (to, from) = moved(ring(near_elbow * 0.5));
    assert!(to.distance(from) < 1.0, "{to} {from}");
    let (to, from) = moved(ring(0.75));
    assert!(to.distance(from) > 150.0 && (to.distance(elbow) - from.distance(elbow)).abs() < 5.0, "{to} {from}");
}

#[test]
fn small_pieces_and_solids_follow_one_bone() {
    let body = person();
    let head = DVec3::new(0.0, -90.0, 1700.0);
    let eye = post(head, head + DVec3::new(0.0, 0.0, 20.0), 10.0, 1);
    let vertices = mine(&bind_mesh(&body, &eye, "m", DMat4::IDENTITY));
    assert!(vertices.iter().all(|v| v[0] == vertices[0][0]) && vertices[0][0].0 == Role::Head as u16);
    // 縮小的網格換到人物座標後結果相同
    let small = WeldedMesh { positions: eye.positions.iter().map(|p| p / 10.0).collect(), indices: eye.indices.clone() };
    let same = bind_mesh(&body, &small, "m", DMat4::from_scale(DVec3::splat(10.0)));
    assert_eq!(mine(&same)[0][0].0, Role::Head as u16);
    let hat = bind_whole(&body, [0.0, 0.0, 1790.0]);
    assert!(hat.weights.is_none() && hat.bones[0].0 == Role::Head as u16);
    assert_eq!(bind_to(&body, Role::RightFoot).bones[0].0, Role::RightFoot as u16);
}
