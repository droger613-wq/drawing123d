use crate::info::info_json;
use crate::{Api, BatchOptions, Paths};
use serde_json::json;
use session::Session;

#[test]
fn a_two_storey_house_from_the_command_line() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    let path = json!([[0, 0], [6000, 0], [6000, 4000], [0, 4000]]);
    let out = api
        .run_batch(&mut s, &[
            json!({ "op": "add_storey" }),
            json!({ "op": "add_wall", "points": path, "closed": true, "as": "牆" }),
            json!({ "op": "add_opening", "wall": "$牆", "kind": "window", "as": "窗" }),
            json!({ "op": "add_storey", "copy_of": "1F", "as": "樓上" }),
            json!({ "op": "edit_storey", "storey": "1F", "name": "一樓", "height": 3600 }),
            json!({ "op": "set_storey", "storey": "一樓" }),
            json!({ "op": "add_prim", "kind": "box", "as": "箱" }),
            json!({ "op": "set_storey", "storey": "2F", "ids": ["$箱"] }),
            json!({ "op": "edit_storey", "storey": "2F", "hidden": true }),
        ], &BatchOptions::default())
        .unwrap();
    assert_eq!(out["aliases"]["樓上"].as_array().unwrap().len(), 2, "牆和窗，不含窗裡面的零件");
    let info = info_json(&s.doc, "x");
    let floors = &info["storeys"];
    assert_eq!((&floors[0]["name"], &floors[0]["z"], &floors[0]["height"]), (&json!("一樓"), &json!(0.0), &json!(3600.0)));
    assert_eq!((&floors[1]["name"], &floors[1]["z"], &floors[1]["hidden"]), (&json!("2F"), &json!(3600.0), &json!(true)));
    assert_eq!(floors[0]["active"], json!(true));
    let all = info["objects"].as_array().unwrap();
    let up: Vec<_> = all.iter().filter(|o| o["storey"] == floors[1]["id"]).collect();
    assert_eq!(up.len(), 3);
    assert!(up.iter().all(|o| o["hidden"] == json!(true)));
    let wall = up.iter().find(|o| o["wall"].is_object()).unwrap();
    assert_eq!((&wall["pos"][2], &wall["wall"]["height"]), (&json!(3600.0), &json!(3000.0)));
    let low = all.iter().find(|o| o["wall"].is_object() && o["storey"] == floors[0]["id"]).unwrap();
    assert_eq!(low["wall"]["height"], json!(3600.0), "和樓高一樣高的牆跟著改");

    for bad in [
        json!({ "op": "set_storey", "storey": "9F" }),
        json!({ "op": "edit_storey", "storey": "2F" }),
        json!({ "op": "add_storey", "copy_of": "2F", "height": 3000 }),
        json!({ "op": "add_storey", "height": 1 }),
    ] {
        assert!(api.run_batch(&mut s, &[bad], &BatchOptions::default()).is_err());
    }
}
