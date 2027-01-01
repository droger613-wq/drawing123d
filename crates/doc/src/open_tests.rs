use super::*;
use geom::{Geom, PrimKind};

fn cube(doc: &mut Doc, p: [f64; 3]) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    doc.add_solid(geom, Transform { p, ..Transform::default() }, "方塊", None)
}

/// 轉過、移動過的群組，前後各有一個不在群組裡的物件。
fn sample() -> (Doc, String, [String; 4]) {
    let mut doc = Doc::default();
    let ids = [[0.0; 3], [10.0, 0.0, 0.0], [30.0, 5.0, 0.0], [90.0, 0.0, 0.0]].map(|p| cube(&mut doc, p));
    let g = doc.group(&ids[1..3], None).unwrap();
    let t = doc.get_mut(&g).unwrap().transform_mut();
    t.q = crate::euler_deg_to_quat([0.0, 0.0, 30.0]);
    t.p = [7.0, 1.0 / 3.0, 2.0];
    (doc, g, ids)
}

fn world(doc: &Doc, id: &str) -> DMat4 {
    doc.world_of(id).unwrap()
}

#[test]
fn opening_and_closing_changes_nothing() {
    let (mut doc, g, ids) = sample();
    let (before, json) = (doc.nodes.clone(), doc.to_project_json().unwrap());
    let at = world(&doc, &ids[1]);
    doc.open_group(&g).unwrap();
    assert!(doc.get(&ids[1]).is_some(), "裡面的物件變成可以直接選");
    assert!(world(&doc, &ids[1]).abs_diff_eq(at, 1e-9), "畫面上沒有移動");
    assert!(doc.in_open_group(&ids[1]) && !doc.in_open_group(&ids[0]));
    assert_eq!(doc.to_project_json().unwrap(), json, "編輯到一半存檔也是原來的樹");
    assert_eq!(doc.to_data().nodes, before);
    assert_eq!(doc.close_group(), Some(g));
    assert_eq!(doc.nodes, before);
}

#[test]
fn changes_stay_inside_the_group() {
    let (mut doc, g, ids) = sample();
    doc.open_group(&g).unwrap();
    doc.get_mut(&ids[2]).unwrap().transform_mut().p[2] = 50.0;
    let new = cube(&mut doc, [1.0, 2.0, 3.0]);
    let (moved, added) = (world(&doc, &ids[2]), world(&doc, &new));
    doc.close_groups();
    assert!(world(&doc, &ids[2]).abs_diff_eq(moved, 1e-9));
    assert!(world(&doc, &new).abs_diff_eq(added, 1e-9));
    let SceneNode::Group(group) = doc.get(&g).unwrap() else { panic!() };
    assert_eq!(group.children.iter().map(|n| n.id()).collect::<Vec<_>>(), [&ids[1], &ids[2], &new]);
    let tops: Vec<_> = doc.nodes.iter().map(|n| n.id()).collect();
    assert_eq!(tops, [&ids[0], &g, &ids[3]], "群組留在原來的順序");
}

#[test]
fn groups_open_one_inside_another() {
    let (mut doc, inner, ids) = sample();
    let outer = doc.group(&[ids[0].clone(), inner.clone()], None).unwrap();
    let before = doc.nodes.clone();
    assert!(doc.open_group(&inner).is_err(), "要先打開外層");
    doc.open_group(&outer).unwrap();
    doc.open_group(&inner).unwrap();
    assert_eq!(doc.open_path().iter().map(|p| &p.0).collect::<Vec<_>>(), [&outer, &inner]);
    assert!(!doc.in_open_group(&ids[0]) && doc.in_open_group(&ids[1]));
    assert_eq!(doc.to_data().nodes, before);
    assert_eq!(doc.close_group(), Some(inner));
    assert!(doc.in_open_group(&ids[0]), "回到外層");
    doc.close_groups();
    assert_eq!(doc.nodes, before);
}

#[test]
fn emptying_a_group_removes_it() {
    let (mut doc, g, ids) = sample();
    doc.open_group(&g).unwrap();
    doc.remove(&ids[1..3]);
    assert_eq!(doc.close_group(), None);
    assert_eq!(doc.nodes.len(), 2);
    assert!(!doc.group_open());
}

#[test]
fn a_stretched_group_keeps_what_you_see() {
    let (mut doc, g, ids) = sample();
    doc.get_mut(&g).unwrap().transform_mut().s = [2.0, 1.0, 1.0];
    let before = doc.nodes.clone();
    doc.open_group(&g).unwrap();
    assert_eq!(doc.to_data().nodes, before);
    // 在拉長的群組裡轉動：不能變斜
    doc.get_mut(&ids[1]).unwrap().transform_mut().q = crate::euler_deg_to_quat([0.0, 0.0, 75.0]);
    let seen = [world(&doc, &ids[1]), world(&doc, &ids[2])];
    doc.close_groups();
    for (id, at) in ids[1..3].iter().zip(seen) {
        assert!(world(&doc, id).abs_diff_eq(at, 1e-9));
    }
}

#[test]
fn some_groups_cannot_be_opened() {
    let (mut doc, g, ids) = sample();
    assert!(doc.open_group(&ids[0]).is_err() && doc.open_group("gone").is_err());
    doc.set_locked(std::slice::from_ref(&g), true).unwrap();
    assert!(doc.open_group(&g).unwrap_err().contains("鎖定"));
    doc.set_locked(std::slice::from_ref(&g), false).unwrap();
    // 先轉再拉長：裡面的物件已經是斜的
    let SceneNode::Group(group) = doc.get_mut(&g).unwrap() else { panic!() };
    group.t.s = [2.0, 1.0, 1.0];
    group.children[0].transform_mut().q = crate::euler_deg_to_quat([0.0, 0.0, 45.0]);
    assert!(doc.open_group(&g).is_err());
    assert!(doc.get(&g).is_some() && !doc.group_open());
}
