use super::*;
use geom::anim::SceneNodeInfo;
use geom::interact::Preset;
use serde_json::{Value, json};

const STILL: [f64; 2] = [0.0; 2];
const VIEW: CameraPose = CameraPose { pos: [0.0, -1000.0, 0.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 0.0 };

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
    p.step(0.1, STILL, VIEW).unwrap();
    assert!(math::dist(x_axis(&p), [0.0, 1.0, 0.0]) < 1e-6, "{:?}", x_axis(&p));
    p.step(0.1, STILL, VIEW).unwrap();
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
        p.step(0.05, STILL, VIEW).unwrap();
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
    p.step(0.0, STILL, VIEW).unwrap();
    assert!(p.grab("s_door", [150.0, 0.0, 0.0]));
    p.release();
    p.step(0.1, STILL, VIEW).unwrap();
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
        view = p.step(0.1, STILL, view).unwrap();
    }
    assert!(math::dist(view.target, [140.0, 0.0, 100.0]) < 1e-6, "{view:?} {:?}", p.out().errors);
    assert_eq!(view.pos, VIEW.pos);
}

#[test]
fn an_opening_recording_pushes_the_object_on_top_of_its_joint() {
    use geom::interact::{CameraAbout, CameraPath, CameraSetup, CameraShot};
    let mut data = PlayData::default();
    let cube = AnimTarget::node("cube");
    let mut scene = AnimScene::default();
    scene.nodes.insert(cube.clone(), SceneNodeInfo { parent: None, rest_local: math::translation([10.0, 0.0, 0.0]), name: String::new() });
    data.set_scene(scene);
    let mut node = InteractNode::new("node_1", cube);
    node.dofs = Preset::Slider.dofs();
    let frame = |secs: f64, y: f64| [secs, 10.0, y - 200.0, 0.0, 10.0, y, 0.0, 0.0];
    let shot = CameraShot {
        id: "c".into(),
        name: String::new(),
        pos: [10.0, -200.0, 0.0],
        target: [10.0, 0.0, 0.0],
        fov: 40.0,
        flat: false,
        roll: 0.0,
        path: Some(CameraPath {
            about: Some(CameraAbout { object: "cube".into(), first: false, at: [10.0, 0.0, 0.0], carry: true }),
            frames: vec![frame(0.0, 0.0), frame(1.0, 80.0)],
        }),
    };
    data.setup = InteractSetup { nodes: vec![node], camera: CameraSetup { shots: vec![shot], start: Some("c".into()), ..Default::default() }, ..Default::default() };
    let mut p = Player::new(&data).unwrap();
    p.set_shape("cube", ([-5.0; 3], [5.0; 3]));
    let mut view = VIEW;
    for _ in 0..5 {
        view = p.step(0.1, STILL, view).unwrap();
    }
    assert!(math::dist(at(&p, "cube"), [10.0, 40.0, 0.0]) < 1e-6 && math::dist(view.target, [10.0, 40.0, 0.0]) < 1e-6, "{view:?}");
    // 播放中滑動節點，兩種移動加在一起，鏡頭也跟著
    assert!(p.grab("cube", [10.0, 40.0, 0.0]));
    p.drag([40.0, 40.0, 500.0], [0.0, 0.0, -1.0]);
    p.release();
    view = p.step(0.1, STILL, view).unwrap();
    assert!(math::dist(at(&p, "cube"), [40.0, 48.0, 0.0]) < 1e-6 && math::dist(view.target, [40.0, 48.0, 0.0]) < 1e-6, "{view:?}");
    for _ in 0..10 {
        view = p.step(0.1, STILL, view).unwrap();
    }
    assert!((at(&p, "cube")[1] - 80.0).abs() < 1e-6 && !p.camera().playing(), "播完留在最後的位置");
}

#[test]
fn a_broken_program_says_so() {
    let data = PlayData { logic: Some(Value::Null), ..Default::default() };
    assert!(Player::new(&data).is_err());
}

/// 地上的桌子（10 mm 見方）與空中會掉的方塊。
fn falling(logic: Option<Value>) -> Player {
    use crate::physics_data::PhysicsData;
    use sim::MeshShape;
    use sim::physics::{PhysBody, PhysBodyKind, PhysSettings};
    let corners: Vec<f32> = (0..8).flat_map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 0 { -5.0 } else { 5.0 })).collect();
    let faces = [0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5];
    let cube = MeshShape::from_flat(&corners, &faces);
    let places = [("table", [0.0, 0.0, 5.0], PhysBodyKind::Fixed), ("ball", [0.0, 0.0, 50.0], PhysBodyKind::Dynamic)];
    let auto = logic.is_none();
    let mut scene = AnimScene::default();
    let mut physics = PhysicsData {
        bodies: Vec::new(),
        targets: Vec::new(),
        moves: vec![true; 2],
        joints: Vec::new(),
        settings: PhysSettings { ground_height_mm: Some(0.0), ..Default::default() },
        auto,
        speeds: Vec::new(),
        touching: Vec::new(),
    };
    for (id, at, kind) in places {
        let at = math::translation(at);
        scene.nodes.insert(AnimTarget::node(id), SceneNodeInfo { parent: None, rest_local: at, name: String::new() });
        physics.targets.push(AnimTarget::node(id));
        physics.bodies.push(PhysBody { density: Some(1000.0), ..PhysBody::new(cube.clone(), at, kind) });
    }
    let mut data = PlayData { logic, ..Default::default() };
    data.set_scene(scene);
    let saved = PhysicsData::read(&physics.save().unwrap()).unwrap();
    let mut player = Player::new(&data).unwrap();
    player.set_physics(PlayPhysics::new(saved, &data.scene()).unwrap());
    for id in ["table", "ball"] {
        player.set_shape(id, ([-5.0; 3], [5.0; 3]));
    }
    player
}

