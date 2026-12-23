//! 介面模式切換的規則。一律呼叫 `apply_profile`（不寫設定檔），
//! 跑測試才不會動到這台電腦使用者自己的偏好。

use super::*;
use crate::app::settings::{parse_setting, upsert_setting};
use crate::feature_ctrl::{FeatureKind, FeatureSession};
use crate::input::Armed;
use egui_kittest::{Harness, kittest::Queryable};
use geom::{PrimKind, Transform};
use session::Command;

fn app_with_box() -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let id = app.selection().first().cloned().expect("放置後應自動選取");
    (app, id)
}

#[test]
fn blank_document_takes_the_unit_of_the_new_mode() {
    let mut app = App::new();
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    assert_eq!((app.profile, app.unit()), (UiProfile::Architectural, LengthUnit::M));
    assert!(!app.dirty() && !app.can_undo());
    app.apply_profile(UiProfile::Industrial, LengthUnit::Mm);
    assert_eq!(app.unit(), LengthUnit::Mm);
}

#[test]
fn document_with_content_keeps_its_unit_and_saved_state() {
    let (mut app, _) = app_with_box();
    app.session.dirty = false;
    let steps = app.history_undo_len();
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    assert_eq!(app.unit(), LengthUnit::Mm);
    assert!(!app.dirty(), "切換模式不可標成未儲存");
    assert_eq!(app.history_undo_len(), steps, "切換模式不可多出復原步驟");
    assert!(app.status().contains("mm"), "要說明單位沒變：{}", app.status());
    // 之後開的新文件才用新模式的單位
    app.exec(Command::NewDoc);
    app.apply_default_unit();
    assert_eq!(app.unit(), LengthUnit::M);
}

/// 刪光或復原到空的文件仍有歷程，開過的空檔案也有自己的單位，都不算空白。
#[test]
fn emptied_or_opened_documents_are_not_blank() {
    let (mut app, _) = app_with_box();
    app.exec(Command::Undo);
    assert!(app.doc().nodes.is_empty());
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    assert_eq!(app.unit(), LengthUnit::Mm);

    let mut app = App::new();
    app.file.current_file = Some("empty.d123".into());
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    assert_eq!(app.unit(), LengthUnit::Mm);
}

#[test]
fn switching_ends_active_tools_but_keeps_the_selection() {
    let (mut app, solid_id) = app_with_box();
    app.feature_session = Some(FeatureSession::new(FeatureKind::Fillet {
        solid_id: solid_id.clone(),
        edges: vec![0],
        anchor_world: glam::Vec3::ZERO,
    }));
    app.gizmo.enabled = true;
    app.input.armed = Some(Armed::Extrude);
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    assert!(app.feature_session.is_none() && !app.gizmo.enabled && app.input.armed.is_none());
    assert_eq!(app.selection(), &[solid_id]);

    app.start_sketch_at(Transform::default(), None, 0.0);
    assert!(app.sketch_session.is_some());
    app.apply_profile(UiProfile::Industrial, LengthUnit::Mm);
    assert!(app.sketch_session.is_none());
}

#[test]
fn preferences_round_trip_and_units_are_stored_separately() {
    for p in UiProfile::ALL {
        assert_eq!(UiProfile::from_code(p.code()), Some(p));
    }
    assert_eq!(UiProfile::from_code("nope"), None);
    let text = upsert_setting("lang=en\nunit=cm\n", UiProfile::Architectural.unit_key(), "m");
    assert_eq!(parse_setting(&text, UiProfile::Industrial.unit_key()).as_deref(), Some("cm"));
    assert_eq!(parse_setting(&text, UiProfile::Architectural.unit_key()).as_deref(), Some("m"));
    assert_eq!(UiProfile::Industrial.default_unit(), LengthUnit::Mm);
    assert_eq!(UiProfile::Architectural.default_unit(), LengthUnit::M);
}

#[test]
fn hint_shows_under_the_mode_menu_and_closes_on_confirm() {
    let mut app = App::new();
    app.profile_hint = ProfileHint::Showing;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 400.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        // 既有的語系選單沒有無障礙名稱，與本測試無關
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut App| {
                app.toolbar_ui(ui);
                app.profile_hint_ui(&ui.ctx().clone());
            },
            app,
        );
    h.run_steps(3);
    let menu = h.state().chrome.profile_menu_rect.expect("模式選單應已畫出");
    assert!(menu.right() <= 1360.0 && menu.bottom() <= 62.0, "選單要完整在工具列內：{menu:?}");
    h.get_by_label("知道了").click();
    h.run_steps(3);
    assert_eq!(h.state().profile_hint, ProfileHint::Hidden);
    assert!(h.query_by_label("知道了").is_none());
}
