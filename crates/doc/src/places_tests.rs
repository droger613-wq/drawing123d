use super::*;
use geom::anim::AnimTarget;
use geom::interact::Zone;
use geom::physics::{JointKind, JointSetup};
use geom::{Geom, PrimKind, Transform};
use logic_ast::IssueKind;

/// 第一個場景有一個方塊「s」、一個觸發區；第二個場景有入口「en」。
fn two_scenes() -> (Doc, String, String) {
    let mut doc = Doc::default();
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    let cube = doc.add_solid(geom, Transform::default(), "方塊", None);
    let next = doc.add_scene(Some("森林"), Some("main"), false).unwrap();
    let object = Some(AnimTarget::node(&cube));
    let entry = Entry { id: "en".into(), name: "南邊".into(), at: [100.0, 0.0, 5.0], turn: 90.0, object };
    doc.set_interact_places(Places { entries: vec![entry], ..Default::default() }).unwrap();
    doc.switch_scene("main").unwrap();
    let zone = Zone { id: "z".into(), name: "門".into(), at: [0.0; 3], size: [10.0; 3], turn: 0.0 };
    doc.set_interact_places(Places { zones: vec![zone], ..Default::default() }).unwrap();
    (doc, cube, next)
}

fn go(event: &str, entry: &str) -> String {
    let block = json!({ "type": "d123_go_scene", "id": "go", "fields": { "ENTRY": entry } });
    let mut head: Value = serde_json::from_str(event).unwrap();
    head["next"] = json!({ "block": block });
    json!({ "blocks": { "languageVersion": 0, "blocks": [head] } }).to_string()
}

const ZONE: &str = r#"{"type":"d123_on_zone","id":"e","fields":{"OBJ":"s","WAY":"in","ZONE":"z","AGAIN":"ignore"}}"#;
const LOOSE: &str = r#"{"type":"d123_go_home","id":"e"}"#;

#[test]
fn places_are_saved_as_version_17_and_come_back() {
    let (mut doc, cube, next) = two_scenes();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":17"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.interact.places, doc.interact.places);
    assert_eq!(back.destination(&format!("{next}/en")).unwrap().1.unwrap().name, "南邊");
    // 只有一個場景、只放了觸發區，也不能讓舊版打開後弄丟
    doc.delete_scene(&next).unwrap();
    assert!(doc.to_project_json().unwrap().contains("\"version\":17"));
    let bad = Entry { id: "x".into(), name: String::new(), at: [0.0; 3], turn: 0.0, object: Some(AnimTarget::node("沒有")) };
    assert!(doc.set_interact_places(Places { entries: vec![bad], ..Default::default() }).is_err());
    assert_eq!(doc.interact.places.zones.len(), 1, "壞資料不能蓋掉原來的");
    let entry = Entry { id: "x".into(), name: String::new(), at: [0.0; 3], turn: 0.0, object: Some(AnimTarget::node(&cube)) };
    doc.set_interact_places(Places { entries: vec![entry], ..Default::default() }).unwrap();
    doc.remove(std::slice::from_ref(&cube));
    doc.prune_interact();
    assert_eq!(doc.interact.places.entries[0].object, None, "物件刪掉後入口還在");
}

#[test]
fn routes_say_where_each_scene_leads() {
    let (mut doc, _, next) = two_scenes();
    assert_eq!(doc.reachable_scenes().len(), 1);
    doc.set_interact_logic(&go(ZONE, &format!("{next}/en"))).unwrap();
    let route = Route {
        from: "main".into(),
        to: Some(next.clone()),
        entry: Some("en".into()),
        by: RouteBy::Zone("z".into()),
        block: "go".into(),
    };
    assert_eq!(doc.routes(), [route.clone()]);
    assert_eq!(doc.reachable_scenes().len(), 2);
    let missing = |doc: &Doc| {
        let ws = Workspace::from_json(&doc.interact.logic).unwrap();
        logic_ast::check(&ws, &doc.logic_references()).iter().filter(|i| i.kind == IssueKind::Missing).count()
    };
    // 積木裡的物件「s」本來就不存在
    assert_eq!(missing(&doc), 1);
    doc.set_interact_logic(&go(LOOSE, &next)).unwrap();
    assert_eq!(doc.routes(), [Route { entry: None, by: RouteBy::Never, ..route }]);
    assert_eq!(doc.reachable_scenes().len(), 1, "沒接在事件下面的不算");
    doc.set_interact_logic(&go(ZONE, &format!("{next}/en"))).unwrap();
    doc.delete_scene(&next).unwrap();
    assert_eq!(doc.routes()[0].to, None);
    assert_eq!(missing(&doc), 2);
}