fn at(p: &Player, id: &str) -> Vec3 {
    p.poses().find(|(other, _)| other == id).map_or([f64::NAN; 3], |(_, m)| math::origin(m))
}

fn run(p: &mut Player, frames: usize) {
    (0..frames).for_each(|_| assert_eq!(p.step(1.0 / 60.0, STILL, VIEW).unwrap(), VIEW));
}

#[test]
fn physics_runs_by_itself_and_sees_what_the_game_moves() {
    let mut p = falling(None);
    assert!(p.has_physics());
    run(&mut p, 60);
    assert!((at(&p, "ball")[2] - 15.0).abs() < 0.5, "停在桌上 {:?}", at(&p, "ball"));
    // 遊戲把桌子移走，上面的方塊跟著推或掉
    for k in 1..=30 {
        p.moved_outside("table", math::translation([0.0, 0.0, 5.0 + f64::from(k)]));
        run(&mut p, 1);
    }
    assert!(at(&p, "ball")[2] > 40.0, "被抬上去 {:?}", at(&p, "ball"));
}

#[test]
fn copies_are_shot_fall_and_go_away() {
    let code = r#"d123.on("button", { "block": "a", "again": "ignore", "name": "放" }, function* (run) {
        run.physics(true); run.spawn("ball", "table", 0, 0, 100);
    });
    d123.on("button", { "block": "b", "again": "ignore", "name": "清" }, function* (run) { run.remove("ball"); });"#;
    let pad = json!({ "stick": false, "buttons": ["放", "清"] });
    let mut p = falling(Some(json!({ "code": code, "nodes": {}, "clips": {}, "physics": {}, "pad": pad })));
    assert_eq!(p.pad().buttons, ["放", "清"]);
    p.button("放");
    run(&mut p, 1);
    let first = p.copies()[0].world.w_axis;
    // 這一幀已經往下掉了 1.4 mm
    assert!((first.z - 105.0).abs() < 2.0 && p.copies()[0].source == AnimTarget::node("ball"), "{first} {:?}", p.out().errors);
    run(&mut p, 60);
    let copy = &p.copies()[0];
    assert!(copy.world.w_axis.z < 60.0, "掉下來 {}", copy.world.w_axis);
    p.button("清");
    run(&mut p, 1);
    assert!(p.copies().is_empty() && p.hidden().contains("ball"), "{:?}", p.out().errors);
}

#[test]
fn walking_into_a_zone_runs_the_blocks() {
    let code = r#"d123.on("zone", { "block": "e", "again": "ignore", "object": "g_1", "zone": "z", "inside": true }, function* (run) {
        run.showText("到了"); run.goScene("scene_1/en", 1);
    });"#;
    let (cabinet, part) = (AnimTarget::node("g_1"), AnimTarget::node("s_door"));
    let mut scene = AnimScene::default();
    let info = |parent| SceneNodeInfo { parent, rest_local: math::IDENTITY, name: String::new() };
    scene.nodes.insert(cabinet.clone(), info(None));
    scene.nodes.insert(part, info(Some(cabinet)));
    let zone = json!({ "id": "z", "name": "", "at": [300, 0, 0], "size": [100, 100, 100] });
    let logic = json!({ "code": code, "nodes": {}, "clips": {}, "zones": [{ "object": "g_1", "zone": zone }] });
    let mut data = PlayData { logic: Some(logic), ..Default::default() };
    data.set_scene(scene);
    let mut p = Player::new(&data).unwrap();
    p.set_shape("s_door", ([0.0; 3], [80.0, 80.0, 200.0]));
    p.step(0.1, STILL, VIEW).unwrap();
    p.moved_outside("g_1", math::translation([200.0, 0.0, 0.0]));
    p.step(0.1, STILL, VIEW).unwrap();
    assert_eq!(p.out().text, "", "下一幀才交給積木");
    p.step(0.1, STILL, VIEW).unwrap();
    assert_eq!(p.out().text, "到了", "{:?}", p.out().errors);
    assert_eq!(p.out().scene.as_ref().map(|s| s.entry.as_str()), Some("scene_1/en"));
}
