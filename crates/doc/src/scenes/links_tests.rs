use super::*;
use crate::MAIN_SCENE;
use geom::{BoolOp, Geom, PrimKind};

fn cube(doc: &mut Doc, x: f64) -> String {
    let t = Transform { p: [x, 0.0, 0.0], ..Default::default() };
    doc.add_solid(Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() }, t, "方塊", None)
}

/// 照指令的流程改目前場景，再同步其他場景。
fn edit(doc: &mut Doc, f: impl FnOnce(&mut Doc)) {
    let before = doc.model_frames();
    f(doc);
    doc.sync_models(&before);
}

fn solid<'a>(doc: &'a Doc, id: &str) -> &'a SolidNode {
    match doc.find(id) {
        Some(SceneNode::Solid(s)) => s,
        other => panic!("不是實體：{other:?}"),
    }
}

fn go(doc: &mut Doc, scene: &str) {
    doc.switch_scene(scene).unwrap();
}

fn reopen(doc: &Doc) -> Doc {
    let mut out = Doc::default();
    out.load_data(Doc::parse_project_json(&doc.to_project_json().unwrap()).unwrap());
    out
}

#[test]
fn shared_copy_changes_together_but_keeps_its_own_place() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 0.0);
    let night = doc.add_scene(Some("夜晚"), Some(MAIN_SCENE), true).unwrap();
    assert_eq!(doc.model_scenes(&id), [MAIN_SCENE, night.as_str()]);
    edit(&mut doc, |d| {
        let n = d.get_mut(&id).unwrap();
        n.transform_mut().p = [5.0, 0.0, 0.0];
        n.set_hidden(true);
    });
    edit(&mut doc, |d| assert!(d.rename(&id, "餐桌") && d.replace_geom(&id, Geom::Prim { kind: PrimKind::Sphere, params: PrimKind::Sphere.default_params() })));
    // 存檔再開還是共用
    let mut doc = reopen(&doc);
    go(&mut doc, MAIN_SCENE);
    let s = solid(&doc, &id);
    assert!(matches!(s.geom, Geom::Prim { kind: PrimKind::Sphere, .. }));
    assert_eq!((s.name.as_str(), s.t.p, s.hidden), ("餐桌", [0.0; 3], false));
    assert!(doc.shared_models().contains(&id));
}

#[test]
fn independent_copies_do_not_follow() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 0.0);
    doc.add_scene(None, Some(MAIN_SCENE), true).unwrap();
    // 從共用的場景複製「各自獨立」的，也不帶共用關係
    doc.add_scene(None, Some(MAIN_SCENE), false).unwrap();
    assert!(doc.shared_models().is_empty());
    edit(&mut doc, |d| assert!(d.rename(&id, "獨立")));
    go(&mut doc, MAIN_SCENE);
    assert_eq!(solid(&doc, &id).name, "方塊 1");
    assert!(doc.unshare_models(&[id.clone()]));
    assert!(!doc.unshare_models(&[id.clone()]));
    assert_eq!(doc.model_scenes(&id), [MAIN_SCENE]);
}

#[test]
fn a_resize_that_moves_the_origin_moves_the_other_scenes_the_same_way() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 0.0);
    let b = doc.add_scene(None, Some(MAIN_SCENE), true).unwrap();
    // 在 b 轉 90 度並移到別處
    let half = std::f64::consts::FRAC_1_SQRT_2;
    edit(&mut doc, |d| *d.get_mut(&id).unwrap().transform_mut() = Transform { p: [100.0, 0.0, 0.0], q: [0.0, 0.0, half, half], s: [1.0; 3] });
    go(&mut doc, MAIN_SCENE);
    edit(&mut doc, |d| {
        d.replace_geom(&id, Geom::Prim { kind: PrimKind::Sphere, params: PrimKind::Sphere.default_params() });
        d.get_mut(&id).unwrap().transform_mut().p = [10.0, 0.0, 0.0];
    });
    go(&mut doc, &b);
    // 模型自己的 X 方向在 b 是世界的 Y
    let p = solid(&doc, &id).t.p;
    assert!((p[0] - 100.0).abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9, "{p:?}");
}

