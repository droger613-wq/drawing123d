use crate::info::info_json;
use crate::{test_dir, Api, BatchOptions, Paths};
use serde_json::{json, Value};
use session::Session;

/// 掃出文字裡的浮點數（容忍 `M15-4` 這種負號黏連與科學記號）。
fn numbers(text: &str) -> Vec<f64> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let starts = bytes[i].is_ascii_digit()
            || (bytes[i] == b'-' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_digit() || *b == b'.'))
            || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_digit()));
        if !starts {
            i += 1;
            continue;
        }
        let start = i;
        i += usize::from(bytes[i] == b'-');
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            let mut j = i + 1;
            if j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'+') {
                j += 1;
            }
            if j < bytes.len() && bytes[j].is_ascii_digit() {
                i = j;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        if let Ok(n) = text[start..i].parse::<f64>() {
            out.push(n);
        }
    }
    out
}

fn run(api: &mut Api, s: &mut Session, ops: &[Value]) -> Value {
    api.run_batch(s, ops, &BatchOptions::default()).unwrap()
}

/// SVG 裡全部水平線段的長度（紙上 mm）：解析 path 的 d 與 polyline 的
/// points，逐段量相鄰點；SVG 的 y 軸翻轉不影響水平長度。
fn horizontal_lengths(svg: &str) -> Vec<f64> {
    let mut lengths = Vec::new();
    let mut rest = svg;
    loop {
        let at = [rest.find(" d=\"").map(|i| (i, 4)), rest.find(" points=\"").map(|i| (i, 9))]
            .into_iter()
            .flatten()
            .min_by_key(|(i, _)| *i);
        let Some((start, skip)) = at else { break };
        let body = &rest[start + skip..];
        let Some(end) = body.find('"') else { break };
        let mut prev: Option<[f64; 2]> = None;
        let mut nums = numbers(&body[..end]).into_iter();
        while let (Some(x), Some(y)) = (nums.next(), nums.next()) {
            if let Some(p) = prev
                && (y - p[1]).abs() < 0.01
            {
                lengths.push((x - p[0]).abs());
            }
            prev = Some([x, y]);
        }
        rest = &body[end..];
    }
    lengths
}

#[test]
fn sheet_with_plan_elevation_section_and_svg_export() {
    let dir = test_dir("sheets-export");
    let mut api = Api::new(Paths::rooted(&dir).unwrap());
    let mut s = Session::default();
    // 6000mm 長的牆，1:50 在紙上是 120mm。
    run(&mut api, &mut s, &[
        json!({ "op": "add_storey", "name": "1F", "height": 3000 }),
        json!({ "op": "add_wall", "points": [[0, 0], [6000, 0]], "thickness": 150, "height": 3000 }),
        json!({ "op": "add_section", "name": "縱剖面", "axis": "y", "offset": 0, "as": "剖面" }),
        json!({
            "op": "add_sheet", "name": "圖紙 1", "paper": "a3", "landscape": true, "scale": 50,
            "title": "一樓圖", "subtitle": "平面／立面／剖面",
            "views": [
                { "kind": "plan", "storey": "1F", "pos": [15, 160] },
                { "kind": "elevation", "dir": "front", "pos": [15, 30] },
                { "kind": "section", "section": "$剖面", "pos": [220, 160] }
            ],
            "as": "圖紙"
        }),
    ]);

    let info = info_json(&s.doc, "x");
    let sheet = &info["sheets"][0];
    assert_eq!(
        (&sheet["name"], &sheet["paper"], &sheet["landscape"], &sheet["scale"]),
        (&json!("圖紙 1"), &json!("a3"), &json!(true), &json!(50.0))
    );
    let views = sheet["views"].as_array().unwrap();
    assert_eq!(views.len(), 3);
    assert_eq!(views[0]["kind"], "plan");
    assert!(views[0]["storey_id"].as_str().is_some_and(|id| !id.is_empty()));
    assert_eq!((&views[1]["kind"], &views[1]["dir"]), (&json!("elevation"), &json!("front")));
    assert_eq!(views[2]["kind"], "section");
    assert!(views[2]["section_id"].as_str().is_some_and(|id| !id.is_empty()));
    assert!(views.iter().all(|v| v["id"].as_str().is_some_and(|id| !id.is_empty())));

    // 沒給 path：SVG 內容直接當訊息回來。
    let out = run(&mut api, &mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1" })]);
    let svg = out["results"][0]["message"].as_str().unwrap();
    assert!(svg.contains("width=\"420mm\""), "A3 橫式寬 420mm：{svg}");
    assert!(svg.contains("一樓圖") && svg.contains("A3 1:50"), "{svg}");
    assert!(svg.contains("平面") && svg.contains("立面（前）") && svg.contains("縱剖面"), "視圖標籤：{svg}");
    let lengths = horizontal_lengths(svg);
    assert!(
        lengths.iter().any(|l| (l - 120.0).abs() < 0.5),
        "6000mm 牆 1:50 應有 120mm 水平線段，實際 {lengths:?}"
    );

    // 給 path：寫檔，訊息帶路徑；已存在沒 force 失敗。
    let out = run(&mut api, &mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "path": "sheet.svg" })]);
    assert!(out["results"][0]["message"].as_str().unwrap().contains("sheet.svg"));
    assert!(std::fs::read_to_string(dir.join("sheet.svg")).unwrap().contains("width=\"420mm\""));
    assert!(api
        .run_batch(&mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "path": "sheet.svg" })], &BatchOptions::default())
        .is_err());
    run(&mut api, &mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "path": "sheet.svg", "force": true })]);

    // DXF：沒給 path 內容當訊息回來；單位 mm、圖層與標題都在。
    let out = run(&mut api, &mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "format": "dxf" })]);
    let dxf = out["results"][0]["message"].as_str().unwrap();
    assert!(dxf.contains("$INSUNITS") && dxf.contains("一樓圖"), "{dxf}");
    assert!(dxf.contains("AcDbLayerTableRecord\n2\nvisible\n"), "圖層對應：{dxf}");
    // PDF：給 path 寫檔，檔頭是 %PDF、A3 橫式 MediaBox。
    let out = run(&mut api, &mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "format": "pdf", "path": "sheet.pdf" })]);
    assert!(out["results"][0]["message"].as_str().unwrap().contains("sheet.pdf"));
    let pdf = std::fs::read(dir.join("sheet.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7") && pdf.ends_with(b"%%EOF\n"));
    assert!(String::from_utf8_lossy(&pdf).contains("/MediaBox [0 0 1190.5512 841.8898]"));
    // 副檔名與 format 不一致要失敗。
    assert!(api
        .run_batch(&mut s, &[json!({ "op": "export_sheet", "sheet": "圖紙 1", "format": "pdf", "path": "sheet.svg", "force": true })], &BatchOptions::default())
        .is_err());

    // edit_sheet：改標題＋加視圖（預設格位照序號 3 排）同一 op。
    run(&mut api, &mut s, &[json!({
        "op": "edit_sheet", "sheet": "圖紙 1", "title": "改過的圖",
        "add_view": { "kind": "elevation", "dir": "back" }
    })]);
    let info = info_json(&s.doc, "x");
    assert_eq!(info["sheets"][0]["title"], "改過的圖");
    let views = info["sheets"][0]["views"].as_array().unwrap();
    assert_eq!(views.len(), 4);
    assert_eq!(views[3]["pos"], json!([205.0, 145.0]));
    let view_id = views[3]["id"].as_str().unwrap().to_owned();
    run(&mut api, &mut s, &[json!({ "op": "edit_sheet", "sheet": "圖紙 1", "remove_view": view_id })]);
    assert_eq!(info_json(&s.doc, "x")["sheets"][0]["views"].as_array().unwrap().len(), 3);
}

