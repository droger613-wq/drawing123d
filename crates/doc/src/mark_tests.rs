use super::*;
use geom::{Geom, PrimKind, Transform};

fn cube(doc: &mut Doc) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    doc.add_solid(geom, Transform::default(), "方塊", None)
}

fn reopened(doc: &Doc) -> Doc {
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&doc.to_project_json().unwrap()).unwrap());
    back
}

#[test]
fn a_tag_switches_its_objects_and_survives_the_file() {
    let mut doc = Doc::default();
    let (a, b) = (cube(&mut doc), cube(&mut doc));
    assert!(!doc.to_project_json().unwrap().contains("mark"), "沒用到時檔案和以前一樣");
    let wall = doc.add_tag(" 牆 ").unwrap();
    doc.assign_tag(std::slice::from_ref(&a), Some(&wall)).unwrap();
    doc.set_tag_hidden(&wall, true).unwrap();
    let seen = |d: &Doc| d.flatten(false).iter().map(|f| f.id.to_owned()).collect::<Vec<_>>();
    assert_eq!(seen(&doc), [b.clone()]);

    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":21"));
    let mut back = reopened(&doc);
    assert_eq!(seen(&back), [b.clone()], "開檔後標記還是關著");
    assert_eq!(back.tags[0].name, "牆");
    back.set_tag_hidden(&wall, false).unwrap();
    assert_eq!(seen(&back).len(), 2);

    // 刪標記不會刪物件
    doc.delete_tag(&wall).unwrap();
    assert_eq!(seen(&doc).len(), 2);
    assert!(doc.find(&a).unwrap().mark().tag.is_none());
}

#[test]
fn show_all_turns_tags_back_on() {
    let mut doc = Doc::default();
    let a = cube(&mut doc);
    let tag = doc.add_tag("牆").unwrap();
    doc.assign_tag(std::slice::from_ref(&a), Some(&tag)).unwrap();
    doc.set_tag_hidden(&tag, true).unwrap();
    assert_eq!(doc.show_all(), [a]);
    assert!(!doc.tags[0].hidden);
}

#[test]
fn names_are_checked() {
    let mut doc = Doc::default();
    let id = doc.add_tag("牆").unwrap();
    assert!(doc.add_tag("牆 ").is_err() && doc.add_tag("  ").is_err());
    doc.rename_tag(&id, "牆").unwrap();
    assert!(doc.rename_tag("gone", "門").is_err());
}

#[test]
fn a_locked_group_locks_what_is_inside() {
    let mut doc = Doc::default();
    let (a, b) = (cube(&mut doc), cube(&mut doc));
    let g = doc.group(&[a.clone(), b], None).unwrap();
    doc.set_locked(std::slice::from_ref(&g), true).unwrap();
    assert!(doc.is_locked(&a) && doc.is_locked(&g));
    assert!(reopened(&doc).is_locked(&a));

    let before = doc.locked_nodes();
    assert_eq!(before.len(), 1);
    doc.set_hidden(std::slice::from_ref(&g), true);
    assert!(before[0].same_in(&doc), "隱藏不算修改");
    doc.find_mut(&a).unwrap().transform_mut().p[0] += 5.0;
    assert!(!before[0].same_in(&doc));
}
