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
