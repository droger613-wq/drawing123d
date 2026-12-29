//! 剖面顯示貼齊實體的面時的裁切。
use super::*;

/// x = 10 上的一片三角形，法線朝 `nx`，接一條同平面的框線。
fn face_at_ten(nx: f32) -> DisplayMesh {
    DisplayMesh {
        positions: vec![10.0, 0.0, 0.0, 10.0, 5.0, 0.0, 10.0, 0.0, 5.0],
        normals: [nx, 0.0, 0.0].repeat(3),
        uv: Vec::new(),
        indices: vec![0, 1, 2],
        faces: Vec::new(),
        edges: vec![10.0, 0.0, 0.0, 10.0, 5.0, 0.0],
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: BBox::default(),
    }
}

#[test]
fn only_the_face_of_the_kept_side_stays() {
    let top = clip_mesh(&face_at_ten(1.0), &DMat4::IDENTITY, 0, 10.0);
    assert_eq!((top.indices.len(), top.edges.len()), (3, 6));
    let bottom = clip_mesh(&face_at_ten(-1.0), &DMat4::IDENTITY, 0, 10.0);
    assert!(bottom.indices.is_empty() && bottom.edges.is_empty());
}
