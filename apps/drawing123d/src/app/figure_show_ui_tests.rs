//! 播放匯入的動作與看骨架：真正的按鈕，走每幀流程。

use super::*;
use crate::chrome::Act;
use eframe::egui::{self, vec2};
use egui_kittest::{Harness, kittest::Queryable};

fn steps(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn bent(app: &App) -> Vec<String> {
    let mut keys: Vec<String> = app.meshes.keys().filter(|k| k.starts_with(KEY)).cloned().collect();
    keys.sort();
    keys
}

#[test]
fn an_imported_motion_plays_until_the_panel_closes() {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractFigures, egui::Rect::NOTHING, &ctx);
    h.state_mut().apply_import_glb_bytes("工人", include_bytes!("../../../../crates/geom/src/glb/testdata/arm.glb"));
    for _ in 0..2000 {
        if !h.state().collect_solid_pick_targets().is_empty() && h.state().camera.anim.is_none() {
            break;
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    steps(&mut h);
    assert!(bent(h.state()).is_empty());
    // 其他面板也有「播放」：挑和動作長度同一列的
    let row = h.get_by_label("1.0 秒").rect().center().y;
    h.get_all_by_label("播放").find(|n| (n.rect().center().y - row).abs() < 4.0).unwrap().click();
    steps(&mut h);
    let first = bent(h.state());
    assert!(!first.is_empty());
    steps(&mut h);
    let next = bent(h.state());
    assert!(next.len() == first.len() && next != first, "一直換新的，舊的清掉");

    h.get_by_label("暫停").click();
    steps(&mut h);
    let still = bent(h.state());
    steps(&mut h);
    assert_eq!(bent(h.state()), still, "暫停就不重算");

    let count = |h: &Harness<'static, App>| {
        let (mut lines, mut marks) = (Vec::new(), Vec::new());
        h.state().figure_bones_overlays(&mut lines, &mut marks);
        marks.len()
    };
    assert_eq!(count(&h), 0);
    h.get_by_label("看骨架").click();
    steps(&mut h);
    assert_eq!(count(&h), 2, "「外層」沒有帶動身體，不畫");

    h.state_mut().figures.open = false;
    steps(&mut h);
    assert!(bent(h.state()).is_empty() && count(&h) == 0);
}
