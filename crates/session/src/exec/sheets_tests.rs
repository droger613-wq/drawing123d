use super::SheetEdit as E;
use crate::{Command, SectionEdit, Session};
use doc::{Paper, SheetDim, SheetDir, SheetView, SheetViewKind};

fn run(s: &mut Session, e: E) -> String {
    s.execute(Command::Sheet(e)).unwrap()
}

fn section_view(section_id: &str, x: f64, y: f64) -> SheetView {
    SheetView::new(SheetViewKind::Section { section_id: section_id.into() }, [x, y], None)
}

fn elevation_view(x: f64, y: f64) -> SheetView {
    SheetView::new(SheetViewKind::Elevation { dir: SheetDir::Front }, [x, y], None)
}

#[test]
fn sheet_edits_are_single_undo_steps() {
    let mut s = Session::default();
    // 圖紙視圖引用存檔剖面，要先把剖面建起來
    s.execute(Command::Section(SectionEdit::Add { name: None, axis: 1, offset: 0.0 })).unwrap();
    let section_id = s.doc.sections()[0].id.clone();

    let msg = run(&mut s, E::Add {
        name: None,
        paper: Paper::A3,
        landscape: true,
        scale_den: 50.0,
        title: "一樓平面圖".into(),
        subtitle: String::new(),
        views: vec![section_view(&section_id, 20.0, 20.0)],
    });
    assert_eq!(msg, "已新增圖紙");
    assert_eq!(s.doc.sheets().len(), 1);
    assert_eq!(s.doc.sheets()[0].views.len(), 1);
    let id = s.doc.sheets()[0].id.clone();
    let name = s.doc.sheets()[0].name.clone();

    let msg = run(&mut s, E::Update {
        id: id.clone(),
        name: Some("建築圖".into()),
        paper: None,
        landscape: None,
        scale_den: Some(100.0),
        title: None,
        subtitle: None,
    });
    assert_eq!(msg, "已更新圖紙");
    assert_eq!(s.doc.sheets()[0].name, "建築圖");

    let msg = run(&mut s, E::AddView { id: id.clone(), view: elevation_view(220.0, 20.0) });
    assert_eq!(msg, "已更新圖紙");
    assert_eq!(s.doc.sheets()[0].views.len(), 2);
    let view_id = s.doc.sheets()[0].views[1].id.clone();

    let msg = run(&mut s, E::RemoveView { id: id.clone(), view_id });
    assert_eq!(msg, "已更新圖紙");
    assert_eq!(s.doc.sheets()[0].views.len(), 1);

    let msg = run(&mut s, E::Delete { id });
    assert_eq!(msg, "已刪除圖紙");
    assert_eq!(s.doc.sheets().len(), 0);

    // 每一步各退一次：刪除、移除視圖、加視圖、更新、新增（剖面那步還在）
    let undo = |s: &mut Session| s.execute(Command::Undo).unwrap();
    undo(&mut s);
    assert_eq!(s.doc.sheets().len(), 1);
    assert_eq!(s.doc.sheets()[0].views.len(), 1);
    undo(&mut s);
    assert_eq!(s.doc.sheets()[0].views.len(), 2);
    undo(&mut s);
    assert_eq!(s.doc.sheets()[0].views.len(), 1);
    undo(&mut s);
    assert_eq!(s.doc.sheets()[0].name, name);
    undo(&mut s);
    assert_eq!(s.doc.sheets().len(), 0);
    assert_eq!(s.doc.sections().len(), 1);

    // 失敗的編輯不進歷程、文件不變
    run(&mut s, E::Add {
        name: Some("建築圖".into()),
        paper: Paper::A3,
        landscape: true,
        scale_den: 50.0,
        title: String::new(),
        subtitle: String::new(),
        views: vec![],
    });
    let before = s.history.undo_len();
    assert!(s.execute(Command::Sheet(E::Add {
        name: Some("建築圖".into()),
        paper: Paper::A3,
        landscape: true,
        scale_den: 50.0,
        title: String::new(),
        subtitle: String::new(),
        views: vec![],
    })).is_err());
    assert_eq!(s.history.undo_len(), before);
    assert_eq!(s.doc.sheets().len(), 1);
}

#[test]
fn move_view_and_dims_are_single_undo_steps() {
    let mut s = Session::default();
    run(&mut s, E::Add {
        name: None, paper: Paper::A3, landscape: true, scale_den: 50.0,
        title: String::new(), subtitle: String::new(), views: vec![elevation_view(15.0, 15.0)],
    });
    let id = s.doc.sheets()[0].id.clone();
    let view_id = s.doc.sheets()[0].views[0].id.clone();
    run(&mut s, E::MoveView { id: id.clone(), view_id: view_id.clone(), pos: [60.0, 70.0] });
    assert_eq!(s.doc.sheets()[0].views[0].pos, [60.0, 70.0]);
    run(&mut s, E::AddDim { id: id.clone(), dim: SheetDim::new(view_id, [0.0, 0.0], [120.0, 0.0], 8.0) });
    assert_eq!(s.doc.sheets()[0].dims.len(), 1);
    let dim_id = s.doc.sheets()[0].dims[0].id.clone();
    run(&mut s, E::RemoveDim { id, dim_id });
    assert!(s.doc.sheets()[0].dims.is_empty());
    for _ in 0..3 { s.execute(Command::Undo).unwrap(); }
    assert_eq!(s.doc.sheets()[0].views[0].pos, [15.0, 15.0], "三步各退一次");
}