#[test]
fn placing_and_removing_objects() {
    let mut doc = Doc::default();
    let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 20.0));
    let kitchen = doc.add_scene(Some("廚房"), None, false).unwrap();
    go(&mut doc, MAIN_SCENE);
    assert!(doc.place_in_scene(&[a.clone()], MAIN_SCENE).is_err());
    assert!(doc.place_in_scene(&["gone".into()], &kitchen).is_err());
    assert!(doc.place_in_scene(&[a.clone()], &kitchen).unwrap());
    assert!(!doc.place_in_scene(&[a.clone()], &kitchen).unwrap());
    // 群組只補上還沒在那裡的物件
    let g = doc.group(&[a.clone(), b.clone()], None).unwrap();
    assert_eq!(doc.model_scenes(&g), [MAIN_SCENE]);
    assert!(doc.place_in_scene(&[g.clone()], &kitchen).unwrap());
    assert_eq!(doc.model_scenes(&g), [MAIN_SCENE, kitchen.as_str()]);
    go(&mut doc, &kitchen);
    assert_eq!(doc.nodes.len(), 2);
    assert!(doc.find(&a).is_some() && doc.find(&b).is_some());
    go(&mut doc, MAIN_SCENE);
    assert!(doc.remove_from_scene(&[g.clone()], &kitchen).unwrap());
    assert!(!doc.remove_from_scene(&[g], &kitchen).unwrap());
    assert!(doc.find(&a).is_some());
    go(&mut doc, &kitchen);
    assert!(doc.nodes.is_empty());
}

#[test]
fn a_used_id_gets_a_new_one_and_stays_shared() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 0.0);
    let b = doc.add_scene(None, Some(MAIN_SCENE), false).unwrap();
    go(&mut doc, MAIN_SCENE);
    assert!(doc.place_in_scene(&[id.clone()], &b).unwrap());
    edit(&mut doc, |d| assert!(d.rename(&id, "共用")));
    go(&mut doc, &b);
    let names: Vec<&str> = doc.nodes.iter().map(SceneNode::name).collect();
    assert_eq!(names, ["方塊 1", "共用"]);
    assert_eq!(doc.shared_models().len(), 1);
}

#[test]
fn a_boolean_result_replaces_the_model_everywhere() {
    let mut doc = Doc::default();
    let (a, b) = (cube(&mut doc, 0.0), cube(&mut doc, 5.0));
    let other = doc.add_scene(None, Some(MAIN_SCENE), true).unwrap();
    go(&mut doc, MAIN_SCENE);
    let ids = [a.clone(), b];
    edit(&mut doc, |d| {
        let (geom, t, color, mat) = d.make_boolean(BoolOp::Union, &ids).unwrap();
        d.commit_boolean(BoolOp::Union, &ids, geom, t, color, mat);
    });
    assert_eq!(doc.shared_models().len(), 1);
    go(&mut doc, &other);
    // 那裡的物件 id 不變，動畫與互動的引用才不會斷
    assert_eq!(doc.nodes.len(), 1);
    assert!(matches!(solid(&doc, &a).geom, Geom::Bool { .. }));
}

#[test]
fn a_sketch_keeps_its_host_only_when_the_host_is_there() {
    let mut doc = Doc::default();
    let host = cube(&mut doc, 0.0);
    let sketch = |id: &str| {
        SceneNode::Sketch(SketchNode {
            mark: Default::default(),
            id: id.into(),
            name: id.into(),
            auto: None,
            t: Transform::default(),
            entities: Vec::new(),
            constraints: Vec::new(),
            face_contours: None,
            split: false,
            on_face: None,
            fills: Vec::new(),
            host_id: Some(host.clone()),
            hidden: false,
        })
    };
    doc.nodes.extend([sketch("k1"), sketch("k2")]);
    let b = doc.add_scene(None, None, false).unwrap();
    go(&mut doc, MAIN_SCENE);
    doc.place_in_scene(&["k1".into()], &b).unwrap();
    doc.place_in_scene(&["k2".into(), host.clone()], &b).unwrap();
    go(&mut doc, &b);
    let hosts: Vec<_> = ["k1", "k2"]
        .iter()
        .map(|id| match doc.get(id) {
            Some(SceneNode::Sketch(k)) => k.host_id.clone(),
            _ => panic!("{id} 不在"),
        })
        .collect();
    assert_eq!(hosts, [None, Some(host)]);
}

#[test]
fn deleting_here_leaves_the_other_scene_and_one_scene_files_have_no_links() {
    let mut doc = Doc::default();
    let id = cube(&mut doc, 0.0);
    let b = doc.add_scene(None, Some(MAIN_SCENE), true).unwrap();
    edit(&mut doc, |d| d.remove(&[id.clone()]));
    go(&mut doc, MAIN_SCENE);
    assert!(doc.get(&id).is_some() && doc.shared_models().is_empty());
    doc.delete_scene(&b).unwrap();
    assert!(!doc.to_project_json().unwrap().contains("\"links\""));
}
