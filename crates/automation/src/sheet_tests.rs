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
        dims: Vec::new(),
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

#[test]
fn sheet_dim_shows_in_svg_dxf_and_pdf() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    api.run_batch(&mut s, &[
        json!({ "op": "add_prim", "kind": "box", "params": { "w": 6000, "d": 4000, "h": 3000 } }),
        json!({ "op": "add_sheet", "name": "圖", "paper": "a3", "landscape": true, "scale": 50,
                "views": [{ "kind": "elevation", "dir": "front", "pos": [15, 30] }] }),
    ], &BatchOptions::default()).unwrap();
    let view_id = s.doc.sheets()[0].views[0].id.clone();
    // 紙上 120mm × 比例 50 = 6000mm
    api.run_batch(&mut s, &[json!({ "op": "edit_sheet", "sheet": "圖",
        "add_dim": { "view": view_id, "a": [0, 0], "b": [120, 0], "offset": 8 } })],
        &BatchOptions::default()).unwrap();
    let sheet = s.doc.sheets()[0].clone();
    let svg = sheet_svg(&s.doc, &mut api.kernel, &sheet).unwrap();
    assert!(svg.contains("data-layer=\"dim\"") && svg.contains(">6000<"), "{svg}");
    let dxf = sheet_dxf(&s.doc, &mut api.kernel, &sheet).unwrap();
    assert!(dxf.contains("DIMENSION"), "DXF 尺寸要是 DIMENSION 物件");
    assert!(sheet_pdf(&s.doc, &mut api.kernel, &sheet).unwrap().starts_with(b"%PDF"));
    // move_view 後尺寸跟著視圖走（SVG 尺寸線起點 x 從 15 變 25）
    api.run_batch(&mut s, &[json!({ "op": "edit_sheet", "sheet": "圖",
        "move_view": { "view": view_id, "pos": [25, 30] } })], &BatchOptions::default()).unwrap();
    let svg = sheet_svg(&s.doc, &mut api.kernel, &s.doc.sheets()[0].clone()).unwrap();
    assert!(svg.contains("M25,"), "尺寸跟著視圖：{svg}");
}
