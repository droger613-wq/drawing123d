use crate::info::info_json;
use crate::{Api, BatchOptions, Paths};
use serde_json::json;
use session::Session;

#[test]
fn saved_sections_from_the_command_line() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    api.run_batch(&mut s, &[
        json!({ "op": "add_section", "name": "一樓平面", "axis": "z", "offset": 1200, "as": "平面" }),
        json!({ "op": "add_section", "axis": "y", "offset": -500 }),
        json!({ "op": "edit_section", "section": "$平面", "offset": 1500 }),
        json!({ "op": "edit_section", "section": "剖面 1", "name": "正面", "axis": "x" }),
    ], &BatchOptions::default()).unwrap();
    let info = info_json(&s.doc, "x");
    let list = &info["sections"];
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(
        (&list[0]["name"], &list[0]["axis"], &list[0]["offset"]),
        (&json!("一樓平面"), &json!("z"), &json!(1500.0))
    );
    assert_eq!(
        (&list[1]["name"], &list[1]["axis"], &list[1]["offset"]),
        (&json!("正面"), &json!("x"), &json!(-500.0))
    );
    assert!(list[0]["id"].as_str().is_some_and(|id| !id.is_empty()));

    api.run_batch(&mut s, &[json!({ "op": "edit_section", "section": "正面", "delete": true })], &BatchOptions::default())
        .unwrap();
    assert_eq!(s.doc.sections().len(), 1);

    for bad in [
        json!({ "op": "add_section", "name": "一樓平面" }),
        json!({ "op": "add_section", "axis": "w" }),
        json!({ "op": "edit_section", "section": "不存在" }),
        json!({ "op": "edit_section", "section": "一樓平面" }),
        json!({ "op": "edit_section", "section": "一樓平面", "delete": true, "offset": 0 }),
    ] {
        assert!(api.run_batch(&mut s, &[bad], &BatchOptions::default()).is_err());
    }
    assert_eq!(s.doc.sections().len(), 1, "失敗的操作不留痕");
}
