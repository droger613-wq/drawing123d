use crate::info::info_json;
use crate::{Api, BatchOptions, Paths};
use serde_json::{Value, json};
use session::Session;

/// 匯入測試用的人物；回傳人物 id。
fn imported(s: &mut Session) -> String {
    let glb = include_bytes!("../../../geom/src/glb/testdata/arm.glb");
    let import = geom::glb::parse_glb(glb, "工人").unwrap();
    let said = s.execute(session::Command::ImportGlb { import }).unwrap();
    assert_eq!(said, "已匯入人物「工人」（3 個物件、3 根骨頭、2 個動作）");
    s.selection[0].clone()
}

#[test]
fn 動作可以改名與刪掉() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    let id = imported(&mut s);
    let info = info_json(&s.doc, "in-memory")["figures"].clone();
    assert_eq!((&info[0]["id"], &info[0]["name"], &info[0]["bones"][1]["name"]), (&json!(id), &json!("工人"), &json!("上臂")));
    assert_eq!(info[0]["motions"][1], json!({ "id": "mo_2", "name": "跳", "secs": 1.5 }));
    let mut run = |s: &mut Session, motions: Value| {
        api.run_batch(s, &[json!({ "op": "figure_motions_set", "id": id, "motions": motions })], &BatchOptions::default())
    };
    run(&mut s, json!([{ "id": "mo_2", "name": "跳起來" }])).unwrap();
    assert_eq!(s.doc.figures()[0].rig.motions.len(), 1);
    assert_eq!(s.doc.figures()[0].rig.motions[0].name, "跳起來");
    assert!(run(&mut s, json!([{ "id": "mo_1" }])).is_err(), "已經刪掉的動作");
    s.execute(session::Command::Undo).unwrap();
    assert_eq!(s.doc.figures()[0].rig.motions.len(), 2);
}

#[test]
fn 幫物件裝骨架再調整() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    let block = |z: f64, d: f64| json!({ "op": "add_prim", "kind": "box", "params": { "w": 300, "d": 200, "h": d }, "pos": [0, 0, z] });
    let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
    run(&mut s, &[block(0.0, 1500.0), block(1500.0, 300.0)]).unwrap();
    let ids: Vec<String> = s.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
    run(&mut s, &[json!({ "op": "figure_build", "ids": ids, "name": "工人", "joints": { "head": [0, 0, 1500] } })]).unwrap();
    let info = info_json(&s.doc, "in-memory")["figures"][0].clone();
    assert_eq!((&info["name"], &info["joints"]["head"], &info["bones"][2]["name"]), (&json!("工人"), &json!([0.0, 0.0, 1500.0]), &json!("head")));
    let g = info["id"].clone();
    let again = |parts: Value, joints: Value| json!({ "op": "figure_build", "ids": [g], "parts": parts, "joints": joints });
    run(&mut s, &[again(json!({ ids[1].clone(): "left_hand" }), json!({}))]).unwrap();
    assert_eq!(info_json(&s.doc, "in-memory")["figures"][0]["joints"], info["joints"], "沒寫的關節不動");
    assert!(run(&mut s, &[again(json!({ ids[1].clone(): "tail" }), json!({}))]).is_err());
    assert!(run(&mut s, &[again(json!({}), json!({ "tail": [0, 0, 0] }))]).is_err());
}

#[test]
fn 加內建動作與自己寫的動作() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    let mut run = |s: &mut Session, op: Value| api.run_batch(s, &[op], &BatchOptions::default());
    run(&mut s, json!({ "op": "add_prim", "kind": "box", "params": { "w": 300, "d": 200, "h": 1700 } })).unwrap();
    let id = s.doc.nodes[0].id().to_owned();
    run(&mut s, json!({ "op": "figure_build", "ids": [id] })).unwrap();
    let g = s.doc.figures()[0].node.id.clone();
    run(&mut s, json!({ "op": "figure_motion_add", "id": g, "preset": "walk", "name": "走路" })).unwrap();
    let keys = json!([{ "secs": 0 }, { "secs": 0.6, "turns": { "right_upper_arm": [0, 160, 0] } }]);
    run(&mut s, json!({ "op": "figure_motion_add", "id": g, "keys": keys })).unwrap();
    let motions = info_json(&s.doc, "in-memory")["figures"][0]["motions"].clone();
    assert_eq!((&motions[0]["name"], &motions[0]["secs"], &motions[1]["secs"]), (&json!("走路"), &json!(1.0), &json!(0.6)));
    for bad in [json!({ "preset": "fly" }), json!({}), json!({ "keys": [{ "secs": 0, "turns": { "tail": [0, 0, 0] } }] })] {
        let mut op = json!({ "op": "figure_motion_add", "id": g });
        op.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(run(&mut s, op).is_err());
    }
}
