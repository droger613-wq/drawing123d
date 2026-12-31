use super::*;
use geom::PrimKind;

fn prop(name: &str, value: &str) -> Prop {
    Prop { name: name.into(), value: value.into() }
}

#[test]
fn props_follow_the_object_and_the_file() {
    let mut doc = Doc::default();
    let id = doc.add_prim(PrimKind::Box, Default::default());
    assert!(!doc.to_project_json().unwrap().contains("props"), "沒有時檔案和以前一樣");
    doc.set_props(&id, vec![prop(" 重量 ", "12.5"), prop("可拾取", "")]).unwrap();
    let want = [prop("重量", "12.5"), prop("可拾取", "")];
    assert_eq!(doc.find(&id).unwrap().props(), want);

    // 舊版讀不到，要拒絕而不是存回就遺失
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":20"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!(back.find(&id).unwrap().props(), want);
    // 在群組裡、在別的場景裡也算
    let other = doc.add_prim(PrimKind::Sphere, Default::default());
    doc.group(&[id.clone(), other], None).unwrap();
    assert!(doc.has_props());
    assert_eq!(doc.find(&id).unwrap().props(), want);
}

#[test]
fn bad_props_are_refused() {
    let mut doc = Doc::default();
    let id = doc.add_prim(PrimKind::Box, Default::default());
    let many = (0..33).map(|i| prop(&i.to_string(), "")).collect();
    for bad in [vec![prop(" ", "1")], vec![prop("a", "1"), prop("a ", "2")], vec![prop("a", &"字".repeat(201))], many] {
        assert!(doc.set_props(&id, bad).is_err());
    }
    assert!(doc.set_props("沒有", Vec::new()).is_err());
    assert!(doc.find(&id).unwrap().props().is_empty());
}
