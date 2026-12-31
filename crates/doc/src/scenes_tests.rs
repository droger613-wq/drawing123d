use super::*;
use crate::{AutoName, History, HoleTarget};
use geom::{Geom, PrimKind, Transform};
use serde_json::Value;

fn cube(doc: &mut Doc) -> String {
    doc.add_solid(
        Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() },
        Transform::default(),
        "方塊",
        None,
    )
}

fn names(doc: &Doc) -> Vec<&str> {
    doc.scenes().list().iter().map(SceneSlot::label).collect()
}

fn counts(doc: &Doc) -> Vec<usize> {
    doc.scene_views().map(|v| v.nodes.len()).collect()
}

fn reopen(doc: &Doc) -> Doc {
    let mut out = Doc::default();
    out.load_data(Doc::parse_project_json(&doc.to_project_json().unwrap()).unwrap());
    out
}

#[test]
fn a_single_scene_file_is_written_like_before() {
    let mut doc = Doc::default();
    cube(&mut doc);
    let v: Value = serde_json::from_str(&doc.to_project_json().unwrap()).unwrap();
    assert_eq!(v["version"], 2);
    assert!(v.get("scenes").is_none());
    // 舊檔沒有場景清單，讀進來就是一個場景
    let old = r#"{"format":"Drawing123D","version":2,"units":"mm","doc":{"nodes":[]}}"#;
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(old).unwrap());
    assert_eq!(names(&doc), [DEFAULT_SCENE_NAME]);
    assert_eq!(doc.scenes().start(), MAIN_SCENE);
}

#[test]
fn every_scene_comes_back_from_the_file() {
    let mut doc = Doc::default();
    let first = cube(&mut doc);
    doc.explode_ids = vec![first.clone()];
    let kitchen = doc.add_scene(Some(" 廚房 "), None, false).unwrap();
    assert!(doc.nodes.is_empty() && doc.explode_ids.is_empty());
    cube(&mut doc);
    cube(&mut doc);
    doc.set_start_scene(&kitchen).unwrap();
    let v: Value = serde_json::from_str(&doc.to_project_json().unwrap()).unwrap();
    assert_eq!(v["version"], 17);

    let mut back = reopen(&doc);
    assert_eq!(names(&back), ["場景 1", "廚房"]);
    assert_eq!((back.scenes().active(), back.scenes().start()), (kitchen.as_str(), kitchen.as_str()));
    assert_eq!(counts(&back), [1, 2]);
    assert!(back.switch_scene(MAIN_SCENE).unwrap());
    assert!(!back.switch_scene(MAIN_SCENE).unwrap());
    assert_eq!((back.nodes[0].id(), &back.explode_ids), (first.as_str(), &vec![first.clone()]));
}

#[test]
fn a_named_single_scene_keeps_its_name() {
    let mut doc = Doc::default();
    assert!(doc.rename_scene(MAIN_SCENE, "客廳").unwrap());
    assert!(!doc.rename_scene(MAIN_SCENE, "客廳").unwrap());
    assert_eq!(names(&reopen(&doc)), ["客廳"]);
}

#[test]
fn broken_scene_lists_are_rejected() {
    let mut doc = Doc::default();
    doc.add_scene(None, None, false).unwrap();
    let good: Value = serde_json::from_str(&doc.to_project_json().unwrap()).unwrap();
    let parse = |v: &Value| Doc::parse_project_json(&v.to_string());
    assert!(parse(&good).is_ok());
    let edits: [fn(&mut Value); 5] = [
        |v| v["scenes"]["active"] = "gone".into(),
        |v| v["scenes"]["list"] = Value::Array(Vec::new()),
        |v| v["scenes"]["list"][0]["id"] = v["scenes"]["list"][1]["id"].clone(),
        |v| v["scenes"]["list"][0]["content"] = Value::Null,
        |v| v["version"] = 21.into(),
    ];
    for edit in edits {
        let mut v = good.clone();
        edit(&mut v);
        assert!(parse(&v).is_err(), "{v}");
    }
    // 開場場景不見只是回到第一個，不用整個檔案打不開
    let mut v = good.clone();
    v["scenes"]["start"] = "gone".into();
    let mut doc = Doc::default();
    doc.load_data(parse(&v).unwrap());
    assert_eq!(doc.scenes().start(), MAIN_SCENE);
}

#[test]
fn copy_keeps_ids_and_the_two_scenes_are_independent() {
    let mut doc = Doc::default();
    let id = cube(&mut doc);
    doc.add_scene(Some("夜晚"), Some(MAIN_SCENE), false).unwrap();
    assert_eq!(doc.nodes[0].id(), id);
    doc.nodes[0].set_name("改過".into());
    cube(&mut doc);
    doc.switch_scene(MAIN_SCENE).unwrap();
    assert_eq!((doc.nodes.len(), doc.nodes[0].name()), (1, "方塊 1"));
    assert_eq!(counts(&doc), [1, 2]);
}

