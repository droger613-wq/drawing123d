use super::*;
use geom::build::{Roof, RoofKind, Stairs};
use geom::{Geom, Transform};

fn wall(path: &[[f64; 2]], closed: bool) -> Wall {
    Wall { path: path.to_vec(), closed, t: 200.0, h: 3000.0, align: Default::default(), cuts: Vec::new() }
}

fn at(x: f64, y: f64) -> Transform {
    Transform { p: [x, y, 0.0], ..Default::default() }
}

/// 一間 4×3 公尺的房間，第一段牆上有一扇窗。
fn room() -> (Doc, String, String) {
    let mut doc = Doc::default();
    let path = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]];
    let w = doc.add_build(Build::Wall(wall(&path, true)), at(500.0, 0.0)).unwrap();
    let mut id = String::new();
    edit(&mut doc, |doc| {
        let spot = Spot { seg: 0, along: 2000.0, sill: 900.0 };
        id = doc.add_opening(&w, Opening { spot, ..Opening::new(OpeningKind::Window, 1.0) }).unwrap();
    });
    (doc, w, id)
}

fn edit(doc: &mut Doc, change: impl FnOnce(&mut Doc)) {
    let before = doc.build_frames();
    change(doc);
    doc.settle_openings(&before);
}

fn copy(doc: &mut Doc, ids: &[String], by: [f64; 3]) -> Vec<String> {
    let clip = doc.copy_nodes(ids);
    doc.paste(&clip, by)
}

fn cuts(doc: &Doc, wall: &str) -> Vec<Cut> {
    match doc.live_build(wall) {
        Some(Build::Wall(w)) => w.cuts.clone(),
        other => panic!("{other:?}"),
    }
}

fn spots(doc: &Doc, wall: &str) -> Vec<(usize, f64, f64)> {
    cuts(doc, wall).iter().map(|c| (c.spot.seg, c.spot.along.round(), c.spot.sill.round())).collect()
}

fn origin(doc: &Doc, id: &str) -> [f64; 3] {
    doc.world_of(id).unwrap().w_axis.truncate().to_array().map(f64::round)
}

#[test]
fn a_window_cuts_its_wall_and_the_hole_follows_it() {
    let (mut doc, w, id) = room();
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0)]);
    assert_eq!(doc.opening(&id).unwrap().depth, 200.0, "框的深度跟牆一樣");
    edit(&mut doc, |d| d.translate(&[id.clone()], [300.0, 40.0, 100.0]));
    assert_eq!(spots(&doc, &w), [(0, 2300.0, 1000.0)]);
    assert_eq!(origin(&doc, &id), [2800.0, 0.0, 1000.0], "偏離牆面的推回牆裡");
    // 搬到對面的牆：方向反過來的牆，門窗的裡外不變
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, 3000.0, 0.0]));
    assert_eq!(spots(&doc, &w), [(2, 1700.0, 1000.0)]);
    assert!(doc.opening(&id).unwrap().turn);
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, 2000.0, 0.0]));
    assert!(spots(&doc, &w).is_empty() && doc.opening(&id).unwrap().host.is_none(), "離開牆就沒有洞");
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, -2000.0, 0.0]));
    assert_eq!(spots(&doc, &w).len(), 1, "放回來又開洞");
    edit(&mut doc, |d| d.remove(&[id.clone()]));
    assert!(spots(&doc, &w).is_empty(), "刪掉就補起來");
}

#[test]
fn windows_follow_a_moved_or_resized_wall() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.rotate(&[w.clone()], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2, [0.0; 3]));
    assert_eq!(origin(&doc, &id), [0.0, 2500.0, 900.0]);
    let Some(Build::Wall(mut new)) = doc.live_build(&w).cloned() else { panic!() };
    (new.t, new.cuts) = (300.0, Vec::new());
    new.set_length(0, 2000.0).unwrap();
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(new.clone())).unwrap());
    assert_eq!(spots(&doc, &w), [(0, 1400.0, 900.0)], "變短了就往回推");
    assert_eq!(doc.opening(&id).unwrap().depth, 300.0);
    new.set_length(0, 1000.0).unwrap();
    new.set_length(1, 1000.0).unwrap();
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(new)).unwrap());
    assert!(spots(&doc, &w).is_empty(), "放不下就不開洞");
    assert!(doc.find(&id).is_some(), "窗還在");
}

#[test]
fn copies_get_their_own_holes() {
    let (mut doc, w, id) = room();
    let mut made = Vec::new();
    edit(&mut doc, |d| made = copy(d, &[w.clone(), id.clone()], [9000.0, 0.0, 0.0]));
    let walls: Vec<&String> = made.iter().filter(|m| doc.live_build(m).is_some()).collect();
    assert_eq!((walls.len(), spots(&doc, walls[0])), (1, vec![(0, 2000.0, 900.0)]));
    assert_eq!(spots(&doc, &w).len(), 1, "原來的牆照舊");
    edit(&mut doc, |d| made = copy(d, &[w.clone()], [0.0, 9000.0, 0.0]));
    assert!(spots(&doc, &made[0]).is_empty(), "只複製牆就沒有洞");
    edit(&mut doc, |d| made = copy(d, &[id.clone()], [-1300.0, 0.0, 0.0]));
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0), (0, 700.0, 900.0)]);
}

