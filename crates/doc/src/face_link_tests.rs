use crate::{Doc, FaceLink, RegionFill, SceneNode, mat_to_t};
use geom::sketch::outline::as_outline;
use geom::{Geom, PrimKind, SketchEntity, Transform, geom_key};
use glam::{DMat4, DVec3};

fn line(a: [f64; 2], b: [f64; 2]) -> SketchEntity {
    SketchEntity::Line { id: "e_1".into(), a, b }
}

fn outline(w: f64, h: f64) -> Vec<SketchEntity> {
    let p = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    as_outline((0..4).map(|i| line(p[i], p[(i + 1) % 4])).collect())
}

fn cube(size: f64) -> Geom {
    Geom::Prim { kind: PrimKind::Box, params: [("w".to_owned(), size)].into() }
}

/// 一個實體，頂面高 10，上面一張被線分成兩塊的草圖。
fn setup() -> (Doc, String, String) {
    let mut doc = Doc::default();
    let host = doc.add_solid(cube(40.0), Transform { p: [5.0, 0.0, 0.0], ..Default::default() }, "牆", None);
    let at = Transform { p: [0.0, 0.0, 10.0], ..Default::default() };
    let t = Transform { p: [5.0, 0.0, 10.0], ..Default::default() };
    let mut ents = outline(40.0, 20.0);
    ents.push(line([10.0, 0.0], [10.0, 20.0]));
    let id = doc.add_sketch(t, Some(host.clone()), None, ents);
    doc.set_sketch_split(&id);
    if let Some(SceneNode::Sketch(sk)) = doc.find_mut(&id) {
        sk.on_face = Some(FaceLink { face: 1, at, shape: geom_key(&cube(40.0)) });
        sk.fills = vec![RegionFill { point: [5.0, 5.0], color: "#ff0000".into() }];
    }
    (doc, host, id)
}

fn sketch<'a>(doc: &'a Doc, id: &str) -> &'a crate::SketchNode {
    match doc.find(id) {
        Some(SceneNode::Sketch(sk)) => sk,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_sketch_moves_with_its_solid_until_it_is_moved_away() {
    let (mut doc, host, id) = setup();
    let before = doc.host_frames();
    let spin = DMat4::from_translation(DVec3::new(100.0, 0.0, 3.0)) * DMat4::from_rotation_z(1.0);
    if let Some(SceneNode::Solid(s)) = doc.find_mut(&host) {
        s.t = mat_to_t(spin);
    }
    doc.follow_hosts(&before);
    let want = spin * DMat4::from_translation(DVec3::Z * 10.0);
    assert!(doc.world_of(&id).unwrap().abs_diff_eq(want, 1e-9));
    assert!(sketch(&doc, &id).on_face.is_some());

    let before = doc.host_frames();
    if let Some(SceneNode::Sketch(s)) = doc.find_mut(&id) {
        s.t.p[2] += 30.0;
    }
    doc.follow_hosts(&before);
    assert!(sketch(&doc, &id).on_face.is_none(), "自己移開就不再跟著");
}

#[test]
fn a_changed_solid_asks_for_a_new_outline() {
    let (mut doc, host, id) = setup();
    assert!(doc.stale_faces().is_empty());
    doc.replace_geom(&host, cube(60.0));
    let stale = doc.stale_faces();
    assert_eq!((stale.len(), stale[0].around), (1, Some([0.0, 0.0, 40.0, 20.0])));
    assert!(doc.refresh_face(&stale[0], 3, 5.0, &outline(60.0, 30.0)));
    assert!(doc.stale_faces().is_empty());
    let sk = sketch(&doc, &id);
    assert!(sk.entities.iter().any(|e| matches!(e, SketchEntity::Line { a: [10.0, 0.0], b: [10.0, 30.0], .. })));
    assert!((doc.world_of(&id).unwrap().w_axis.z - 15.0).abs() < 1e-9, "面升高 5");
    assert_eq!(sk.on_face.as_ref().unwrap().face, 3);
    assert!(sk.same_piece([5.0, 5.0], [9.0, 29.0]) && !sk.same_piece([5.0, 5.0], [11.0, 5.0]));
}

#[test]
fn merging_the_solid_keeps_the_sketch_on_the_result() {
    let (mut doc, host, id) = setup();
    let t = Transform { p: [-20.0, 0.0, 0.0], ..Default::default() };
    let new = doc.commit_boolean(geom::BoolOp::Union, &[host], cube(41.0), t, "#ffffff".into(), None);
    assert_eq!(sketch(&doc, &id).host_id.as_ref(), Some(&new));
    doc.follow_hosts(&Default::default());
    assert!((doc.world_of(&id).unwrap().w_axis.x - 5.0).abs() < 1e-9, "草圖留在原位");
    assert!(sketch(&doc, &id).on_face.is_some());
    assert_eq!(doc.stale_faces().len(), 1);
}

#[test]
fn old_sketches_keep_their_shape_and_new_data_needs_the_new_version() {
    let (doc, _, id) = setup();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":21"));
    let data = Doc::parse_project_json(&json).unwrap();
    let mut back = Doc::default();
    back.load_data(data);
    assert_eq!(sketch(&back, &id), sketch(&doc, &id));

    // 沒有 split 欄位的舊草圖：橫過去的線不切
    let mut old = Doc::default();
    let mut ents: Vec<SketchEntity> = outline(40.0, 20.0);
    ents.push(line([10.0, 0.0], [10.0, 20.0]));
    let id = old.add_sketch(Transform::default(), None, None, ents.clone());
    assert_eq!(sketch(&old, &id).profile_at([5.0, 5.0]), ents);
    assert_eq!(sketch(&old, &id).region_sig(), geom::sketch_entities_sig(&ents));
    old.set_sketch_split(&id);
    assert_eq!(sketch(&old, &id).profile_at([5.0, 5.0]).len(), 4);
    assert!(old.to_project_json().unwrap().contains("\"version\":2,"));
}
