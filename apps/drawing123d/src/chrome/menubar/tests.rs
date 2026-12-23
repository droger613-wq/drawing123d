//! 建築CAD模式的入口不可比工業CAD模式少，且選單真的點得到。

use super::*;
use crate::chrome::arch_items::{TOOLBAR, menu_acts};
use crate::{App, UiProfile};
use egui_kittest::{Harness, kittest::Queryable};
use geom::{LengthUnit, PrimKind};

fn arch_app() -> App {
    let mut app = App::new();
    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    app
}

#[test]
fn every_tool_has_a_menu_entry() {
    let mut app = arch_app();
    let menu = menu_acts();
    let acts: Vec<Act> = app.with_chrome_ctx(&Context::default(), |c| {
        c.categories().iter().flat_map(|c| c.tools.iter().map(|t| t.act)).collect()
    });
    for act in acts {
        // 爆炸圖有自己的選單項（`Item::Explode`）
        assert!(act == Act::Exploded || menu.contains(&act), "選單列沒有 {act:?}");
    }
    for item in TOOLBAR.iter().flat_map(|g| g.iter()) {
        if let Item::Act(act) = item {
            assert!(menu.contains(act), "工具列的 {act:?} 在選單列找不到");
        }
    }
}

#[test]
fn every_menu_entry_resolves_to_a_tool() {
    let mut app = arch_app();
    let known: Vec<Act> =
        app.with_chrome_ctx(&Context::default(), |c| c.arch_tools().iter().map(|t| t.act).collect());
    for act in menu_acts() {
        assert!(act == Act::ColorMenu || known.contains(&act), "{act:?} 查不到名稱與圖示，選單會少一列");
    }
}

fn harness(size: egui::Vec2) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut App| {
                app.toolbar_ui(ui);
                app.tray_sync();
                app.arch_toolbar_ui(ui);
                app.tray_ui(ui);
            },
            arch_app(),
        );
    h.run_steps(3);
    h
}

#[test]
fn submenu_item_runs_its_tool() {
    let mut h = harness(egui::vec2(1360.0, 900.0));
    h.get_by_label("繪製").click();
    h.run_steps(3);
    // 真的滑鼠一定先經過再按下；同一幀又移入又點，egui 會當成點在選單外
    h.get_by_label("基本形體").hover();
    h.run_steps(2);
    h.get_by_label("基本形體").click();
    h.run_steps(3);
    h.get_by_label("方塊").click();
    h.run_steps(3);
    let placing = h.state_mut().with_chrome_ctx(&Context::default(), |c| c.core.placing);
    assert!(placing == Some(crate::panels::PlaceKind::Prim(PrimKind::Box)));
    assert!(h.query_by_label("方塊").is_none(), "選了工具選單要關上");
}

#[test]
fn toolbar_and_all_tools_panel_work() {
    let mut h = harness(egui::vec2(1360.0, 900.0));
    h.get_by_label("橡皮擦").click();
    h.run_steps(3);
    assert_eq!(h.state().input.armed, Some(crate::input::Armed::Erase));
    h.get_by_label("全部工具").click();
    h.run_steps(3);
    assert!(h.state().chrome.all_tools_open);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!h.state().chrome.all_tools_open);
}

/// 筆電常見的小視窗：左側工具列最後一個按鈕仍要按得到。
#[test]
fn toolbar_fits_a_small_window() {
    let h = harness(egui::vec2(1024.0, 640.0));
    // 右側托盤也有同名的區，取最左邊那個
    let last = h.get_all_by_label("動畫").map(|n| n.rect()).min_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    assert!(last.bottom() <= 640.0, "工具列太高：{last:?}");
}
