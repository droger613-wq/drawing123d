use super::*;
use geom::anim::AnimTarget;
use geom::interact::Places;
use geom::{Geom, PrimKind, Transform};

fn all(sequence: Option<&'static str>) -> ScenesChoice<'static> {
    let content = Interactive { nodes: true, logic: true, physics: true, camera: true, guide: false, motions: false };
    ScenesChoice { clips: true, sequence, content, unnamed: "Scene 1" }
}

/// 沒取名的場景 → 空的場景 → 有入口的「森林」；前後兩個有同一個方塊。
fn three_scenes() -> (Doc, String) {
    let mut doc = Doc::default();
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    let cube = doc.add_solid(geom.clone(), Transform::default(), "方塊", None);
    doc.add_scene(Some("空的"), None, false).unwrap();
    let forest = doc.add_scene(Some("森林"), Some("main"), false).unwrap();
    doc.move_scene(&forest, 2).unwrap();
    let hero = doc.add_solid(geom, Transform::default(), "主角", None);
    let entry = |id: &str, object: Option<&str>| Entry {
        id: id.into(),
        name: String::new(),
        at: [1.0, 2.0, 3.0],
        turn: 90.0,
        object: object.map(AnimTarget::node),
    };
    let entries = vec![entry("a", Some(&hero)), entry("b", None), entry("c", Some(&cube))];
    doc.set_interact_places(Places { entries, ..Default::default() }).unwrap();
    (doc, forest)
}

#[test]
fn every_scene_with_a_model_goes_in_from_the_opening_one() {
    let (mut doc, forest) = three_scenes();
    let plan = doc.scenes_export_plan(all(None), &BakeOpts::default()).unwrap();
    let names: Vec<&str> = plan.scenes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!((names, plan.start), (vec!["Scene 1", "森林"], 0));
    assert_eq!(plan.empty, ["空的"]);
    let forest_plan = &plan.scenes[1];
    assert_eq!((forest_plan.id.as_str(), forest_plan.doc.scenes().active()), (forest.as_str(), forest.as_str()));
    let node = |i: usize| forest_plan.entries[i]["node"].as_u64().map(|n| forest_plan.plan.nodes[n as usize].name.as_str());
    assert_eq!((node(0), node(1), node(2)), (Some("主角 1"), None, Some("方塊 1")));
    assert_eq!(forest_plan.entries[0]["at"], json!([1.0, 2.0, 3.0]));
    doc.set_start_scene(&forest).unwrap();
    assert_eq!(doc.scenes_export_plan(all(None), &BakeOpts::default()).unwrap().start, 1);
    assert!(Doc::default().scenes_export_plan(all(None), &BakeOpts::default()).is_err());
}

#[test]
fn each_scene_joins_its_own_clips() {
    let (mut doc, _) = three_scenes();
    let clip = |id: &str| geom::anim::AnimClip {
        id: id.into(),
        name: id.into(),
        actions: Vec::new(),
        start_poses: Vec::new(),
        play: Default::default(),
    };
    doc.anim_clips = vec![clip("x"), clip("y")];
    let clips = |doc: &Doc, choice| -> Vec<usize> {
        let plan = doc.scenes_export_plan(choice, &BakeOpts::default()).unwrap();
        plan.scenes.iter().map(|s| s.plan.clips.len()).collect()
    };
    assert_eq!(clips(&doc, all(None)), [0, 2]);
    // 都是 0 秒，沒有東西可接
    assert_eq!(clips(&doc, all(Some("全部"))), [0, 0]);
    assert_eq!(clips(&doc, ScenesChoice { clips: false, ..all(None) }), [0, 0]);
}
