//! 做動作的整套操作：真正的按鈕，走每幀流程。

use super::super::figure_show_ui::KEY;
use super::*;
use crate::chrome::Act;
use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use geom::{PrimKind, geom_key};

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
fn a_preset_is_added_and_bends_the_body_while_editing() {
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
    let solid = h.state().session.doc.nodes[0].id().to_owned();
    h.state_mut().session.selection = vec![solid.clone()];
    steps(&mut h);
    press(&mut h, "幫選取的物件裝骨架");
    press(&mut h, "完成");
    let id = h.state().session.doc.figures()[0].node.id.clone();
    h.state_mut().figure_add_preset(&id, Preset::PickUp);
    steps(&mut h);
    assert_eq!(h.state().session.doc.figures()[0].rig.motions[0].name, "蹲下拿東西");
    h.get_by_label("加動作");

    h.state_mut().figure_motion_start(id, Some("mo_1"));
    steps(&mut h);
    // 蹲到最低時身體往下，畫面上的方塊跟著
    h.state_mut().figures.motion.as_mut().unwrap().at = 0.8;
    steps(&mut h);
    assert!(h.state().figures.motion.as_ref().unwrap().height() < -1.0);
    let key = h.state().figure_mesh_key(&solid).unwrap();
    let base = geom_key(&match h.state().session.doc.find(&solid) {
        Some(doc::SceneNode::Solid(s)) => s.geom.clone(),
        _ => panic!(),
    });
    let meshes = &h.state().meshes;
    assert_ne!(meshes[&key].bbox, meshes[&base].bbox);
    assert_eq!(meshes.keys().filter(|k| k.starts_with(KEY)).count(), 1, "舊的有清掉");
    press(&mut h, "取消");
    assert!(h.state().figure_mesh_key(&solid).is_none());
    assert!(h.state().meshes.keys().all(|k| !k.starts_with(KEY)));
    assert_eq!(h.state().session.doc.figures()[0].rig.motions.len(), 1);
}
