use crate::{Doc, Paper, SheetDim, SheetDir, SheetView, SheetViewKind};

fn plan(storey_id: Option<String>) -> SheetView {
    SheetView::new(SheetViewKind::Plan { storey_id }, [10.0, 20.0], None)
}

fn elevation(dir: SheetDir) -> SheetView {
    SheetView::new(SheetViewKind::Elevation { dir }, [30.0, 40.0], Some(20.0))
}

fn section(section_id: &str) -> SheetView {
    SheetView::new(SheetViewKind::Section { section_id: section_id.into() }, [50.0, 60.0], None)
}

#[test]
fn paper_sizes_and_labels() {
    assert_eq!(Paper::A4.size_mm(false), [210.0, 297.0]);
    assert_eq!(Paper::A4.size_mm(true), [297.0, 210.0]);
    assert_eq!(Paper::A3.size_mm(false), [297.0, 420.0]);
    assert_eq!(Paper::A3.size_mm(true), [420.0, 297.0]);
    assert_eq!(Paper::A2.size_mm(false), [420.0, 594.0]);
    assert_eq!(Paper::A2.size_mm(true), [594.0, 420.0]);
    assert_eq!(Paper::A1.size_mm(false), [594.0, 841.0]);
    assert_eq!(Paper::A1.size_mm(true), [841.0, 594.0]);
    assert_eq!([Paper::A4, Paper::A3, Paper::A2, Paper::A1].map(Paper::label), ["A4", "A3", "A2", "A1"]);
}

#[test]
fn add_update_delete_sheets_and_views() {
    let mut doc = Doc::default();
    let storey = doc.add_storey(None, 3000.0, false).unwrap();
    let cut = doc.add_section(Some("剖面 A"), 1, 0.0).unwrap();
    let views = vec![plan(Some(storey)), elevation(SheetDir::Front), section(&cut)];
    let a = doc.add_sheet(None, Paper::A3, true, 50.0, "平面圖", "一樓", views).unwrap();
    let b = doc.add_sheet(Some(" 立面圖 "), Paper::A4, false, 100.0, "", "", Vec::new()).unwrap();
    assert_eq!(doc.sheets()[0].name, "圖紙 1");
    assert_eq!(doc.sheets()[1].name, "立面圖", "名稱去頭尾空白");
    assert!(a.starts_with("sheet_") && doc.sheets()[0].views.iter().all(|v| v.id.starts_with("view_")));
    let ids: Vec<_> = doc.sheets()[0].views.iter().map(|v| &v.id).collect();
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "視圖 id 不重複");

    // 自動編號跳過用過的名稱
    doc.update_sheet(&a, Some("圖紙 2"), None, None, None, None, None).unwrap();
    doc.add_sheet(None, Paper::A2, false, 50.0, "", "", Vec::new()).unwrap();
    assert_eq!(doc.sheets()[2].name, "圖紙 1");
    assert!(doc.update_sheet(&a, Some("圖紙 2"), None, None, None, None, None).is_ok(), "改成自己的名字可以");

    doc.update_sheet(&b, None, Some(Paper::A1), Some(true), Some(25.0), Some("標題"), Some("副標")).unwrap();
    let sheet = &doc.sheets()[1];
    assert_eq!((sheet.paper, sheet.landscape, sheet.scale_den), (Paper::A1, true, 25.0));
    assert_eq!((sheet.title.as_str(), sheet.subtitle.as_str()), ("標題", "副標"));
    doc.update_sheet(&b, None, None, Some(false), None, Some(""), Some("")).unwrap();
    assert!(!doc.sheets()[1].landscape && doc.sheets()[1].title.is_empty());

    let view = doc.add_sheet_view(&b, elevation(SheetDir::Left)).unwrap();
    assert_eq!(doc.sheets()[1].views.len(), 1);
    doc.remove_sheet_view(&b, &view).unwrap();
    assert!(doc.sheets()[1].views.is_empty());
    assert_eq!(doc.remove_sheet_view(&b, &view).unwrap_err(), "找不到這個圖紙視圖");
    assert_eq!(doc.remove_sheet_view("nope", &view).unwrap_err(), "找不到這張圖紙");

    doc.delete_sheet(&b).unwrap();
    assert_eq!(doc.sheets().len(), 2);
    assert_eq!(doc.delete_sheet(&b).unwrap_err(), "找不到這張圖紙");
}

