//! 裝骨架的整套操作：真正的按鈕與拖動，走每幀流程。

use super::*;
use crate::chrome::Act;
use eframe::egui::{self, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;
use geom::figure::Role;

fn steps(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    steps(h);
}

#[test]
fn bones_are_added_dragged_and_adjusted() {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    h.state_mut().exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    for _ in 0..2000 {
        if !h.state().collect_solid_pick_targets().is_empty() && h.state().camera.anim.is_none() {
            break;
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractFigures, egui::Rect::NOTHING, &ctx);
    steps(&mut h);
    let solid = h.state().session.doc.nodes[0].id().to_owned();
    h.state_mut().session.selection = vec![solid.clone()];
    steps(&mut h);
    press(&mut h, "幫選取的物件裝骨架");
    assert!(h.state().session.selection.is_empty(), "移動把手不擋關節");

    // 拖左手：右手對稱跟著，模型不動
    let hand = Role::LeftHand as usize;
    let app = h.state_mut();
    let before = app.figures.rig.as_ref().unwrap().body;
    let from = before.points[hand];
    let at = Vec3::from_array(from.map(|v| v as f32));
    let [x, y] = app.camera.world_to_screen(at, 1000.0, 800.0).unwrap();
    let c = |x: f32, y: f32| Cursor { x, y, w: 1000.0, h: 800.0 };
    assert!(app.figure_rig_hover(c(x, y)) && app.figure_rig_drag_start(c(x, y)));
    assert!(app.figure_rig_drag_move(c(x, y - 30.0)) && app.figure_rig_drag_end());
    let body = app.figures.rig.as_ref().unwrap().body;
    let moved = body.points.iter().zip(&before.points).filter(|(a, b)| a != b).count();
    assert_eq!(moved, 2);
    assert!(body.points[hand][2] > from[2]);

    press(&mut h, "完成");
    let doc = &h.state().session.doc;
    let figure = doc.figures()[0];
    assert_eq!((figure.rig.bones.len(), Body::of(figure.rig).is_some()), (15, true));
    assert!(h.state().figures.rig.is_none());
    press(&mut h, "調整骨架");
    let again = h.state().figures.rig.as_ref().unwrap().body;
    assert!(again.points[hand].iter().zip(&body.points[hand]).all(|(a, b)| (a - b).abs() < 1e-6));
    press(&mut h, "取消");
    assert!(h.state().figures.rig.is_none());
}
