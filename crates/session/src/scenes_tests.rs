use crate::{Command, Session};
use doc::MAIN_SCENE;
use geom::PrimKind;

fn add_box(s: &mut Session) {
    s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() }).unwrap();
}

fn add_scene(s: &mut Session, name: &str, copy_of: Option<&str>) -> String {
    let cmd = Command::AddScene { name: Some(name.into()), copy_of: copy_of.map(str::to_owned), share: false };
    s.execute(cmd).unwrap();
    s.doc.scenes().active().to_owned()
}

#[test]
fn each_scene_command_is_one_undo_step_and_switching_is_none() {
    let mut s = Session::default();
    add_box(&mut s);
    let steps = s.history.undo_len();
    let kitchen = add_scene(&mut s, "廚房", None);
    assert!(s.doc.nodes.is_empty() && s.selection.is_empty());
    s.execute(Command::RenameScene { id: kitchen.clone(), name: "餐廳".into() }).unwrap();
    s.execute(Command::MoveScene { id: kitchen.clone(), to: 0 }).unwrap();
    s.execute(Command::SetStartScene { id: MAIN_SCENE.into() }).unwrap();
    assert_eq!(s.history.undo_len(), steps + 4);
    // 沒有改變的不留復原步驟
    s.execute(Command::RenameScene { id: kitchen.clone(), name: "餐廳".into() }).unwrap();
    s.execute(Command::MoveScene { id: kitchen.clone(), to: 0 }).unwrap();
    s.execute(Command::SetStartScene { id: MAIN_SCENE.into() }).unwrap();
    s.dirty = false;
    s.execute(Command::SwitchScene { id: MAIN_SCENE.into() }).unwrap();
    assert_eq!((s.history.undo_len(), s.dirty, s.doc.nodes.len()), (steps + 4, false, 1));
    for _ in 0..4 {
        s.execute(Command::Undo).unwrap();
    }
    assert_eq!((s.doc.scenes().list().len(), s.doc.nodes.len()), (1, 1));
}

#[test]
fn deleting_a_scene_can_be_undone_with_its_objects() {
    let mut s = Session::default();
    let b = add_scene(&mut s, "b", None);
    add_box(&mut s);
    s.execute(Command::DeleteScene { id: b.clone() }).unwrap();
    assert_eq!(s.doc.scenes().active(), MAIN_SCENE);
    assert!(s.execute(Command::DeleteScene { id: MAIN_SCENE.into() }).is_err());
    s.execute(Command::Undo).unwrap();
    assert_eq!((s.doc.scenes().active(), s.doc.nodes.len()), (b.as_str(), 1));
}

#[test]
fn objects_can_be_copied_to_another_scene() {
    let mut s = Session::default();
    add_box(&mut s);
    let ids = s.selection.clone();
    s.execute(Command::Copy { ids: ids.clone() }).unwrap();
    add_scene(&mut s, "b", None);
    s.execute(Command::Paste).unwrap();
    assert_eq!(s.doc.nodes.len(), 1);
    assert_ne!(s.doc.nodes[0].id(), ids[0]);
}

#[test]
fn scenes_are_locked_while_editing_a_part_and_a_new_file_starts_over() {
    let mut s = Session::default();
    add_box(&mut s);
    let solid_id = s.doc.nodes[0].id().to_owned();
    add_scene(&mut s, "b", Some(MAIN_SCENE));
    let (data, hash) = ("STEP".to_owned(), "hash".to_owned());
    let (part_id, _) = s.doc.add_part_from_solid(&solid_id, "底座", data, hash, "底座".into()).unwrap();
    s.execute(Command::BeginPartEdit { part_id }).unwrap();
    assert!(s.execute(Command::SwitchScene { id: MAIN_SCENE.into() }).is_err());
    s.execute(Command::CancelPartEdit).unwrap();
    s.execute(Command::SwitchScene { id: MAIN_SCENE.into() }).unwrap();
    s.execute(Command::NewDoc).unwrap();
    assert_eq!(s.doc.scenes().list().len(), 1);
}

#[test]
fn shared_models_follow_commands_and_undo_as_one_step() {
    let mut s = Session::default();
    add_box(&mut s);
    let ids = s.selection.clone();
    let b = add_scene(&mut s, "b", None);
    s.execute(Command::SwitchScene { id: MAIN_SCENE.into() }).unwrap();
    let steps = s.history.undo_len();
    let place = |on| Command::SetInScene { ids: ids.clone(), scene: b.clone(), on };
    s.execute(place(true)).unwrap();
    s.execute(place(true)).unwrap();
    assert_eq!(s.history.undo_len(), steps + 1);
    s.execute(Command::Rename { id: ids[0].clone(), name: "桌子".into() }).unwrap();
    let there = |s: &Session| {
        let view = s.doc.scene_views().find(|v| v.id == b).unwrap();
        view.nodes.iter().map(|n| n.name().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(there(&s), ["桌子"]);
    s.execute(Command::Undo).unwrap();
    assert_eq!((there(&s), s.doc.nodes[0].name()), (vec!["方塊 1".to_owned()], "方塊 1"));
    s.execute(Command::Redo).unwrap();
    assert_eq!(there(&s), ["桌子"]);
    s.execute(Command::UnshareModels { ids: ids.clone() }).unwrap();
    s.execute(Command::Rename { id: ids[0].clone(), name: "椅子".into() }).unwrap();
    assert_eq!(there(&s), ["桌子"]);
    // 已經獨立了，移出不會動到那邊
    s.execute(place(false)).unwrap();
    assert_eq!(there(&s), ["桌子"]);
}