#[test]
fn scaling_a_window_changes_its_size() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.find_mut(&id).unwrap().transform_mut().s = [1.5, 1.0, 0.5]);
    let c = &cuts(&doc, &w)[0];
    assert_eq!((c.w.round(), c.h.round()), (1800.0, 600.0));
    assert_eq!(doc.find(&id).unwrap().transform().s, [1.0; 3]);
}

#[test]
fn changing_a_door_keeps_its_parts_painted() {
    let (mut doc, w, _) = room();
    let spot = Spot { seg: 1, along: 1500.0, sill: 0.0 };
    let door = doc.add_opening(&w, Opening { spot, ..Opening::new(OpeningKind::Door, 1.0) }).unwrap();
    let leaf = |d: &Doc| match d.find(&door) {
        Some(SceneNode::Group(g)) => g.children[1].clone(),
        other => panic!("{other:?}"),
    };
    let id = leaf(&doc).id().to_owned();
    let Some(SceneNode::Solid(s)) = doc.find_mut(&id) else { panic!() };
    s.color = "#123456".into();
    let o = Opening { w: 800.0, flip: true, ..doc.opening(&door).unwrap().clone() };
    edit(&mut doc, |d| d.set_opening(&door, o.clone()).unwrap());
    let SceneNode::Solid(s) = leaf(&doc) else { panic!() };
    assert_eq!((s.id, s.color.as_str()), (id, "#123456"));
    assert!(cuts(&doc, &w).iter().any(|c| c.w == 800.0));
    assert!(doc.set_opening(&door, Opening { w: 9000.0, ..o }).is_err());
}

#[test]
fn a_wall_changed_by_other_tools_is_left_alone() {
    let (mut doc, w, id) = room();
    let Some(SceneNode::Solid(s)) = doc.find_mut(&w) else { panic!() };
    let changed = Geom::Fillet { native_ids: false, base: Box::new(s.geom.clone()), edges: vec![1], r: 5.0 };
    s.geom = changed.clone();
    edit(&mut doc, |d| d.translate(&[id.clone()], [300.0, 0.0, 0.0]));
    let Some(SceneNode::Solid(s)) = doc.find(&w) else { panic!() };
    assert_eq!(s.geom, changed);
    assert!(doc.live_build(&w).is_none() && doc.set_build(&w, Build::Wall(wall(&[[0.0, 0.0], [9.0, 0.0]], false))).is_err());
}

#[test]
fn a_door_opened_for_editing_keeps_its_hole() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.open_group(&id).unwrap());
    assert_eq!(spots(&doc, &w).len(), 1);
    edit(&mut doc, |d| drop(d.close_group()));
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0)]);
}

#[test]
fn walls_and_windows_survive_saving() {
    let (doc, w, id) = room();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":21"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!((spots(&back, &w), back.opening(&id)), (spots(&doc, &w), doc.opening(&id)));
}

#[test]
fn every_building_element_survives_saving() {
    let mut doc = Doc::default();
    let roofs = [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed].map(|kind| Build::Roof(Roof { kind, ..Roof::new(6000.0, 4000.0) }));
    let others = [Build::Wall(wall(&[[0.0, 0.0], [4000.0, 0.0]], false)), Build::Stairs(Stairs::new(3000.0))];
    let made: Vec<_> = roofs.into_iter().chain(others).map(|b| (doc.add_build(b.clone(), at(0.0, 0.0)).unwrap(), b)).collect();
    let json = doc.to_project_json().unwrap();
    // 早期開發版存出來的屋頂（兩個 "kind"）也要打得開
    let old = json.replace(r#""kind":"roof","form":"#, r#""kind":"roof","kind":"#);
    assert_ne!(old, json);
    for text in [json, old] {
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&text).unwrap());
        for (id, build) in &made {
            assert_eq!(back.live_build(id).as_ref(), Some(build));
        }
    }
}

#[test]
fn components_create_numbered_groups_and_survive_saving() {
    let mut doc = Doc::default();
    let s1 = doc.add_component("sofa_3", at(100.0, 200.0), None).unwrap();
    let s2 = doc.add_component("sofa_3", at(400.0, 200.0), None).unwrap();
    let s3 = doc.add_component("sofa_3", at(800.0, 200.0), Some("3-Seat Sofa")).unwrap();
    assert_eq!(doc.find(&s1).unwrap().name(), "三人沙發 1");
    assert_eq!(doc.find(&s2).unwrap().name(), "三人沙發 2");
    assert_eq!(doc.find(&s3).unwrap().name(), "3-Seat Sofa 1");
    let Some(SceneNode::Group(g)) = doc.find(&s1) else { panic!("應為群組") };
    assert!(!g.children.is_empty());
    assert!(g.children.iter().all(|c| matches!(c, SceneNode::Solid(_))));
    let child_count = g.children.len();
    assert!(doc.add_component("no_such_item", at(0.0, 0.0), None).is_err());
    assert!(doc.add_component("door_single", at(0.0, 0.0), None).is_err());

    let json = doc.to_project_json().unwrap();
    assert!(!json.contains("\"version\":21"), "一般家具群組不需升到 v21：{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let Some(SceneNode::Group(g_back)) = back.find(&s1) else { panic!("讀檔後應為群組") };
    assert_eq!(g_back.name, "三人沙發 1");
    assert_eq!(g_back.children.len(), child_count);
}
