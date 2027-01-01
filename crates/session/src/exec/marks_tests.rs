use crate::{Command, Session};
use geom::{PrimKind, Transform};

fn cube(s: &mut Session) -> String {
    s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() }).unwrap();
    s.selection[0].clone()
}

fn moved(id: &str) -> Command {
    Command::Translate { ids: vec![id.to_owned()], delta: [5.0, 0.0, 0.0] }
}

#[test]
fn locked_objects_refuse_every_kind_of_change() {
    let mut s = Session::default();
    let (a, b) = (cube(&mut s), cube(&mut s));
    s.execute(Command::SetLocked { ids: vec![a.clone()], locked: true }).unwrap();
    let steps = s.history.undo_len();
    for cmd in [
        moved(&a),
        Command::Delete { ids: vec![b.clone(), a.clone()] },
        Command::SetColor { ids: vec![a.clone()], color: "#ff0000".into() },
        Command::Rename { id: a.clone(), name: "牆".into() },
    ] {
        let e = s.execute(cmd).unwrap_err();
        assert!(e.contains("已鎖定"), "{e}");
    }
    assert!(s.refuse_locked(&[b.clone(), a.clone()]).is_err());
    assert_eq!(s.history.undo_len(), steps, "被擋下的指令不留復原步驟");
    assert!(s.doc.get(&b).is_some());

    // 沒鎖的照常；顯示、群組不算修改
    s.execute(moved(&b)).unwrap();
    s.execute(Command::SetHidden { ids: vec![a.clone()], hidden: true }).unwrap();
    s.execute(Command::ShowAll).unwrap();
    s.execute(Command::Group { ids: vec![a.clone(), b.clone()] }).unwrap();
    let group = s.selection[0].clone();
    assert!(s.execute(moved(&group)).is_err(), "裡面有鎖住的物件，整組也不能動");
    s.execute(Command::Ungroup { id: group }).unwrap();

    s.execute(Command::SetLocked { ids: vec![a.clone()], locked: false }).unwrap();
    s.execute(moved(&a)).unwrap();
}

#[test]
fn copies_of_a_locked_object_are_free() {
    let mut s = Session::default();
    let a = cube(&mut s);
    s.execute(Command::SetLocked { ids: vec![a.clone()], locked: true }).unwrap();
    s.execute(Command::Duplicate { ids: vec![a] }).unwrap();
    let copy = s.selection[0].clone();
    s.execute(moved(&copy)).unwrap();
}

#[test]
fn tags_undo_as_one_step_and_drop_the_selection() {
    let mut s = Session::default();
    let a = cube(&mut s);
    s.execute(Command::AddTag { name: "牆".into(), ids: vec![a.clone()] }).unwrap();
    let tag = s.doc.tags[0].id.clone();
    assert_eq!(s.doc.get(&a).unwrap().mark().tag.as_ref(), Some(&tag));
    s.execute(Command::SetTagHidden { id: tag.clone(), hidden: true }).unwrap();
    assert!(s.selection.is_empty() && s.doc.flatten(false).is_empty());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.flatten(false).len(), 1);
    s.execute(Command::Redo).unwrap();
    assert!(s.doc.flatten(false).is_empty());
    s.execute(Command::DeleteTag { id: tag }).unwrap();
    assert!(s.doc.get(&a).is_some() && s.doc.tags.is_empty());
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.tags.is_empty() && s.doc.get(&a).unwrap().mark().tag.is_none());
}
