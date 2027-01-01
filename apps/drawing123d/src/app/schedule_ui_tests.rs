use super::*;
use crate::UiProfile;
use eframe::egui;
use geom::build::{Build, Opening, OpeningKind, Wall, WallAlign};
use geom::{LengthUnit, PrimKind, Transform};
use session::{Command, StoreyEdit};

fn sample_app() -> App {
    let mut app = App::new();
    app.exec(Command::Storey(StoreyEdit::Add { name: None, h: 3000.0, below: false }));
    app.exec(Command::AddTag { name: "結構".into(), ids: Vec::new() });
    let wall = Build::Wall(Wall {
        path: vec![[0.0, 0.0], [4000.0, 0.0]],
        closed: false,
        t: 200.0,
        h: 3000.0,
        align: WallAlign::Center,
        cuts: Vec::new(),
    });
    let wid = app.session.doc.add_build(wall, Transform::default()).unwrap();
    let f1 = app.doc().storeys().list()[0].id.clone();
    let t1 = app.doc().tags[0].id.clone();
    app.session.doc.assign_storey(std::slice::from_ref(&wid), Some(&f1)).unwrap();
    app.session.doc.assign_tag(std::slice::from_ref(&wid), Some(&t1)).unwrap();
    let before = app.doc().build_frames();
    let mut door = Opening::new(OpeningKind::Door, 200.0);
    door.spot.along = 1000.0;
    app.session.doc.add_opening(&wid, door).unwrap();
    app.session.doc.settle_openings(&before);
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    app.doc_rev = app.doc_rev.wrapping_add(1);
    app
}

#[test]
fn schedule_tab_renders_in_both_profiles_and_selects_rows() {
    let mut app = sample_app();
    app.schedule_ui.tab = TreeTab::Schedule;
    app.schedule_ui.group_by_storey = true;
    let ctx = egui::Context::default();

    // Industrial dock mode
    app.apply_profile(UiProfile::Industrial, LengthUnit::M);
    app.dock.visible = true;
    let mut out = ctx.run_ui(Default::default(), |ui| {
        app.dock_ui(ui);
    });
    out.textures_delta.clear();

    // Architectural tray mode
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    app.tray_sync();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        app.tray_ui(ui);
    });
    out.textures_delta.clear();

    let report = app.schedule_report();
    assert_eq!(report.total_count, 3);
    let wall_row = report.rows.iter().find(|r| r.kind == ScheduleKind::Wall).unwrap();
    app.select_schedule_ids(&wall_row.node_ids, false);
    assert_eq!(app.selection(), wall_row.node_ids.as_slice());

    // Shift-toggle deselects when already selected
    app.select_schedule_ids(&wall_row.node_ids, true);
    assert!(app.selection().is_empty());

    // Tag filter narrows rows
    app.schedule_ui.tag_filter = Some(app.doc().tags[0].id.clone());
    assert_eq!(app.schedule_report().total_count, 1);
}

#[test]
fn schedule_csv_follows_ui_language_with_bom() {
    let mut app = sample_app();
    app.set_lang_for_tests("zh-TW");
    let report = app.schedule_report();
    let zh = app.schedule_csv_bytes(&report);
    assert!(zh.starts_with(&[0xEF, 0xBB, 0xBF]));
    let zh_text = std::str::from_utf8(&zh[3..]).unwrap();
    assert!(zh_text.starts_with("類別,名稱,規格,數量,長度"));
    assert!(zh_text.contains("牆"));

    app.set_lang_for_tests("en");
    let en = app.schedule_csv_bytes(&report);
    assert!(en.starts_with(&[0xEF, 0xBB, 0xBF]));
    let en_text = std::str::from_utf8(&en[3..]).unwrap();
    assert!(en_text.starts_with("Category,Name,Spec,Count,Length"));
    assert!(en_text.contains("Wall"));
}
