use super::*;
use crate::input::Armed;
use eframe::egui;
use geom::{Geom, SketchEntity, Transform};
use session::Command;
use std::time::{Duration, Instant};

fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> SketchEntity {
    SketchEntity::Line { id: id.into(), a, b }
}

fn wait(app: &mut App, ready: impl Fn(&App) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while !ready(app) {
        assert!(Instant::now() < end, "等待核心逾時");
        app.ensure_sketch_regions();
        app.poll_worker(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 一張草圖，封閉區域已經算好。
fn sketched(entities: Vec<SketchEntity>) -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddSketch { t: Transform::default(), host_id: None, name: None, entities });
    let id = app.selection()[0].clone();
    wait(&mut app, |a| !a.sketch_regions.is_empty());
    (app, id)
}

fn rect() -> Vec<SketchEntity> {
    let p = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]];
    (0..4).map(|i| line(&format!("e_{i}"), p[i], p[(i + 1) % 4])).collect()
}

fn apply(app: &mut App) {
    app.sync_feature_preview();
    wait(app, |a| a.feature_preview.is_some());
    app.commit_feature_session();
    wait(app, |a| a.pending_verify.is_none());
    assert!(!app.status_is_err(), "{:?}", app.feature_session.as_ref().and_then(|f| f.err_msg.clone()));
}

/// 每個曲面有幾片；有實體的話不算。
fn surfaces(app: &App) -> Vec<usize> {
    let solids = app.doc().flatten(true);
    let parts = solids.iter().filter_map(|f| match &*f.geom {
        Geom::Nurbs { surface, capped: false, .. } => Some(geom::nurbs::patch_mesh(surface).faces.len()),
        _ => None,
    });
    parts.collect()
}

#[test]
fn a_picked_line_of_a_closed_sketch_becomes_a_face() {
    let (mut app, id) = sketched(rect());
    app.click_sketch_line(&id, &id, "e_1".into(), false);
    app.start_extrude_action();
    assert!(matches!(&app.feature_session.as_ref().unwrap().kind, FeatureKind::ExtrudeLines { lines, .. } if lines == &["e_1"]));
    apply(&mut app);
    assert_eq!(surfaces(&app), [1]);
    app.exec(Command::Undo);
    assert!(surfaces(&app).is_empty());
}

#[test]
fn the_same_sketch_still_extrudes_to_a_solid_by_its_region() {
    let (mut app, id) = sketched(rect());
    app.sub_sel = Some(SubSelection::SketchRegion { sketch_id: id, point: [20.0, 10.0] });
    app.start_extrude_action();
    assert!(matches!(app.feature_session.as_ref().unwrap().kind, FeatureKind::ExtrudeSketch { .. }));
    // 從物件樹選整張草圖也一樣
    app.feature_session = None;
    app.sub_sel = None;
    app.start_extrude_action();
    assert!(matches!(app.feature_session.as_ref().unwrap().kind, FeatureKind::ExtrudeSketch { .. }));
}

#[test]
fn shift_adds_lines_and_removes_them_again() {
    let (mut app, id) = sketched(rect());
    app.click_sketch_line(&id, &id, "e_0".into(), false);
    app.click_sketch_line(&id, &id, "e_2".into(), true);
    assert!(app.line_picked(&id, "e_0") && app.line_picked(&id, "e_2") && !app.line_picked(&id, "e_1"));
    assert_eq!(app.selection(), &[id.clone()]);
    app.start_extrude_action();
    app.sync_feature_preview();
    wait(&mut app, |a| a.feature_preview.is_some());
    assert_eq!(app.cut_through_preview().map(|c| c.solids.len()), Some(1), "沒相接的第二條也要有預覽");
    apply(&mut app);
    assert_eq!(surfaces(&app), [1, 1]);

    app.click_sketch_line(&id, &id, "e_0".into(), false);
    app.click_sketch_line(&id, &id, "e_0".into(), true);
    assert!(app.sub_sel.is_none());
}

#[test]
fn connected_lines_come_along_when_asked() {
    let (mut app, id) = sketched(rect());
    app.click_sketch_line(&id, &id, "e_0".into(), false);
    app.start_extrude_action();
    app.feature_session.as_mut().unwrap().connected = true;
    apply(&mut app);
    assert_eq!(surfaces(&app), [4]);
}

#[test]
fn an_open_sketch_is_ready_as_a_whole_and_by_line() {
    let (mut app, id) = sketched(vec![line("a", [0.0, 0.0], [50.0, 0.0]), line("b", [50.0, 0.0], [50.0, 30.0])]);
    app.arm_or_start(Armed::Extrude);
    assert!(app.feature_session.is_some(), "選了整張開放的草圖就能直接擠出");
    apply(&mut app);
    assert_eq!(surfaces(&app), [2]);

    // 先按工具再點線
    app.session.selection.clear();
    app.sub_sel = None;
    app.arm_or_start(Armed::Extrude);
    assert_eq!(app.input.armed, Some(Armed::Extrude));
    app.click_sketch_line(&id, &id, "b".into(), false);
    app.fire_armed();
    assert!(matches!(&app.feature_session.as_ref().unwrap().kind, FeatureKind::ExtrudeLines { lines, .. } if lines == &["b"]));
}
