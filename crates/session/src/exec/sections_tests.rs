use super::SectionEdit as E;
use crate::{Command, Session};

fn run(s: &mut Session, e: E) {
    s.execute(Command::Section(e)).unwrap();
}

#[test]
fn section_edits_are_single_undo_steps() {
    let mut s = Session::default();
    run(&mut s, E::Add { name: None, axis: 2, offset: 1200.0 });
    run(&mut s, E::Add { name: Some("正面".into()), axis: 1, offset: 0.0 });
    assert_eq!(s.doc.sections().len(), 2);
    let id = s.doc.sections()[0].id.clone();
    run(&mut s, E::Rename { id: id.clone(), name: "一樓平面".into() });
    run(&mut s, E::Update { id: id.clone(), axis: None, offset: Some(1500.0) });
    assert_eq!(s.doc.sections()[0].offset, 1500.0);
    run(&mut s, E::Delete { id });
    assert_eq!(s.doc.sections().len(), 1);

    // 每一步各退一次：刪除、更新、改名、兩次新增
    for want in [2, 2, 2, 1, 0] {
        s.execute(Command::Undo).unwrap();
        assert_eq!(s.doc.sections().len(), want);
    }
    assert!(!s.history.can_undo());
    s.execute(Command::Redo).unwrap();
    assert_eq!(s.doc.sections()[0].name, "剖面 1");

    // 失敗的編輯不進歷程、文件不變
    let before = s.history.undo_len();
    assert!(s.execute(Command::Section(E::Add { name: Some("剖面 1".into()), axis: 2, offset: 0.0 })).is_err());
    assert_eq!(s.history.undo_len(), before);
    assert_eq!(s.doc.sections().len(), 1);
}