#[test]
fn bad_sheets_are_refused_without_a_trace() {
    let mut doc = Doc::default();
    let cut = doc.add_section(None, 1, 0.0).unwrap();
    let a = doc.add_sheet(Some("平面圖"), Paper::A3, true, 50.0, "標題", "", vec![section(&cut)]).unwrap();
    let before = doc.sheets().to_vec();
    let long = "圖".repeat(61);
    let add = |doc: &mut Doc, name, scale_den, title: &str, views| {
        doc.add_sheet(name, Paper::A4, false, scale_den, title, "", views)
    };
    assert_eq!(add(&mut doc, Some("平面圖"), 50.0, "", vec![]).unwrap_err(), "已經有同名的圖紙");
    assert_eq!(add(&mut doc, Some(" "), 50.0, "", vec![]).unwrap_err(), "圖紙的名稱不能空白，最多 60 字");
    assert_eq!(add(&mut doc, Some(&long), 50.0, "", vec![]).unwrap_err(), "圖紙的名稱不能空白，最多 60 字");
    for scale in [0.0, -50.0, f64::NAN, f64::INFINITY] {
        assert_eq!(add(&mut doc, None, scale, "", vec![]).unwrap_err(), "圖紙比例必須是正數");
    }
    assert_eq!(add(&mut doc, None, 50.0, &long, vec![]).unwrap_err(), "圖紙標題最多 60 字");
    assert_eq!(
        doc.add_sheet(None, Paper::A4, false, 50.0, "", &long, vec![]).unwrap_err(),
        "圖紙標題最多 60 字",
        "副標題一樣最多 60 字"
    );
    let bad_pos = SheetView::new(SheetViewKind::Elevation { dir: SheetDir::Back }, [f64::NAN, 0.0], None);
    assert_eq!(add(&mut doc, None, 50.0, "", vec![bad_pos]).unwrap_err(), "圖紙位置必須是有限數值");
    let bad_scale = SheetView::new(SheetViewKind::Elevation { dir: SheetDir::Right }, [0.0, 0.0], Some(0.0));
    assert_eq!(add(&mut doc, None, 50.0, "", vec![bad_scale]).unwrap_err(), "圖紙比例必須是正數");
    assert_eq!(add(&mut doc, None, 50.0, "", vec![section("nope")]).unwrap_err(), "圖紙引用的剖面不存在");
    assert_eq!(add(&mut doc, None, 50.0, "", vec![plan(Some("nope".into()))]).unwrap_err(), "圖紙引用的樓層不存在");
    assert_eq!(doc.sheets(), before.as_slice(), "失敗不留痕");

    // 改圖紙、加視圖失敗也一樣不動原值
    doc.add_sheet(Some("立面圖"), Paper::A4, false, 100.0, "", "", vec![]).unwrap();
    let before = doc.sheets().to_vec();
    assert_eq!(
        doc.update_sheet(&a, Some("立面圖"), None, None, None, None, None).unwrap_err(),
        "已經有同名的圖紙"
    );
    assert_eq!(doc.update_sheet(&a, None, None, None, Some(0.0), None, None).unwrap_err(), "圖紙比例必須是正數");
    assert_eq!(doc.update_sheet(&a, None, None, None, None, Some(&long), None).unwrap_err(), "圖紙標題最多 60 字");
    assert_eq!(doc.update_sheet("nope", None, None, None, None, None, None).unwrap_err(), "找不到這張圖紙");
    assert_eq!(doc.add_sheet_view(&a, section("nope")).unwrap_err(), "圖紙引用的剖面不存在");
    assert_eq!(doc.add_sheet_view("nope", plan(None)).unwrap_err(), "找不到這張圖紙");
    assert_eq!(doc.sheets(), before.as_slice());
}

#[test]
fn saved_files_keep_sheets_of_every_scene() {
    let mut doc = Doc::default();
    assert!(!doc.to_project_json().unwrap().contains("sheets"), "沒用到就不寫");
    let storey = doc.add_storey(None, 3000.0, false).unwrap();
    let cut = doc.add_section(None, 1, 0.0).unwrap();
    let views = vec![plan(Some(storey)), plan(None), elevation(SheetDir::Front), section(&cut)];
    doc.add_sheet(None, Paper::A3, true, 50.0, "平面圖", "", views).unwrap();

    doc.add_scene(None, None, false).unwrap();
    assert!(doc.sheets().is_empty(), "新場景有自己的圖紙清單");
    assert!(doc.has_sheets(), "收起來的場景有圖紙也算");
    // 同名圖紙在不同場景互不相干
    doc.add_sheet(Some("圖紙 1"), Paper::A4, false, 100.0, "", "", Vec::new()).unwrap();
    let text = doc.to_project_json().unwrap();
    assert!(text.contains("\"version\":21"), "有圖紙才升 21");
    assert!(text.contains("\"paper\":\"a3\"") && text.contains("\"landscape\":true"));
    assert!(text.contains("\"type\":\"plan\"") && text.contains("\"type\":\"elevation\""));
    assert!(text.contains("\"type\":\"section\"") && text.contains("\"dir\":\"front\""));
    assert!(!text.contains("\"title\":\"\"") && !text.contains("\"subtitle\":\"\""), "空標題不寫入");
    assert!(!text.contains("\"landscape\":false") && !text.contains("\"views\":[]"), "空值不寫入");

    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&text).unwrap());
    assert_eq!(back.sheets(), doc.sheets());
    back.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
    doc.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
    assert_eq!(back.sheets(), doc.sheets(), "兩個場景的圖紙都存得回來");

    // 刪光就回到沒有圖紙的檔案
    for id in doc.sheets().iter().map(|s| s.id.clone()).collect::<Vec<_>>() {
        doc.delete_sheet(&id).unwrap();
    }
    let other = doc.scenes().list()[1].id.clone();
    doc.switch_scene(&other).unwrap();
    let id = doc.sheets()[0].id.clone();
    doc.delete_sheet(&id).unwrap();
    assert!(!doc.has_sheets());
    assert!(!doc.to_project_json().unwrap().contains("sheets"));
}

