//! 場景分頁列的整套操作：真正的按鈕，走每幀流程。

use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;

fn harness() -> Harness<'static, App> {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    h.state_mut().scenes_toggle();
    steps(&mut h);
    h
}

fn steps(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    steps(h);
}

fn add_box(h: &mut Harness<'static, App>) -> String {
    let app = h.state_mut();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    app.selection()[0].clone()
}

fn names(h: &Harness<'static, App>) -> Vec<String> {
    let app = h.state();
    app.session.scenes().list().iter().map(|s| scene_name(&app.i18n, s).to_owned()).collect()
}

#[test]
fn the_bar_opens_from_the_interact_menu_and_shows_by_itself_for_several_scenes() {
    let mut app = App::new();
    let ctx = egui::Context::default();
    let press = |app: &mut App| {
        app.run_act(crate::chrome::Act::InteractScenes, egui::Rect::NOTHING, &ctx);
    };
    assert!(!app.scenes_shown());
    press(&mut app);
    assert!(app.scenes_shown());
    press(&mut app);
    assert!(!app.scenes_shown());
    app.scenes_reset();
    app.exec(Command::AddScene { name: None, copy_of: None, share: false });
    assert!(app.scenes_shown());
    press(&mut app);
    assert!(!app.scenes_shown());
}

#[test]
fn tabs_add_switch_duplicate_and_delete() {
    let mut h = harness();
    add_box(&mut h);
    press(&mut h, "＋ 新場景");
    assert_eq!(names(&h), ["場景 1", "場景 2"]);
    assert!(h.state().doc().nodes.is_empty());
    press(&mut h, "★ 場景 1");
    assert_eq!(h.state().doc().nodes.len(), 1);
    press(&mut h, "⋯");
    press(&mut h, "複製場景（各自獨立）");
    assert_eq!(names(&h), ["場景 1", "場景 1 複本", "場景 2"]);
    assert_eq!(h.state().doc().nodes.len(), 1);
    press(&mut h, "⋯");
    press(&mut h, "設為開場");
    press(&mut h, "⋯");
    press(&mut h, "往後移");
    assert_eq!(names(&h), ["場景 1", "場景 2", "場景 1 複本"]);
    press(&mut h, "⋯");
    press(&mut h, "刪除場景");
    assert_eq!(names(&h), ["場景 1", "場景 2"]);
    h.state_mut().exec(Command::Undo);
    steps(&mut h);
    assert_eq!(names(&h).len(), 3);
    assert!(h.query_by_label("★ 場景 1 複本").is_some());
}

#[test]
fn a_tab_can_be_renamed_in_place() {
    let mut h = harness();
    press(&mut h, "⋯");
    press(&mut h, "改名");
    let (_, text) = h.state_mut().scenes.rename.as_mut().unwrap();
    *text = "客廳".into();
    h.key_press(egui::Key::Enter);
    steps(&mut h);
    assert_eq!(names(&h), ["客廳"]);
    assert!(h.state().scenes.rename.is_none());
    // 沒改內容就按 Enter，不留復原步驟
    let undo = h.state().session.history.undo_len();
    press(&mut h, "⋯");
    press(&mut h, "改名");
    h.key_press(egui::Key::Enter);
    steps(&mut h);
    assert_eq!(h.state().session.history.undo_len(), undo);
}

#[test]
fn switching_drops_what_pointed_at_the_old_scene_and_restores_the_view() {
    let mut h = harness();
    let id = add_box(&mut h);
    let app = h.state_mut();
    app.anim.clip = Some("clip_1".into());
    app.sub_sel = Some(crate::SubSelection::Vertex { solid_id: id.clone(), top_id: id, point: glam::Vec3::ZERO });
    app.camera.target.x = 77.0;
    app.pending_fit = false;
    app.exec(Command::AddScene { name: None, copy_of: None, share: false });
    assert!(app.anim.clip.is_none() && app.sub_sel.is_none() && app.selection().is_empty());
    assert_ne!(app.camera.target.x, 77.0);
    app.exec(Command::SwitchScene { id: doc::MAIN_SCENE.into() });
    assert_eq!(app.camera.target.x, 77.0);
    // 開新檔後不留上一個檔案的視角
    app.scenes_reset();
    assert!(app.scenes.views.is_empty());
}

#[test]
fn tabs_are_greyed_out_while_a_tool_is_running() {
    let mut h = harness();
    add_box(&mut h);
    press(&mut h, "＋ 新場景");
    assert!(h.state().scene_blocked().is_none());
    h.state_mut().pending_verify = Some((1, Command::Undo));
    steps(&mut h);
    assert_eq!(h.state().scene_blocked(), Some("err.scene.calculating"));
    press(&mut h, "★ 場景 1");
    assert!(h.state().doc().nodes.is_empty());
}

#[test]
fn export_dialogs_say_which_scene_goes_out() {
    let mut app = App::new();
    assert_eq!(export_scene_note(&app.i18n, &app.session.doc), None);
    app.exec(Command::AddScene { name: Some("廚房".into()), copy_of: None, share: false });
    assert!(export_scene_note(&app.i18n, &app.session.doc).unwrap().contains("廚房"));
}

#[test]
fn the_properties_panel_puts_an_object_into_other_scenes() {
    let mut h = harness();
    let id = add_box(&mut h);
    press(&mut h, "＋ 新場景");
    press(&mut h, "★ 場景 1");
    let app = h.state_mut();
    let kitchen = app.session.scenes().list()[1].id.clone();
    app.exec(Command::RenameScene { id: kitchen.clone(), name: "廚房".into() });
    app.session.selection = vec![id.clone()];
    app.dock_select(crate::dock::DockTab::Props);
    steps(&mut h);
    let boxes = |h: &Harness<'static, App>| h.state().doc().scene_views().map(|v| v.nodes.len()).collect::<Vec<_>>();
    let check = |h: &mut Harness<'static, App>| {
        h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "廚房").click();
        steps(h);
    };
    check(&mut h);
    assert_eq!(boxes(&h), [1, 1]);
    assert!(h.state().scene_shared(&id));
    check(&mut h);
    assert_eq!(boxes(&h), [1, 0]);
    check(&mut h);
    h.get_by_label("在這個場景改成獨立").scroll_to_me();
    steps(&mut h);
    h.get_by_label("在這個場景改成獨立").click();
    steps(&mut h);
    assert_eq!((boxes(&h), h.state().scene_shared(&id)), (vec![1, 1], false));
}

#[test]
fn duplicating_with_shared_models_marks_them_in_the_tree() {
    let mut h = harness();
    let id = add_box(&mut h);
    press(&mut h, "⋯");
    press(&mut h, "複製場景（共用模型）");
    let app = h.state_mut();
    app.scenes_mark_shared();
    assert!(app.scene_shared(&id));
    app.exec(Command::Rename { id, name: "桌子".into() });
    assert!(app.doc().scene_views().all(|v| v.nodes[0].name() == "桌子"));
}
