use crate::{Doc, DocData};

#[test]
fn add_rename_update_delete_sections() {
    let mut doc = Doc::default();
    let a = doc.add_section(None, 2, 1200.0).unwrap();
    let b = doc.add_section(Some("正面"), 1, -500.0).unwrap();
    let names: Vec<_> = doc.sections().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["剖面 1", "正面"]);
    // 自動編號跳過用過的名稱
    doc.rename_section(&a, "剖面 2").unwrap();
    doc.add_section(None, 0, 0.0).unwrap();
    assert_eq!(doc.sections()[2].name, "剖面 1");
    doc.update_section(&b, Some(0), None).unwrap();
    assert_eq!((doc.sections()[1].axis, doc.sections()[1].offset), (0, -500.0));
    doc.update_section(&b, None, Some(250.0)).unwrap();
    assert_eq!(doc.sections()[1].offset, 250.0);
    doc.delete_section(&b).unwrap();
    assert_eq!(doc.sections().len(), 2);
    assert!(doc.delete_section(&b).is_err());
}

#[test]
fn bad_sections_are_refused_without_a_trace() {
    let mut doc = Doc::default();
    let a = doc.add_section(Some("平面"), 2, 1200.0).unwrap();
    assert!(doc.add_section(Some("平面"), 2, 0.0).is_err(), "重名");
    assert!(doc.add_section(Some(" "), 2, 0.0).is_err(), "空白名稱");
    assert!(doc.add_section(None, 3, 0.0).is_err(), "軸向超出");
    assert!(doc.add_section(None, 2, f64::NAN).is_err(), "位置非有限");
    assert!(doc.rename_section(&a, " ").is_err());
    assert!(doc.update_section(&a, Some(9), Some(0.0)).is_err());
    assert!(doc.update_section("nope", None, Some(0.0)).is_err());
    assert_eq!(doc.sections().len(), 1);
    assert_eq!((doc.sections()[0].axis, doc.sections()[0].offset), (2, 1200.0), "失敗不改原值");
    assert!(doc.rename_section(&a, "平面").is_ok(), "改成自己的名字可以");
}

#[test]
fn saved_files_keep_sections_of_every_scene() {
    let mut doc = Doc::default();
    assert!(!doc.to_project_json().unwrap().contains("sections"), "沒用到就不寫");
    doc.add_section(Some("一樓平面"), 2, 1200.0).unwrap();
    doc.add_section(None, 1, 0.0).unwrap();
    doc.add_scene(None, None, false).unwrap();
    assert!(doc.sections().is_empty(), "新場景有自己的剖面清單");
    doc.add_section(Some("二樓平面"), 2, 4200.0).unwrap();
    let text = doc.to_project_json().unwrap();
    assert!(text.contains("\"version\":21"), "有剖面清單才升 21");
    let mut back = Doc::default();
    let data: DocData = Doc::parse_project_json(&text).unwrap();
    back.load_data(data);
    assert_eq!(back.sections(), doc.sections());
    back.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
    doc.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
    assert_eq!(back.sections(), doc.sections());

    // 刪光就回到沒有剖面的檔案
    for id in doc.sections().iter().map(|s| s.id.clone()).collect::<Vec<_>>() {
        doc.delete_section(&id).unwrap();
    }
    let other = doc.scenes().list()[1].id.clone();
    doc.switch_scene(&other).unwrap();
    let id = doc.sections()[0].id.clone();
    doc.delete_section(&id).unwrap();
    assert!(!doc.has_sections());
    assert!(!doc.to_project_json().unwrap().contains("sections"));

    let broken = text.replace("\"axis\":2", "\"axis\":9");
    assert_ne!(broken, text);
    assert!(Doc::parse_project_json(&broken).is_err(), "壞掉的剖面清單要拒絕");
}

#[test]
fn old_files_without_sections_still_open() {
    // 剖面功能之前的檔案：沒有 sections 欄位，讀進來是空清單
    let old = r#"{"format":"Drawing123D","version":2,"units":"mm","doc":{"nodes":[]}}"#;
    let mut doc = Doc::default();
    doc.load_data(Doc::parse_project_json(old).unwrap());
    assert!(doc.sections().is_empty());
    assert!(!doc.to_project_json().unwrap().contains("\"version\":21"));
}