#[test]
fn old_files_without_sheets_still_open() {
    // 圖紙功能之前的檔案：沒有 sheets 欄位，讀進來是空清單，也不升 21
    let old = r#"{"format":"Drawing123D","version":2,"units":"mm","doc":{"nodes":[]}}"#;
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(old).unwrap());
    assert!(doc.sheets().is_empty());
    let text = doc.to_project_json().unwrap();
    assert!(!text.contains("sheets") && !text.contains("\"version\":21"));
}

#[test]
fn deleting_a_section_used_by_a_sheet_is_refused() {
    let mut doc = Doc::default();
    let cut = doc.add_section(None, 1, 0.0).unwrap();
    let sheet = doc.add_sheet(None, Paper::A3, false, 50.0, "", "", vec![section(&cut)]).unwrap();
    assert_eq!(
        doc.delete_section(&cut).unwrap_err(),
        "這個剖面被圖紙使用，請先從圖紙移除"
    );
    assert_eq!(doc.sections().len(), 1, "失敗不留痕");
    let view = doc.sheets()[0].views[0].id.clone();
    doc.remove_sheet_view(&sheet, &view).unwrap();
    doc.delete_section(&cut).unwrap();
    assert!(doc.sections().is_empty());
}

#[test]
fn broken_sheet_lists_are_refused() {
    let file = |sheets: &str| {
        format!(
            r#"{{"format":"Drawing123D","version":21,"units":"mm","doc":{{"nodes":[],"sheets":{sheets}}}}}"#
        )
    };
    let sheet = |id: &str, name: &str, scale: f64, views: &str| {
        format!(r#"{{"id":"{id}","name":"{name}","paper":"a4","scale_den":{scale},"views":{views}}}"#)
    };
    let bad = "檔案裡的圖紙清單不正確";
    let cases = [
        sheet("", "圖紙 1", 50.0, "[]"),
        sheet("sheet_1", " ", 50.0, "[]"),
        sheet("sheet_1", "圖紙 1", 0.0, "[]"),
        format!("[{},{}]", sheet("sheet_1", "圖紙 1", 50.0, "[]"), sheet("sheet_1", "圖紙 2", 50.0, "[]")),
        format!("[{},{}]", sheet("sheet_1", "圖紙 1", 50.0, "[]"), sheet("sheet_2", "圖紙 1", 50.0, "[]")),
        sheet(
            "sheet_1",
            "圖紙 1",
            50.0,
            r#"[{"id":"view_1","kind":{"type":"elevation","dir":"front"},"pos":[0,0]},{"id":"view_1","kind":{"type":"elevation","dir":"back"},"pos":[0,0]}]"#,
        ),
        sheet(
            "sheet_1",
            "圖紙 1",
            50.0,
            r#"[{"id":"","kind":{"type":"elevation","dir":"front"},"pos":[0,0]}]"#,
        ),
        sheet(
            "sheet_1",
            "圖紙 1",
            50.0,
            r#"[{"id":"view_1","kind":{"type":"elevation","dir":"front"},"pos":[0,0],"scale_den":-1}]"#,
        ),
        format!(
            r#"[{{"id":"sheet_1","name":"圖紙 1","paper":"a4","scale_den":50,"title":"{}"}}]"#,
            "圖".repeat(61)
        ),
    ];
    for sheets in &cases {
        let text = if sheets.starts_with('[') { file(sheets) } else { file(&format!("[{sheets}]")) };
        assert_eq!(Doc::parse_project_json(&text).unwrap_err(), bad, "{text}");
    }
    // 引用不存在的剖面／樓層
    let dangling = sheet(
        "sheet_1",
        "圖紙 1",
        50.0,
        r#"[{"id":"view_1","kind":{"type":"section","section_id":"nope"},"pos":[0,0]}]"#,
    );
    assert_eq!(Doc::parse_project_json(&file(&format!("[{dangling}]"))).unwrap_err(), "圖紙引用的剖面不存在");
    let dangling = sheet(
        "sheet_1",
        "圖紙 1",
        50.0,
        r#"[{"id":"view_1","kind":{"type":"plan","storey_id":"nope"},"pos":[0,0]}]"#,
    );
    assert_eq!(Doc::parse_project_json(&file(&format!("[{dangling}]"))).unwrap_err(), "圖紙引用的樓層不存在");
}

#[test]
fn broken_sheets_in_parked_scenes_are_refused() {
    // 收起來的場景也要檢查，而且引用看的是那個場景自己的剖面
    let text = r#"{"format":"Drawing123D","version":21,"units":"mm",
        "doc":{"nodes":[],"sections":[{"id":"sec_1","name":"剖面 1","axis":1,"offset":0}]},
        "scenes":{"active":"main","list":[
            {"id":"main","name":""},
            {"id":"scene_2","name":"場景 2","content":{"nodes":[],"sheets":[
                {"id":"sheet_1","name":"圖紙 1","paper":"a4","scale_den":50,"views":[
                    {"id":"view_1","kind":{"type":"section","section_id":"sec_1"},"pos":[0,0]}]}]}}]}}"#;
    assert_eq!(Doc::parse_project_json(text).unwrap_err(), "圖紙引用的剖面不存在");
}

