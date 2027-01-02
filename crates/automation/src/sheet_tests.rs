use super::*;
use crate::{Api, BatchOptions, Paths};
use serde_json::json;
use session::Session;

fn empty_sheet(title: &str) -> Sheet {
    Sheet {
        id: "sheet_1".into(),
        name: "圖紙 1".into(),
        paper: Paper::A3,
        landscape: true,
        scale_den: 50.0,
        title: title.into(),
        subtitle: "一樓".into(),
        views: Vec::new(),
    }
}

#[test]
fn frame_and_title_block_on_a3_landscape() {
    let doc = Doc::default();
    let mut kernel = Kernel::new();
    let svg = sheet_svg(&doc, &mut kernel, &empty_sheet("測試圖")).unwrap();
    assert!(svg.contains("width=\"420mm\""), "{svg}");
    assert!(svg.contains("測試圖"), "標題欄要有 title：{svg}");
    assert!(svg.contains("一樓"), "標題欄要有 subtitle：{svg}");
    assert!(svg.contains("A3 1:50"), "標題欄右下要有紙張與比例：{svg}");
}

#[test]
fn empty_title_falls_back_to_sheet_name() {
    let doc = Doc::default();
    let mut kernel = Kernel::new();
    let svg = sheet_svg(&doc, &mut kernel, &empty_sheet("")).unwrap();
    assert!(svg.contains("圖紙 1"), "title 空時用圖紙名稱：{svg}");
}

#[test]
fn elevation_view_label_and_geometry() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    api.run_batch(
        &mut s,
        &[
            json!({ "op": "add_prim", "kind": "box", "params": { "w": 6000, "d": 4000, "h": 3000 } }),
            json!({
                "op": "add_sheet", "name": "立面圖", "paper": "a3", "landscape": true, "scale": 50,
                "views": [{ "kind": "elevation", "dir": "front", "pos": [15, 30] }]
            }),
        ],
        &BatchOptions::default(),
    )
    .unwrap();
    let sheet = s.doc.sheets()[0].clone();
    let svg = sheet_svg(&s.doc, &mut api.kernel, &sheet).unwrap();
    assert!(svg.contains("立面（前）"), "視圖標籤：{svg}");
    assert!(svg.contains("width=\"420mm\""), "{svg}");
}
