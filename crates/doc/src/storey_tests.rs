use crate::{Doc, DocData};
use geom::{Geom, Transform};

fn doc_with_box(z: f64) -> (Doc, String) {
    let mut doc = Doc::default();
    let id = put_box(&mut doc, z);
    (doc, id)
}

fn put_box(doc: &mut Doc, z: f64) -> String {
    let before = doc.storey_frames();
    let t = Transform { p: [0.0, 0.0, z], ..Default::default() };
    let geom = Geom::Prim { kind: geom::PrimKind::Box, params: [("w".into(), 10.0)].into() };
    let id = doc.add_solid(geom, t, "方塊", None);
    doc.settle_storeys(&before);
    id
}

fn floors(doc: &Doc) -> Vec<(String, f64)> {
    doc.storeys().list().iter().enumerate().map(|(i, s)| (s.name.clone(), doc.storeys().floor(i))).collect()
}

fn floor(name: &str, z: f64) -> (String, f64) {
    (name.to_owned(), z)
}

#[test]
fn basements_go_below_without_moving_anything() {
    let (mut doc, a) = doc_with_box(0.0);
    doc.add_storey(None, 3000.0, true).unwrap();
    doc.add_storey(None, 2800.0, false).unwrap();
    doc.add_storey(None, 4000.0, true).unwrap();
    assert_eq!(floors(&doc), [floor("B1", -4000.0), floor("1F", 0.0), floor("2F", 3000.0)]);
    assert_eq!(doc.storeys().work_z(), -4000.0);
    assert_eq!(doc.get(&a).unwrap().transform().p[2], 0.0);
}

#[test]
fn deleting_a_storey_keeps_every_object_where_it_is() {
    let (mut doc, _) = doc_with_box(0.0);
    let first = doc.add_storey(None, 3000.0, false).unwrap();
    let second = doc.add_storey(None, 3000.0, false).unwrap();
    let b = put_box(&mut doc, 3000.0);
    let third = doc.add_storey(None, 3000.0, false).unwrap();
    doc.delete_storey(&second).unwrap();
    assert_eq!(floors(&doc), [floor("1F", 0.0), floor("3F", 6000.0)]);
    assert_eq!(doc.get(&b).unwrap().mark().storey, Some(first.clone()));
    doc.delete_storey(&first).unwrap();
    assert_eq!(floors(&doc), [floor("3F", 6000.0)]);
    assert_eq!(doc.on_storey(&third).len(), 2);
    doc.delete_storey(&third).unwrap();
    assert!(!doc.has_storeys() && !doc.has_marks(), "全部刪掉就和沒分過樓層一樣");
    assert_eq!(doc.get(&b).unwrap().transform().p[2], 3000.0);
}

#[test]
fn bad_names_and_heights_are_refused() {
    let mut doc = Doc::default();
    let id = doc.add_storey(Some("一樓"), 3000.0, false).unwrap();
    assert!(doc.add_storey(Some("一樓"), 3000.0, false).is_err());
    assert!(doc.add_storey(None, f64::NAN, false).is_err());
    assert!(doc.set_storey_height(&id, 0.0).is_err());
    assert!(doc.rename_storey(&id, " ").is_err());
    assert!(doc.set_active_storey(Some("x")).is_err());
    doc.rename_storey(&id, "一樓").unwrap();
    assert_eq!(doc.storeys().list().len(), 1);
}

#[test]
fn saved_files_keep_storeys_of_every_scene() {
    let (mut doc, a) = doc_with_box(0.0);
    assert!(!doc.to_project_json().unwrap().contains("storey"), "沒用到就不寫");
    let first = doc.add_storey(None, 3000.0, false).unwrap();
    doc.add_storey(None, 3000.0, false).unwrap();
    doc.set_storey_hidden(&first, true).unwrap();
    doc.add_scene(None, None, false).unwrap();
    assert!(doc.storeys().is_empty(), "新場景有自己的樓層");
    let text = doc.to_project_json().unwrap();
    assert!(text.contains("\"version\":21"));
    let mut back = Doc::default();
    let data: DocData = Doc::parse_project_json(&text).unwrap();
    back.load_data(data);
    back.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
    assert_eq!(back.storeys(), {
        doc.switch_scene(crate::scenes::MAIN_SCENE).unwrap();
        doc.storeys()
    });
    assert!(back.get(&a).unwrap().hidden(), "關著的樓層讀回來還是關著");

    let broken = text.replace("\"h\":3000.0", "\"h\":-1.0");
    assert_ne!(broken, text);
    assert!(Doc::parse_project_json(&broken).is_err());
}
