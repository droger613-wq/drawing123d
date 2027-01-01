use super::StoreyEdit as E;
use crate::{Command, Session};
use geom::build::{Build, Opening, OpeningKind, Wall, WallAlign};
use geom::{PrimKind, Transform};

fn cube(s: &mut Session) -> String {
    s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() }).unwrap();
    s.selection[0].clone()
}

fn run(s: &mut Session, e: E) {
    s.execute(Command::Storey(e)).unwrap();
}

fn add(s: &mut Session, below: bool) -> String {
    run(s, E::Add { name: None, h: 3000.0, below });
    s.doc.storeys().active().unwrap().id.clone()
}

fn storey_of(s: &Session, id: &str) -> Option<String> {
    s.doc.get(id).unwrap().mark().storey.clone()
}

fn z(s: &Session, id: &str) -> f64 {
    s.doc.get(id).unwrap().transform().p[2]
}

fn wall(s: &mut Session, z: f64) -> String {
    let path = vec![[0.0, 0.0], [6000.0, 0.0]];
    let wall = Wall { path, closed: false, t: 150.0, h: 3000.0, align: WallAlign::Center, cuts: Vec::new() };
    let t = Transform { p: [0.0, 0.0, z], ..Default::default() };
    s.execute(Command::AddBuild { build: Box::new(Build::Wall(wall)), t }).unwrap();
    s.selection[0].clone()
}

#[test]
fn new_objects_join_the_storey_being_drawn() {
    let mut s = Session::default();
    let a = cube(&mut s);
    let first = add(&mut s, false);
    assert_eq!(storey_of(&s, &a), Some(first.clone()), "第一層收下現有的物件");
    let second = add(&mut s, false);
    assert_eq!(s.doc.storeys().work_z(), 3000.0);
    let b = cube(&mut s);
    assert_eq!(storey_of(&s, &b), Some(second.clone()));

    // 群組、解散群組沿用原本的樓層，不是正在畫的樓層
    run(&mut s, E::Activate { id: Some(second.clone()) });
    let c = a.clone();
    s.execute(Command::Duplicate { ids: vec![a.clone()] }).unwrap();
    let copy = s.selection[0].clone();
    s.execute(Command::Group { ids: vec![c, copy] }).unwrap();
    let group = s.selection[0].clone();
    assert_eq!(storey_of(&s, &group), Some(first.clone()));
    s.execute(Command::Ungroup { id: group }).unwrap();
    assert_eq!(storey_of(&s, &a), Some(first));

    run(&mut s, E::Activate { id: None });
    let d = cube(&mut s);
    assert_eq!(storey_of(&s, &d), None);
}

#[test]
fn hiding_a_storey_hides_its_objects_and_undo_brings_them_back() {
    let mut s = Session::default();
    let a = cube(&mut s);
    let first = add(&mut s, false);
    let second = add(&mut s, false);
    let b = cube(&mut s);
    run(&mut s, E::Only { id: Some(first.clone()) });
    let shown = |s: &Session, id: &str| !s.doc.get(id).unwrap().hidden();
    assert!(shown(&s, &a) && !shown(&s, &b));
    assert!(s.selection.is_empty(), "看不到的物件不留在選取裡");
    run(&mut s, E::Hide { id: first.clone(), hidden: true });
    assert!(s.doc.storeys().active().is_none(), "關掉的樓層不能繼續畫");
    s.execute(Command::Undo).unwrap();
    assert!(shown(&s, &a));
    run(&mut s, E::Activate { id: Some(second) });
    assert!(shown(&s, &b), "切過去就會打開");
    run(&mut s, E::Hide { id: first, hidden: true });
    s.execute(Command::ShowAll).unwrap();
    assert!(shown(&s, &a) && shown(&s, &b));
}

#[test]
fn a_taller_storey_lifts_the_ones_above_with_their_doors() {
    let mut s = Session::default();
    let first = add(&mut s, false);
    let low = wall(&mut s, 0.0);
    let second = add(&mut s, false);
    let high = wall(&mut s, 3000.0);
    run(&mut s, E::Activate { id: Some(first.clone()) });
    s.execute(Command::AddOpening { wall: high.clone(), opening: Opening::new(OpeningKind::Door, 150.0) }).unwrap();
    let door = s.selection[0].clone();
    assert_eq!(storey_of(&s, &door), Some(second.clone()), "門窗跟牆同一層");

    run(&mut s, E::Height { id: first.clone(), h: 3600.0 });
    assert_eq!((z(&s, &high), z(&s, &door)), (3600.0, 3600.0));
    let Some(Build::Wall(w)) = s.doc.live_build(&low) else { panic!("牆還在") };
    assert_eq!(w.h, 3600.0, "和樓高一樣高的牆跟著變高");
    let Some(Build::Wall(w)) = s.doc.live_build(&high) else { panic!("牆還在") };
    assert_eq!((w.h, w.cuts.len()), (3000.0, 1));

    // 有鎖住的物件要移動就不做
    s.execute(Command::SetLocked { ids: vec![high.clone()], locked: true }).unwrap();
    assert!(s.execute(Command::Storey(E::Height { id: first.clone(), h: 4000.0 })).is_err());
    assert_eq!(z(&s, &high), 3600.0);
    run(&mut s, E::Hide { id: first, hidden: true });
}

#[test]
fn copying_a_storey_slides_the_rest_up() {
    let mut s = Session::default();
    let first = add(&mut s, false);
    let low = wall(&mut s, 0.0);
    s.execute(Command::AddOpening { wall: low.clone(), opening: Opening::new(OpeningKind::Window, 150.0) }).unwrap();
    add(&mut s, false);
    let high = wall(&mut s, 3000.0);
    run(&mut s, E::Copy { id: first.clone() });
    let names: Vec<_> = s.doc.storeys().list().iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["1F", "2F", "3F"]);
    assert_eq!(z(&s, &high), 6000.0);
    assert_eq!(s.selection.len(), 2, "牆和窗都複製");
    let middle = s.doc.storeys().active().unwrap().id.clone();
    let copies = s.doc.on_storey(&middle);
    assert_eq!(copies.len(), 2);
    let host = copies.iter().find_map(|id| s.doc.opening(id)).unwrap().host.clone().unwrap();
    assert!(copies.contains(&host), "複製的窗掛在複製的牆上");
    assert_eq!(z(&s, &host), 3000.0);
    assert!(s.doc.get(&low).is_some() && s.doc.on_storey(&first).len() == 2);
}

#[test]
fn groups_in_progress_are_finished_first() {
    let mut s = Session::default();
    let (a, b) = (cube(&mut s), cube(&mut s));
    add(&mut s, false);
    s.execute(Command::Group { ids: vec![a, b] }).unwrap();
    let group = s.selection[0].clone();
    s.execute(Command::OpenGroup { id: group.clone() }).unwrap();
    let inside = cube(&mut s);
    assert_eq!(storey_of(&s, &inside), None, "群組裡的物件跟著群組");
    let second = add(&mut s, false);
    assert!(!s.doc.group_open());
    run(&mut s, E::Assign { ids: vec![group.clone()], id: Some(second.clone()) });
    assert_eq!(storey_of(&s, &group), Some(second));
}
