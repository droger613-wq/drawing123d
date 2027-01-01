use crate::args::{InfoArgs, RunArgs};
use crate::{Api, Paths, project, test_dir};
use serde_json::{Value, json};

fn run(api: &mut Api, ops: Value) -> crate::ApiResult {
    api.run(&RunArgs { file: "a.d123".into(), ops: serde_json::from_value(ops).unwrap(), in_place: true, ..Default::default() })
}

fn solid(api: &mut Api) -> Value {
    let info = api.info(&InfoArgs { file: "a.d123".into() }).unwrap();
    info["objects"].as_array().unwrap().iter().find(|o| o["type"] == "solid").unwrap().clone()
}

#[test]
fn one_face_is_painted_repainted_and_cleared() {
    let dir = test_dir("paint_face");
    project::save(&session::Session::default(), &dir.join("a.d123")).unwrap();
    let mut api = Api::new(Paths::rooted(&dir).unwrap());
    run(&mut api, json!([
        {"op": "add_prim", "kind": "box", "params": {"w": 40, "d": 20, "h": 10}, "pos": [7, 0, 0], "as": "箱"},
        {"op": "paint_face", "id": "$箱", "face": "top_face", "color": "#ff0000"},
        {"op": "paint_face", "id": "$箱", "face": "bottom_face", "color": "#0000ff"},
        {"op": "paint_face", "id": "$箱", "face": "top_face", "color": "#00ff00", "angle_deg": 30},
    ]))
    .unwrap();
    let s = solid(&mut api);
    let paints = s["paints"].as_array().unwrap();
    assert_eq!(paints.iter().map(|p| p["color"].as_str().unwrap()).collect::<Vec<_>>(), ["#0000ff", "#00ff00"], "同一面只留最後塗的");
    assert_eq!((&paints[1]["point"][2], &paints[1]["place"]["angle"]), (&json!(10.0), &json!(30.0)));

    let id = &s["id"];
    run(&mut api, json!([{"op": "paint_face", "id": id, "face": "top_face", "clear": true}])).unwrap();
    assert_eq!(solid(&mut api)["paints"].as_array().unwrap().len(), 1);
    let bad = json!([{"op": "paint_face", "id": id, "face": "top_face", "preset": "nope"}]);
    assert!(run(&mut api, bad).is_err());
    run(&mut api, json!([{"op": "set_color", "ids": [id], "color": "#123456"}])).unwrap();
    assert!(solid(&mut api)["paints"].is_null(), "整個重新上色會蓋掉");
}