#[test]
fn only_the_zones_in_use_are_given_to_the_program() {
    let (mut doc, _, next) = two_scenes();
    doc.set_interact_logic(&go(ZONE, &next)).unwrap();
    doc.interact.places.own_vars.insert("v1".into());
    let setup = doc.logic_setup().unwrap();
    assert_eq!((&setup["zones"][0]["object"], &setup["zones"][0]["zone"]["id"]), (&json!("s"), &json!("z")));
    assert_eq!(setup["own"], json!(["v1"]));
    doc.set_interact_logic(&go(r#"{"type":"d123_on_start","id":"e"}"#, &next)).unwrap();
    assert!(doc.logic_setup().unwrap().get("zones").is_none());
}

#[test]
fn an_object_arrives_at_the_entry_turned() {
    let (mut doc, cube, next) = two_scenes();
    let (scene, entry) = doc.destination(&format!("{next}/en")).unwrap();
    doc.switch_scene(&scene).unwrap();
    let joint = |id: &str, a: &str| JointSetup {
        id: id.into(),
        name: String::new(),
        kind: JointKind::Hinge,
        a: AnimTarget::node(a),
        b: None,
        anchor: [20.0, 5.0, 0.0],
        axis: [1.0, 0.0, 0.0],
        limits: None,
        motor: None,
        contacts_enabled: false,
    };
    doc.physics.joints = vec![joint("j", &cube), joint("k", "別的")];
    doc.arrive(&entry.unwrap(), ([0.0; 3], [20.0, 10.0, 30.0]));
    let near = |a: [f64; 3], b: [f64; 3]| (glam::DVec3::from(a) - glam::DVec3::from(b)).length() < 1e-9;
    let [mine, other] = &doc.physics.joints[..] else { panic!() };
    assert!(near(mine.anchor, [100.0, 10.0, 5.0]) && near(mine.axis, [0.0, 1.0, 0.0]), "接頭跟著走");
    assert_eq!((other.anchor, other.axis), ([20.0, 5.0, 0.0], [1.0, 0.0, 0.0]));
    let at = |p: [f64; 3]| doc.world_of(&cube).unwrap().transform_point3(glam::DVec3::from(p));
    assert!((at([10.0, 5.0, 0.0]) - glam::DVec3::new(100.0, 0.0, 5.0)).length() < 1e-9);
    assert!((at([20.0, 5.0, 0.0]) - glam::DVec3::new(100.0, 10.0, 5.0)).length() < 1e-9);
}

#[test]
fn a_route_is_added_once_and_then_retargeted() {
    let (mut doc, cube, next) = two_scenes();
    let door = format!("{next}/en");
    let add = |doc: &mut Doc, zone: Option<&str>, to: &str| {
        let logic = doc.logic_with_route(&cube, zone, to).unwrap();
        doc.set_interact_logic(&logic).unwrap();
        doc.routes()
    };
    assert_eq!(add(&mut doc, Some("z"), &next).len(), 1);
    let routes = add(&mut doc, Some("z"), &door);
    assert_eq!((routes.len(), &routes[0].entry), (1, &Some("en".to_owned())), "同一個觸發區改目的地");
    let routes = add(&mut doc, None, &door);
    assert_eq!((routes.len(), &routes[1].by), (2, &RouteBy::Click(cube.clone())));
    // 事件下面已經有別的積木，接在最後
    doc.set_interact_logic(&format!(
        r##"{{"blocks":{{"blocks":[{{"type":"d123_on_click","id":"a","fields":{{"OBJ":"{cube}"}},"next":{{"block":{{"type":"d123_go_home","id":"b"}}}}}}]}}}}"##
    ))
    .unwrap();
    assert_eq!(add(&mut doc, None, &door).len(), 1);
    let ws = Workspace::from_json(&doc.interact.logic).unwrap();
    assert_eq!((ws.stacks.len(), ws.stacks[0].len()), (1, 3));
}
