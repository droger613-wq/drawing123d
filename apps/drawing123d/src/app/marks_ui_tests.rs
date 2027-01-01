use super::*;
use geom::{PrimKind, Transform};

fn app_with_box() -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let id = app.selection()[0].clone();
    (app, id)
}

#[test]
fn a_locked_selection_has_no_handles_and_refuses_to_move() {
    let (mut app, id) = app_with_box();
    assert!(!app.selection_locked());
    app.exec(Command::SetLocked { ids: vec![id.clone()], locked: true });
    assert!(app.selection_locked());
    let rev = app.doc_rev;
    app.exec(Command::Translate { ids: vec![id.clone()], delta: [1.0, 0.0, 0.0] });
    assert_eq!(app.doc().get(&id).unwrap().transform().p, [0.0; 3]);
    assert_eq!(app.doc_rev, rev);
}

#[test]
fn the_tag_list_follows_the_document() {
    let (mut app, id) = app_with_box();
    app.exec(Command::AddTag { name: "牆".into(), ids: vec![id] });
    let mut edit = TagsEdit::default();
    edit.sync(&app.doc().tags);
    assert_eq!(edit.names, ["牆"]);
    edit.names[0] = "打到一半".into();
    edit.sync(&app.doc().tags);
    assert_eq!(edit.names, ["打到一半"], "文件沒變就不蓋掉正在打的字");
    assert_eq!(count_tagged(&app.doc().nodes, &app.doc().tags[0].id), 1);
    app.exec(Command::Undo);
    edit.sync(&app.doc().tags);
    assert!(edit.names.is_empty());
}

#[test]
fn both_panels_draw() {
    let (mut app, id) = app_with_box();
    app.exec(Command::AddTag { name: "牆".into(), ids: vec![id] });
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        app.tags_ui(ui);
        assert!(app.marks_ui(ui).is_none());
    });
    out.textures_delta.clear();
    assert_eq!(app.doc().tags.len(), 1);
}