#[test]
fn new_ids_skip_objects_in_other_scenes() {
    let mut doc = Doc::default();
    cube(&mut doc);
    doc.add_scene(None, None, false).unwrap();
    let mut v: Value = serde_json::from_str(&doc.to_project_json().unwrap()).unwrap();
    let far = crate::ID_SEQ.load(std::sync::atomic::Ordering::Relaxed) + 5000;
    v["scenes"]["list"][0]["content"]["nodes"][0]["id"] = format!("s_{far}").into();
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(&v.to_string()).unwrap());
    let new: u64 = cube(&mut doc).rsplit_once('_').unwrap().1.parse().unwrap();
    assert!(new > far);
}

#[test]
fn names_are_numbered_unique_and_not_blank() {
    let mut doc = Doc::default();
    let second = doc.add_scene(None, None, false).unwrap();
    doc.rename_scene(MAIN_SCENE, "場景 3").unwrap();
    doc.add_scene(None, None, false).unwrap();
    assert_eq!(names(&doc), ["場景 3", "場景 2", "場景 4"]);
    assert!(doc.rename_scene(&second, " 場景 3 ").is_err());
    assert!(doc.rename_scene(&second, "  ").is_err());
    assert!(doc.add_scene(Some("場景 4"), None, false).is_err());
    assert_eq!(doc.scenes().list().len(), 3);
}

#[test]
fn delete_and_move() {
    let mut doc = Doc::default();
    assert!(doc.delete_scene(MAIN_SCENE).is_err());
    cube(&mut doc);
    let b = doc.add_scene(Some("b"), None, false).unwrap();
    let c = doc.add_scene(Some("c"), None, false).unwrap();
    doc.set_start_scene(&c).unwrap();
    assert!(doc.move_scene(&c, 0).unwrap());
    assert!(!doc.move_scene(&b, 99).unwrap());
    assert_eq!(names(&doc), ["c", "場景 1", "b"]);
    // 刪掉正在編輯的第一個，切到隔壁；開場場景跟著回到第一個
    doc.delete_scene(&c).unwrap();
    assert_eq!((doc.scenes().active(), doc.scenes().start(), doc.nodes.len()), (MAIN_SCENE, MAIN_SCENE, 1));
    doc.delete_scene(&b).unwrap();
    assert_eq!(names(&doc), ["場景 1"]);
}

#[test]
fn undo_returns_to_the_scene_where_the_edit_was_made() {
    let mut doc = Doc::default();
    let mut history = History::default();
    doc.add_scene(Some("b"), None, false).unwrap();
    doc.switch_scene(MAIN_SCENE).unwrap();
    history.push(&doc.to_data());
    cube(&mut doc);
    let b = doc.scenes().list()[1].id.clone();
    doc.switch_scene(&b).unwrap();
    let prev = history.undo(&doc.to_data()).unwrap();
    doc.load_data(prev);
    assert_eq!((doc.scenes().active(), counts(&doc)), (MAIN_SCENE, vec![0, 0]));
    let next = history.redo(&doc.to_data()).unwrap();
    doc.load_data(next);
    assert_eq!((doc.scenes().active(), counts(&doc)), (b.as_str(), vec![1, 0]));
}

#[test]
fn hole_specs_are_counted_and_replaced_in_every_scene() {
    let mut doc = Doc::default();
    let id = cube(&mut doc);
    let mut spec = |label: &str, d: f64| {
        doc.add_hole_spec(label.into(), d, Some(label.into()), Some(1.0), None, None, None).unwrap()
    };
    let (m4, m6) = (spec("M4 × 0.7", 3.3), spec("M6 × 1.0", 5.0));
    doc.add_hole_target(&HoleTarget::Solid(id), [0.0; 3], [0.0, 0.0, 1.0], &m4, None).unwrap();
    doc.add_scene(None, None, false).unwrap();
    assert_eq!(doc.hole_spec_ref_count(&m4), 1);
    assert_eq!(doc.delete_hole_spec(&m4), Err(1));
    assert_eq!(doc.replace_hole_spec(&m4, &m6, None), Ok(1));
    assert_eq!((doc.hole_spec_ref_count(&m4), doc.hole_spec_ref_count(&m6)), (0, 1));
}

#[test]
fn materials_used_only_in_another_scene_are_saved_and_kept() {
    let mut doc = Doc::default();
    cube(&mut doc);
    doc.custom_materials.push(serde_json::from_str(r#"{"id":"cm_1","name":"紅磚"}"#).unwrap());
    let SceneNode::Solid(s) = &mut doc.nodes[0] else { unreachable!() };
    s.mat = Some(geom::MaterialSpec { preset: "none".into(), overlay: false, custom: Some("cm_1".into()) });
    doc.add_scene(None, None, false).unwrap();
    assert_eq!(doc.delete_custom_material("cm_1"), Err(1));
    assert_eq!(reopen(&doc).custom_materials.len(), 1);
}

#[test]
fn automatic_numbering_is_per_scene() {
    let mut doc = Doc::default();
    let add = |doc: &mut Doc| {
        let id = doc.add_auto_solid(
            Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() },
            Transform::default(),
            "tool.prim_box.label",
            "方塊",
            None,
        );
        doc.get(&id).unwrap().auto().cloned()
    };
    add(&mut doc);
    doc.add_scene(None, None, false).unwrap();
    assert_eq!(add(&mut doc), Some(AutoName::new("tool.prim_box.label", 1)));
}