#[test]
fn loaded_sheet_ids_are_not_reused() {
    let text = r#"{"format":"Drawing123D","version":21,"units":"mm","doc":{"nodes":[],"sheets":[
        {"id":"sheet_900000000","name":"圖紙 1","paper":"a4","scale_den":50,"views":[
            {"id":"view_900000001","kind":{"type":"elevation","dir":"front"},"pos":[0,0]}]}]}}"#;
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(text).unwrap());
    let id = doc.add_sheet(None, Paper::A4, false, 50.0, "", "", vec![plan(None)]).unwrap();
    let number = |id: &str| id.rsplit('_').next().unwrap().parse::<u64>().unwrap();
    assert!(number(&id) > 900_000_001);
    assert!(number(&doc.sheets()[1].views[0].id) > 900_000_001);
}

#[test]
fn sheet_dims_roundtrip_as_version_22_and_follow_the_view() {
    let mut doc = Doc::default();
    let id = doc.add_sheet(None, Paper::A3, true, 50.0, "", "", vec![elevation(SheetDir::Front)]).unwrap();
    assert!(doc.to_project_json().unwrap().contains("\"version\":21"), "沒尺寸仍是 21");
    let view_id = doc.sheets()[0].views[0].id.clone();
    let dim_id = doc.add_sheet_dim(&id, SheetDim::new(view_id.clone(), [0.0, 0.0], [120.0, 0.0], 8.0)).unwrap();
    assert!(dim_id.starts_with("dim_"));
    let text = doc.to_project_json().unwrap();
    assert!(text.contains("\"version\":22"), "有尺寸升 22：{text}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&text).unwrap());
    assert_eq!(back.sheets(), doc.sheets(), "存檔往返");
    // 未來版本 23 仍拒絕；壞尺寸（重合點／引用不存在）也拒絕
    assert!(Doc::parse_project_json(&text.replace("\"version\":22", "\"version\":23")).is_err());
    assert!(doc.add_sheet_dim(&id, SheetDim::new(view_id.clone(), [1.0, 1.0], [1.0, 1.0], 8.0)).is_err());
    assert_eq!(doc.add_sheet_dim(&id, SheetDim::new("nope".into(), [0.0, 0.0], [1.0, 0.0], 8.0)).unwrap_err(), "找不到這個圖紙視圖");
    doc.move_sheet_view(&id, &view_id, [40.0, 50.0]).unwrap();
    assert_eq!(doc.sheets()[0].views[0].pos, [40.0, 50.0]);
    doc.update_sheet_dim_offset(&id, &dim_id, -6.0).unwrap();
    assert_eq!(doc.sheets()[0].dims[0].offset, -6.0);
    // 移除視圖一併移除綁它的尺寸
    doc.remove_sheet_view(&id, &view_id).unwrap();
    assert!(doc.sheets()[0].dims.is_empty());
    assert_eq!(doc.remove_sheet_dim(&id, &dim_id).unwrap_err(), "找不到這個圖紙尺寸");
}
