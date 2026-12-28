use super::*;
use geom::anim::SceneNodeInfo;
use geom::interact::Preset;
use serde_json::{Value, json};

const VIEW: CameraPose = CameraPose { pos: [0.0, -1000.0, 0.0], target: [0.0; 3], fov: 40.0, flat: false };

/// 櫃子（群組）裡一扇門，門的節點繞 Z 轉。
fn door(code: Option<&str>) -> Player {
    let (cabinet, door) = (AnimTarget::node("g_1"), AnimTarget::node("s_door"));
    let info = |parent, x| SceneNodeInfo { parent, rest_local: math::translation([x, 0.0, 0.0]), name: String::new() };
    let mut scene = AnimScene::default();
    scene.nodes.insert(cabinet.clone(), info(None, 100.0));
    scene.nodes.insert(door.clone(), info(Some(cabinet), 0.0));
    let mut node = InteractNode::new("node_1", door);
    node.dofs = Preset::Hinge.dofs();
    let nodes = json!({ "node_1": { "value": node.value, "dofs": node.dofs } });
    let logic = code.map(|code| json!({ "code": code, "nodes": nodes, "clips": {} }));
    let setup = InteractSetup { nodes: vec![node], ..Default::default() };
    let mut data = PlayData { setup, logic, clickable: vec!["g_1".into()], ..Default::default() };
    data.set_scene(scene);
    // 存成文字再讀回來，和匯出的專案相同
    let data: PlayData = serde_json::from_str(&serde_json::to_string(&data).unwrap()).unwrap();
    let mut player = Player::new(&data).unwrap();
    player.set_shape("s_door", ([0.0, -5.0, 0.0], [80.0, 5.0, 200.0]));
    player
}

fn x_axis(player: &Player) -> Vec3 {
    let m = player.poses().find(|(id, _)| id == "s_door").map_or(math::IDENTITY, |(_, m)| *m);
    math::column(&m, 0)
}

#[test]
fn a_node_can_be_dragged_without_blocks() {
    let mut p = door(None);
    assert!(!p.has_logic() && p.movable("s_door") && !p.movable("g_1"));
    assert!(p.grab("s_door", [150.0, 0.0, 0.0]) && p.holding());
    // 從正上方對準門繞到 Y 方向的位置
    p.drag([100.0, 50.0, 500.0], [0.0, 0.0, -2.0]);
    p.release();
    p.step(0.1, None, VIEW).unwrap();
    assert!(math::dist(x_axis(&p), [0.0, 1.0, 0.0]) < 1e-6, "{:?}", x_axis(&p));
    p.step(0.1, None, VIEW).unwrap();
    assert!(x_axis(&p)[1] > 0.99, "放開後留在原地");
}

#[test]
fn clicking_runs_the_blocks() {
    let code = r##"d123.on("click", { "block": "e", "again": "ignore", "object": "g_1" }, function* (run) {
        run.showText("開門"); run.setColor("g_1", "#ff0000"); run.show("g_1", false);
        yield* run.nodeTo("node_1", "rz", 90, 1);
    });"##;
    let mut p = door(Some(code));
    assert!(p.reacts("s_door") && !p.reacts("沒有這個"));
    p.click("s_door");
    for _ in 0..30 {
        p.step(0.05, None, VIEW).unwrap();
    }
    assert!(math::dist(x_axis(&p), [0.0, 1.0, 0.0]) < 1e-6, "{:?}", x_axis(&p));
    assert_eq!(p.out().text, "開門");
    assert_eq!(p.colors().get("s_door").map(String::as_str), Some("#ff0000"), "群組的設定套到裡面");
    assert!(p.hidden().contains("s_door") && p.out().errors.is_empty(), "{:?}", p.out().errors);
}

#[test]
fn blocks_can_stop_the_drag_and_hear_it() {
    let code = r#"d123.on("dragStart", { "block": "e", "again": "ignore", "object": "s_door" }, function* (run) {
        run.setDrag("s_door", false); run.showText("抓到");
    });"#;
    let mut p = door(Some(code));
    p.step(0.0, None, VIEW).unwrap();
    assert!(p.grab("s_door", [150.0, 0.0, 0.0]));
    p.release();
    p.step(0.1, None, VIEW).unwrap();
    assert_eq!(p.out().text, "抓到", "{:?}", p.out().errors);
    assert!(!p.movable("s_door") && !p.grab("s_door", [150.0, 0.0, 0.0]));
}

#[test]
fn the_camera_looks_at_the_whole_group() {
    let code = r#"d123.on("start", { "block": "e", "again": "ignore" }, function* (run) {
        yield* run.cameraLook("g_1", 0);
    });"#;
    let mut p = door(Some(code));
    let mut view = VIEW;
    for _ in 0..5 {
        view = p.step(0.1, None, view).unwrap();
    }
    assert!(math::dist(view.target, [140.0, 0.0, 100.0]) < 1e-6, "{view:?} {:?}", p.out().errors);
    assert_eq!(view.pos, VIEW.pos);
}

#[test]
fn a_broken_program_says_so() {
    let data = PlayData { logic: Some(Value::Null), ..Default::default() };
    assert!(Player::new(&data).is_err());
}
