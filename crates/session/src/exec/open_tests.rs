use super::*;
use doc::Doc;
use geom::{PrimKind, Transform};

/// 一個群組（兩個方塊）和外面的一個方塊。
fn sample() -> (Session, String, [String; 3]) {
    let mut s = Session::default();
    let ids = [0.0, 30.0, 90.0].map(|x| {
        let t = Transform { p: [x, 0.0, 0.0], ..Transform::default() };
        s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t }).unwrap();
        s.selection[0].clone()
    });
    s.execute(Command::Group { ids: ids[..2].to_vec() }).unwrap();
    let g = s.selection[0].clone();
    (s, g, ids)
}

fn open(s: &mut Session, id: &str) {
    s.execute(Command::OpenGroup { id: id.to_owned() }).unwrap();
}

fn x(s: &Session, id: &str) -> f64 {
    s.doc.world_of(id).unwrap().w_axis.x
}

#[test]
fn editing_inside_a_group_undoes_and_stays_open() {
    let (mut s, g, ids) = sample();
    let steps = s.history.can_undo();
    s.dirty = false;
    open(&mut s, &g);
    assert!(steps && !s.dirty && s.selection.is_empty(), "進出群組不算修改");
    s.execute(Command::Translate { ids: vec![ids[0].clone()], delta: [5.0, 0.0, 0.0] }).unwrap();
    assert!((x(&s, &ids[0]) - 5.0).abs() < 1e-9);
    s.execute(Command::Undo).unwrap();
    assert!(x(&s, &ids[0]).abs() < 1e-9);
    assert!(s.doc.group_open() && s.doc.get(&ids[0]).is_some(), "復原後還在群組裡");
    s.execute(Command::Redo).unwrap();
    s.execute(Command::CloseGroup { all: false }).unwrap();
    assert_eq!(s.selection, [g.clone()]);
    assert!((x(&s, &ids[0]) - 5.0).abs() < 1e-9);
    assert_eq!(s.doc.nodes.len(), 2);
    assert!(s.execute(Command::CloseGroup { all: true }).is_err());
}

#[test]
fn undoing_the_group_itself_leaves_it() {
    let (mut s, g, ids) = sample();
    open(&mut s, &g);
    s.execute(Command::Undo).unwrap();
    assert!(!s.doc.group_open());
    assert_eq!(s.doc.nodes.iter().map(|n| n.id()).collect::<Vec<_>>(), ids.each_ref());
}

#[test]
fn new_objects_land_in_the_group_and_the_file_is_whole() {
    let (mut s, g, _) = sample();
    open(&mut s, &g);
    s.execute(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Transform::default() }).unwrap();
    let new = s.selection[0].clone();
    let mut file = Doc::default();
    file.load_data(Doc::parse_project_json(&s.doc.to_project_json().unwrap()).unwrap());
    assert!(file.get(&new).is_none() && file.find(&new).is_some(), "存檔時新物件在群組裡");
    assert_eq!(file.nodes.len(), 2);
}

#[test]
fn whole_scene_commands_close_the_group_first() {
    let (mut s, g, _) = sample();
    open(&mut s, &g);
    s.execute(Command::AddScene { name: None, copy_of: None, share: false }).unwrap();
    assert!(!s.doc.group_open());
    let (mut s, g, ids) = sample();
    open(&mut s, &g);
    s.execute(Command::SetLocked { ids: vec![ids[0].clone()], locked: true }).unwrap();
    assert!(s.doc.group_open() && s.doc.is_locked(&ids[0]));
    let moved = s.execute(Command::Translate { ids: vec![ids[0].clone()], delta: [1.0, 0.0, 0.0] });
    assert!(moved.unwrap_err().contains("鎖定"));
}