#[test]
fn bad_sheet_ops_leave_no_trace() {
    let mut api = Api::new(Paths::unrestricted());
    let mut s = Session::default();
    run(&mut api, &mut s, &[
        json!({ "op": "add_prim", "kind": "box", "params": { "w": 1000, "d": 1000, "h": 1000 } }),
        json!({ "op": "add_section", "name": "剖面 A", "axis": "y", "offset": 0 }),
        json!({
            "op": "add_sheet", "name": "圖紙 1",
            "views": [{ "kind": "section", "section": "剖面 A" }]
        }),
    ]);
    // 預設值：a3、直式、1:50，第一個視圖在格位 [15, 15]。
    let info = info_json(&s.doc, "x");
    assert_eq!(
        (&info["sheets"][0]["paper"], &info["sheets"][0]["landscape"], &info["sheets"][0]["scale"]),
        (&json!("a3"), &json!(false), &json!(50.0))
    );
    assert_eq!(info["sheets"][0]["views"][0]["pos"], json!([15.0, 15.0]));

    for bad in [
        json!({ "op": "add_sheet", "paper": "a5" }),
        json!({ "op": "add_sheet", "scale": 0 }),
        json!({ "op": "add_sheet", "views": [{ "kind": "section", "section": "不存在" }] }),
        json!({ "op": "add_sheet", "views": [{ "kind": "plan", "storey": "不存在" }] }),
        json!({ "op": "add_sheet", "views": [{ "kind": "elevation", "dir": "up" }] }),
        json!({ "op": "export_sheet", "sheet": "圖紙 1", "format": "png" }),
        // pdf 是二進位，沒給 path 不能匯出。
        json!({ "op": "export_sheet", "sheet": "圖紙 1", "format": "pdf" }),
        json!({ "op": "edit_sheet", "sheet": "圖紙 1", "delete": true, "name": "x" }),
        json!({ "op": "edit_sheet", "sheet": "圖紙 1", "remove_view": "v1", "name": "x" }),
        json!({ "op": "edit_sheet", "sheet": "圖紙 1" }),
        // 被圖紙引用的剖面不能刪。
        json!({ "op": "edit_section", "section": "剖面 A", "delete": true }),
    ] {
        assert!(api.run_batch(&mut s, &[bad.clone()], &BatchOptions::default()).is_err(), "{bad}");
    }
    assert_eq!(s.doc.sheets().len(), 1, "失敗的操作不留痕");
    assert_eq!(s.doc.sections().len(), 1, "被引用的剖面還在");

    // 圖紙刪掉後剖面就能刪。
    run(&mut api, &mut s, &[
        json!({ "op": "edit_sheet", "sheet": "圖紙 1", "delete": true }),
        json!({ "op": "edit_section", "section": "剖面 A", "delete": true }),
    ]);
    assert!(s.doc.sheets().is_empty() && s.doc.sections().is_empty());
}
