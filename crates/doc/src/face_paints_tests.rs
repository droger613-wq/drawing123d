use crate::{DEFAULT_COLOR, Doc, SceneNode};
use geom::{BoolOp, FacePaint, Geom, MaterialSpec, PrimKind, Transform};

fn cube() -> Geom {
    Geom::Prim { kind: PrimKind::Box, params: [("w".to_owned(), 10.0)].into() }
}

fn painted() -> (Doc, String) {
    let mut doc = Doc::default();
    let t = Transform { p: [100.0, 0.0, 0.0], ..Default::default() };
    let id = doc.add_solid(cube(), t, "牆", None);
    let mat = Some(MaterialSpec { preset: "default".into(), overlay: false, custom: Some("m1".into()) });
    let paint = FacePaint { point: [0.0, 0.0, 10.0], normal: [0.0, 0.0, 1.0], color: "#ff0000".into(), mat, place: Default::default() };
    assert!(doc.set_face_paints(&id, vec![paint]));
    (doc, id)
}

#[test]
fn a_painted_face_is_saved_and_counts_as_using_the_material() {
    let (doc, id) = painted();
    assert_eq!(doc.custom_material_ref_count("m1"), 1);
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":21"), "{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.find(&id), doc.find(&id));
}

#[test]
fn merging_keeps_the_paint_where_it_was() {
    let (mut doc, id) = painted();
    let t = Transform { p: [90.0, 5.0, 0.0], ..Default::default() };
    let new = doc.commit_boolean(BoolOp::Union, &[id], cube(), t, DEFAULT_COLOR.into(), None);
    let Some(SceneNode::Solid(s)) = doc.find(&new) else { panic!() };
    assert_eq!(s.paints[0].point, [10.0, -5.0, 10.0]);
    assert_eq!(s.paints[0].normal, [0.0, 0.0, 1.0]);
}

#[test]
fn painting_the_whole_object_replaces_the_faces() {
    let (mut doc, id) = painted();
    doc.set_color(&[id.clone()], "#00ff00");
    assert!(!doc.has_face_paints());
}
