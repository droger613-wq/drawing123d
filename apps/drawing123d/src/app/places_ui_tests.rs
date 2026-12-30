//! 「出入口」面板的整套操作：真正的按鈕，走每幀流程。

use super::*;
use crate::chrome::Act;
use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use geom::PrimKind;

fn harness() -> Harness<'static, App> {
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder()
        .with_size(vec2(1362.0, 872.0))
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(move |ui, app: &mut App| eframe::App::ui(app, ui, &mut frame), App::new());
    steps(&mut h);
    let app = h.state_mut();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() });
    for _ in 0..2000 {
        if !h.state().collect_solid_pick_targets().is_empty() && h.state().camera.anim.is_none() {
            break;
        }
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ctx = h.ctx.clone();
    h.state_mut().run_act(Act::InteractPlaces, egui::Rect::NOTHING, &ctx);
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

fn places(h: &Harness<'static, App>) -> Places {
    h.state().session.doc.interact.places.clone()
}

#[test]
fn a_zone_and_an_entry_are_added_where_the_object_stands() {
    let mut h = harness();
    let undo = h.state().session.history.undo_len();
    press(&mut h, "加入口");
    press(&mut h, "加觸發區");
    let p = places(&h);
    let scene = h.state_mut().interact_scene();
    let object = h.state().session.doc.nodes[0].id().to_owned();
    let (lo, hi) = h.state().interact_bounds(&scene, &AnimTarget::node(&object));
    assert_eq!(p.entries[0].object, Some(AnimTarget::node(&object)));
    assert!((p.entries[0].at[2] - f64::from(lo.z)).abs() < 1e-2);
    assert!(p.zones[0].size[0] > f64::from(hi.x - lo.x), "比物件大一點");
    assert_eq!(h.state().session.history.undo_len(), undo + 2, "各一筆復原");
    assert_eq!(h.state().places.selected.as_deref(), Some(p.zones[0].id.as_str()));
    press(&mut h, "刪除");
    assert!(places(&h).zones.is_empty() && places(&h).entries.len() == 1);
}

#[test]
fn choosing_where_to_go_writes_the_blocks() {
    let mut h = harness();
    press(&mut h, "加觸發區");
    // 只有一個場景：目的地只有自己
    let zone = places(&h).zones[0].id.clone();
    let object = h.state().session.doc.nodes[0].id().to_owned();
    h.state_mut().places_exit(PlacesExit::Link { object, zone: Some(zone.clone()), to: doc::MAIN_SCENE.into() });
    assert!(!h.state().status_is_err(), "{}", h.state().status());
    let routes = h.state().session.doc.routes();
    assert_eq!((routes.len(), &routes[0].by), (1, &doc::RouteBy::Zone(zone)));
    assert!(h.state_mut().blocks_model().issues.is_empty());
    steps(&mut h);
    press(&mut h, "連線圖");
    assert!(h.state().places.map_open);
    assert!(h.query_all_by_label("場景連線圖").count() > 0);
}

#[test]
fn dragging_a_zone_moves_it_once() {
    let mut h = harness();
    press(&mut h, "加觸發區");
    let before = places(&h).zones[0].at;
    let undo = h.state().session.history.undo_len();
    let app = h.state_mut();
    app.snap.cfg.enabled = false;
    let (w, hh) = (900.0, 700.0);
    let p = glam::Vec3::from_array(before.map(|v| v as f32));
    let [x, y] = app.camera.world_to_screen(p, w, hh).unwrap();
    let at = |x, y| Cursor { x, y, w, h: hh };
    assert!(app.places_hover(at(x, y)) && !app.places_hover(at(x + 200.0, y)));
    assert!(app.places_drag_start(at(x, y)));
    app.places_drag_move(at(x + 40.0, y), DragMods::default());
    app.places_drag_move(at(x + 80.0, y), DragMods::default());
    assert_eq!(app.session.doc.interact.places.zones[0].at, before, "放開才寫進文件");
    assert!(app.places_drag_end());
    let after = app.session.doc.interact.places.zones[0].at;
    assert!(after[..2] != before[..2] && after[2] == before[2], "{after:?}");
    assert_eq!(app.session.history.undo_len(), undo + 1);
    // 試玩或別的面板接手時不搶
    app.interact_toggle();
    assert!(!app.places.open && !app.places_hover(at(x, y)));
}
