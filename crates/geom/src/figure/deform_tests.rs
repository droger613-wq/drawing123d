use super::*;
use crate::figure::short;
use glam::DQuat;

/// 從原點往上 200 mm 的一片三角形，下半跟著 0、上半跟著 1（在 100 mm 處彎）。
fn strip() -> (WeldedMesh, DisplayMesh, Skin) {
    let mesh = WeldedMesh { positions: vec![0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0, 200.0], indices: vec![0, 1, 2] };
    // 畫面的頂點順序不同，還多一個重複的
    let order = [2, 0, 1, 2];
    let positions: Vec<f32> = order.iter().flat_map(|i| mesh.positions[i * 3..i * 3 + 3].to_vec()).collect();
    let shown = DisplayMesh {
        normals: [0.0, -1.0, 0.0].repeat(4),
        positions,
        uv: vec![],
        indices: vec![1, 2, 0],
        faces: vec![],
        edges: mesh.positions[3..9].to_vec(),
        edge_ranges: vec![],
        volume: 0.0,
        bbox: BBox::default(),
    };
    let one = |b: u16| -> VertexBones { [(b, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)] };
    let bones = vec![(0, short(DMat4::IDENTITY)), (1, short(DMat4::from_translation(DVec3::new(0.0, 0.0, -100.0))))];
    (mesh, shown, Skin { bones, weights: Some(Weights::new("m".into(), &[one(0), one(0), one(1)])) })
}

/// 上面那根骨頭往 -Y 倒 90 度。
fn leaning() -> [DMat4; 2] {
    let q = DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
    [DMat4::IDENTITY, DMat4::from_rotation_translation(q, DVec3::new(0.0, 0.0, 100.0))]
}

fn near(a: &[f32], b: [f32; 3]) {
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} {b:?}");
}

#[test]
fn points_edges_and_normals_follow_their_bones() {
    let (mesh, shown, skin) = strip();
    let bent = Worn::new(&skin, DMat4::IDENTITY, &shown, Some((&mesh, "m"))).bend(&shown, &leaning());
    near(&bent.positions[0..3], [0.0, -100.0, 100.0]);
    near(&bent.positions[6..9], [10.0, 0.0, 0.0]);
    near(&bent.edges[3..6], [0.0, -100.0, 100.0]);
    near(&bent.normals[0..3], [0.0, 0.0, -1.0]);
    assert_eq!((bent.bbox.min, bent.bbox.max), ([0.0, -100.0, 0.0], [10.0, 0.0, 100.0]));
}

#[test]
fn a_moved_and_scaled_object_bends_the_same() {
    let (mesh, shown, skin) = strip();
    let place = DMat4::from_scale(DVec3::splat(10.0));
    let small = |v: &[f32]| v.iter().map(|x| x / 10.0).collect::<Vec<_>>();
    let mesh = WeldedMesh { positions: small(&mesh.positions), ..mesh };
    let shown = DisplayMesh { positions: small(&shown.positions), edges: small(&shown.edges), ..shown };
    let bent = Worn::new(&skin, place, &shown, Some((&mesh, "m"))).bend(&shown, &leaning());
    near(&bent.positions[0..3], [0.0, -10.0, 10.0]);
}

#[test]
fn bones_without_weight_do_not_move_anything() {
    let (_, _, mut skin) = strip();
    assert_eq!(skin.movers(), [0, 1]);
    skin.bones.push((7, short(DMat4::IDENTITY)));
    assert_eq!(skin.movers(), [0, 1]);
    assert_eq!(Skin { weights: None, ..skin }.movers(), [0]);
}

#[test]
fn a_changed_mesh_follows_the_first_bone_as_a_whole() {
    let (mesh, shown, skin) = strip();
    let bent = Worn::new(&skin, DMat4::IDENTITY, &shown, Some((&mesh, "別的"))).bend(&shown, &leaning());
    assert_eq!(bent.positions, shown.positions);
    let hat = Skin { bones: vec![skin.bones[1]], weights: None };
    let bent = Worn::new(&hat, DMat4::IDENTITY, &shown, None).bend(&shown, &leaning());
    near(&bent.positions[3..6], [0.0, 100.0, 100.0]);
}
