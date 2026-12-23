//! 托盤各區的開合規則，以及兩種介面模式互不影響。

use super::*;
use geom::LengthUnit;

fn arch_app() -> App {
    let mut app = App::new();
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    app.tray_sync();
    app
}

fn open(app: &App) -> Vec<TraySection> {
    TraySection::ALL.into_iter().filter(|s| app.tray_section_open(*s)).collect()
}

#[test]
fn several_sections_stay_open_together() {
    let mut app = arch_app();
    assert_eq!(open(&app), [TraySection::Props, TraySection::Tree]);
    app.run_act(Act::Material, Rect::ZERO, &egui::Context::default());
    app.run_act(Act::PartsLibrary, Rect::ZERO, &egui::Context::default());
    app.tray_sync();
    use TraySection::*;
    assert_eq!(open(&app), [Props, Material, Tree, Parts]);
    assert!(!app.dock.visible, "不可同時打開工業CAD模式的停靠面板");
    app.run_act(Act::PartsLibrary, Rect::ZERO, &egui::Context::default());
    assert_eq!(open(&app), [Props, Material, Tree]);
}

#[test]
fn opening_a_section_expands_a_collapsed_tray() {
    let mut app = arch_app();
    app.tray.collapsed = true;
    // 物件樹本來就開著：托盤收著時按選單是要看它，不是關掉它
    app.run_act(Act::ObjectTree, Rect::ZERO, &egui::Context::default());
    assert!(!app.tray.collapsed && app.tray_section_open(TraySection::Tree));
    // 從別處打開旗標也一樣
    app.tray.collapsed = true;
    app.set_holes_open(true);
    app.tray_sync();
    assert!(!app.tray.collapsed);
}

#[test]
fn ai_panel_borrows_the_space() {
    let mut app = arch_app();
    app.ai.open = true;
    app.tray_sync();
    assert!(app.tray.collapsed);
    app.ai.open = false;
    app.tray_sync();
    assert!(!app.tray.collapsed);
    // 使用者自己收起的不要幫他打開
    app.tray.collapsed = true;
    app.ai.open = true;
    app.tray_sync();
    app.ai.open = false;
    app.tray_sync();
    assert!(app.tray.collapsed);
}

#[test]
fn switching_back_leaves_no_panel_behind() {
    let mut app = arch_app();
    app.run_act(Act::Material, Rect::ZERO, &egui::Context::default());
    app.run_act(Act::SharedHoles, Rect::ZERO, &egui::Context::default());
    app.apply_profile(UiProfile::Industrial, LengthUnit::Mm);
    assert!(!app.mat.picker.open && !app.show_exploded && !app.shared_open());
    assert!(!app.dock.visible);
}

#[test]
fn choosing_paint_opens_the_material_section() {
    let mut app = arch_app();
    app.run_act(Act::Paint, Rect::ZERO, &egui::Context::default());
    assert!(app.tray_section_open(TraySection::Material));
    // 再按一次不可把材質區關掉
    app.run_act(Act::Paint, Rect::ZERO, &egui::Context::default());
    assert!(app.tray_section_open(TraySection::Material));
}
