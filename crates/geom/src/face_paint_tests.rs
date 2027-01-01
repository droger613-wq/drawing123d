use super::*;
use crate::{BBox, FaceRange};

/// 一個 `w`×`d`×`h` 的箱子：每面兩個三角形，面 0..6 是 -X +X -Y +Y -Z +Z。
fn cube(w: f64, d: f64, h: f64) -> DisplayMesh {
    let size = [w, d, h];
    let mut m = only_faces(
        &DisplayMesh {
            positions: vec![],
            normals: vec![],
            uv: vec![],
            indices: vec![],
            faces: vec![],
            edges: vec![],
            edge_ranges: vec![],
            volume: 0.0,
            bbox: BBox { min: [0.0; 3], max: size },
        },
        |_| true,
        None,
    );
    for face in 0..6 {
        let (k, top) = (face / 2, face % 2 == 1);
        let (a, b) = if top { ((k + 1) % 3, (k + 2) % 3) } else { ((k + 2) % 3, (k + 1) % 3) };
        let at = (m.positions.len() / 3) as u32;
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let mut p = [0.0; 3];
            (p[k], p[a], p[b]) = (if top { size[k] } else { 0.0 }, size[a] * x, size[b] * y);
            m.positions.extend(p.map(|v| v as f32));
            let mut n = [0.0f32; 3];
            n[k] = if top { 1.0 } else { -1.0 };
            m.normals.extend(n);
        }
        m.faces.push(FaceRange { start: (m.indices.len() / 3) as u32, count: 2 });
        m.indices.extend([at, at + 1, at + 2, at, at + 2, at + 3]);
    }
    m
}

fn paint(point: Vec3, normal: Vec3) -> FacePaint {
    FacePaint { point, normal, color: "#ff0000".into(), mat: None, place: TexturePlace::default() }
}

#[test]
fn the_face_is_found_again_after_the_solid_changes() {
    let top = paint([5.0, 5.0, 10.0], [0.0, 0.0, 1.0]);
    assert_eq!(face_of(&cube(20.0, 20.0, 10.0), &top), Some(5));
    assert_eq!(face_of(&cube(60.0, 20.0, 35.0), &top), Some(5), "變寬變高");
    assert_eq!(face_of(&cube(4.0, 4.0, 10.0), &top), Some(5), "縮到點的旁邊");
    let side = paint([20.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    assert_eq!(face_of(&cube(20.0, 20.0, 10.0), &side), Some(1));
    let slope = paint([5.0, 5.0, 10.0], [0.0, 0.7, 0.7]);
    assert_eq!(face_of(&cube(20.0, 20.0, 10.0), &slope), None, "沒有這個朝向的面");
}

#[test]
fn painting_the_same_face_again_replaces_it() {
    let m = cube(20.0, 20.0, 10.0);
    let old = [paint([5.0, 5.0, 10.0], [0.0, 0.0, 1.0]), paint([20.0, 5.0, 5.0], [1.0, 0.0, 0.0])];
    let new = with_paint(&m, &old, paint([1.0, 1.0, 10.0], [0.0, 0.0, 1.0]));
    assert_eq!(new.iter().map(|p| p.point).collect::<Vec<_>>(), [[20.0, 5.0, 5.0], [1.0, 1.0, 10.0]]);
    let faces = painted_faces(&m, &new);
    assert_eq!(faces, [None, Some(0), None, None, None, Some(1)]);
}

#[test]
fn the_texture_moves_turns_and_grows_on_the_face() {
    let mut p = paint([20.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    let near = |a: [f32; 2], b: [f32; 2]| assert!((a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5, "{a:?} {b:?}");
    near(p.uv([20.0, 50.0, 100.0], 100.0), [0.5, -1.0]);
    p.place.offset = [50.0, 0.0];
    near(p.uv([20.0, 50.0, 100.0], 100.0), [0.0, -1.0]);
    p.place.scale = 2.0;
    near(p.uv([20.0, 50.0, 100.0], 100.0), [0.0, -0.5]);
    p.place.angle = 90.0;
    near(p.uv([20.0, 50.0, 100.0], 100.0), [0.5, 0.0]);
    // 每個朝向都是右手座標，貼圖不會左右相反
    for n in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [0.6, 0.0, 0.8]] {
        let (u, v) = face_axes(n);
        assert!((DVec3::from_array(u).cross(DVec3::from_array(v)) - DVec3::from_array(n)).length() < 1e-9, "{n:?}");
    }
}

#[test]
fn a_part_of_the_mesh_keeps_its_own_points() {
    let m = cube(20.0, 20.0, 10.0);
    let uv = |p: Vec3| [p[0] as f32, p[1] as f32];
    let top = only_faces(&m, |f| f == 5, Some(&uv));
    assert_eq!((top.positions.len(), top.uv.len(), top.indices.len(), top.faces.len()), (12, 8, 6, 1));
    assert!(top.positions.chunks_exact(3).all(|p| p[2] == 10.0));
    let rest = only_faces(&m, |f| f != 5, None);
    assert_eq!((rest.faces.len(), rest.faces[4].start), (5, 8));
}
