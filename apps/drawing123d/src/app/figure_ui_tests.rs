//! 「人物」面板的整套操作：真正的按鈕，走每幀流程。

use super::*;
use crate::chrome::Act;
use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};

fn steps(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

#[test]
fn an_imported_figure_is_listed_with_its_motions() {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    h.state_mut().places.open = true;
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractFigures, egui::Rect::NOTHING, &ctx);
    steps(&mut h);
    assert!(h.state().figures.open && !h.state().places.open, "同一個位置只留一個面板");
    h.get_by_label("匯入人物…");

    h.state_mut().apply_import_glb_bytes("工人", include_bytes!("../../../../crates/geom/src/glb/testdata/arm.glb"));
    assert!(!h.state().status_is_err(), "{}", h.state().status());
    steps(&mut h);
    h.get_by_label("3 根骨頭，2 個動作");
    // 其他面板也有「刪除」：挑和「揮手」同一列的
    let row = h.get_by_label("1.0 秒").rect().center().y;
    h.get_all_by_label("刪除").find(|n| (n.rect().center().y - row).abs() < 4.0).unwrap().click();
    steps(&mut h);
    let doc = &h.state().session.doc;
    let left: Vec<_> = doc.figures()[0].rig.motions.iter().map(|m| m.name.clone()).collect();
    assert_eq!(left, ["跳"]);
    // 沒選取時收起來；點名稱就選取
    h.state_mut().session.selection.clear();
    steps(&mut h);
    assert!(h.query_by_label("1.5 秒").is_none());
    let below = h.get_by_label("3 根骨頭，1 個動作").rect();
    let name = |r: egui::Rect| (r.left() - below.left()).abs() < 4.0 && (0.0..16.0).contains(&(below.top() - r.bottom()));
    h.get_all_by_label("工人").find(|n| name(n.rect())).unwrap().click();
    steps(&mut h);
    let id = h.state().session.doc.figures()[0].node.id.clone();
    assert_eq!(h.state().session.selection, [id]);
    h.get_by_label("1.5 秒");
}
