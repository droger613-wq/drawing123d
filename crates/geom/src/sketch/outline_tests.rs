use super::*;
use crate::mesh_data::{BBox, FaceRange};

fn line(a: Vec2, b: Vec2) -> SketchEntity {
    SketchEntity::Line { id: "l".into(), a, b }
}

fn rect(w: f64, h: f64) -> Vec<SketchEntity> {
    let p = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    as_outline((0..4).map(|i| line(p[i], p[(i + 1) % 4])).collect())
}

fn circle(c: Vec2, r: f64) -> SketchEntity {
    SketchEntity::Circle { id: "c".into(), c, r }
}

#[test]
fn only_lines_that_reach_the_edges_divide_a_face() {
    let face = rect(100.0, 60.0);
    assert!(face.iter().all(is_outline));
    assert!(divides(&[line([30.0, 0.0], [30.0, 60.0])], &face));
    assert!(!divides(&[line([30.0, 0.0], [30.0, 40.0])], &face), "只碰到一邊");
    assert!(!divides(&[circle([50.0, 30.0], 10.0)], &face), "畫在中間的圓照原本的方式用");
    let bent = [line([0.0, 20.0], [20.0, 20.0]), line([20.0, 20.0], [20.0, 0.0])];
    assert!(!divides(&bent[..1], &face) && divides(&bent, &face));
}

#[test]
fn a_hole_in_the_face_is_not_a_piece() {
    let mut face = rect(100.0, 60.0);
    face.push(circle([70.0, 30.0], 10.0));
    let face = as_outline(face);
    let mut ents = face.clone();
    ents.push(line([30.0, 0.0], [30.0, 60.0]));
    assert!(divides(&ents[5..], &face));
    let regions = region_entities(&ents);
    assert_eq!(profile_chains(&regions).len(), 3, "孔也要交給核心，才挖得掉");
    assert!(in_hollow(&regions, [70.0, 30.0]));
    assert!(!in_hollow(&regions, [10.0, 30.0]) && !in_hollow(&regions, [95.0, 5.0]));
    assert_eq!(profile_chains(&profile_at(&ents, [95.0, 5.0])).len(), 2);
    assert_eq!(profile_chains(&profile_at(&ents, [10.0, 5.0])).len(), 1);
}

#[test]
fn drawn_lines_follow_the_new_edges() {
    let mut ents = rect(100.0, 60.0);
    ents.extend([line([30.0, 0.0], [30.0, 60.0]), line([0.0, 0.0], [100.0, 60.0]), line([40.0, 10.0], [45.0, 20.0])]);
    let out = reattach(&ents, &rect(150.0, 90.0));
    assert_eq!(out.len(), 7);
    let has = |a: Vec2, b: Vec2| out.iter().any(|e| matches!(e, SketchEntity::Line { a: p, b: q, .. } if dist2(*p, a) < 1e-9 && dist2(*q, b) < 1e-9));
    assert!(has([30.0, 0.0], [30.0, 90.0]), "離左邊的距離不變，接到新的上緣");
    assert!(has([0.0, 0.0], [150.0, 90.0]), "角對角");
    assert!(has([40.0, 10.0], [45.0, 20.0]), "沒接在邊上的不動");
    // 輪廓的邊變多了：接到最近的邊
    let mut more = rect(150.0, 90.0);
    more.push(circle([120.0, 50.0], 5.0));
    let out = reattach(&ents, &as_outline(more));
    assert!(out.iter().any(|e| matches!(e, SketchEntity::Line { a, b, .. } if *a == [30.0, 0.0] && b[0] == 30.0)));
}

/// 每個面是一片朝上的矩形：`[x0, y0, x1, y1, z]`。
fn plates(list: &[[f32; 5]]) -> DisplayMesh {
    let mut m = DisplayMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uv: Vec::new(),
        indices: Vec::new(),
        faces: Vec::new(),
        edges: Vec::new(),
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: BBox { min: [0.0; 3], max: [0.0; 3] },
    };
    for [x0, y0, x1, y1, z] in list {
        let k = (m.positions.len() / 3) as u32;
        m.positions.extend([*x0, *y0, *z, *x1, *y0, *z, *x1, *y1, *z, *x0, *y1, *z]);
        m.faces.push(FaceRange { start: m.indices.len() as u32 / 3, count: 2 });
        m.indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
    m
}

#[test]
fn finding_the_face_again_after_a_change() {
    let same = DMat4::IDENTITY.to_cols_array();
    let around = Some([0.0, 0.0, 10.0, 10.0]);
    let m = plates(&[[50.0, 0.0, 60.0, 10.0, 0.0], [0.0, 0.0, 5.0, 10.0, 8.0], [5.0, 0.0, 10.0, 10.0, 0.0]]);
    assert_eq!(find_face(&m, &same, 0, around), Some((2, 0.0)), "同一平面、蓋得到的優先，編號變了沒關係");
    let m = plates(&[[0.0, 0.0, 10.0, 10.0, 8.0]]);
    assert_eq!(find_face(&m, &same, 0, around), Some((0, 8.0)), "面升高了");
    assert_eq!(find_face(&plates(&[[50.0, 0.0, 60.0, 10.0, 0.0]]), &same, 0, around), None, "面不見了");
    let down = DMat4::from_rotation_x(std::f64::consts::PI).to_cols_array();
    assert_eq!(find_face(&m, &down, 0, None), None, "背面不算");
}
