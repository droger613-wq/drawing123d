use super::*;
use eframe::egui;
use geom::{PrimKind, Transform};
use std::time::{Duration, Instant};

fn wait(app: &mut App, what: &str, ready: impl Fn(&App) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while !ready(app) {
        assert!(Instant::now() < end, "等待核心逾時：{what}");
        app.ensure_meshes();
        app.sync_face_sketches();
        app.ensure_sketch_regions();
        app.poll_worker(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn size(w: f64) -> std::collections::BTreeMap<String, f64> {
    [("w", w), ("d", 20.0), ("h", 10.0)].map(|(k, v)| (k.to_owned(), v)).into()
}

fn across(x: f64) -> Vec<SketchEntity> {
    vec![SketchEntity::Line { id: "e_1".into(), a: [x, -10.0], b: [x, 10.0] }]
}

/// 在箱子頂面開始畫線的建築模式。
fn drawing_on_a_box() -> (App, String, String) {
    let mut app = App::new();
    app.profile = UiProfile::Architectural;
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: size(40.0), t: Transform::default() });
    let host = app.selection()[0].clone();
    wait(&mut app, "箱子", |a| !a.meshes.is_empty());
    let top = app.meshes.values().next().unwrap().bbox.max[2];
    app.start_sketch_at(Transform { p: [0.0, 0.0, top], ..Default::default() }, Some(host.clone()), 0.0);
    let sketch = app.selection()[0].clone();
    wait(&mut app, "面的輪廓", |a| a.face_work.drawing.is_some());
    (app, host, sketch)
}

fn node<'a>(app: &'a App, id: &str) -> &'a doc::SketchNode {
    match app.doc().find(id) {
        Some(SceneNode::Sketch(sk)) => sk,
        other => panic!("{other:?}"),
    }
}

fn areas(app: &App, id: &str) -> Option<Vec<f64>> {
    let mut a: Vec<f64> = app.sketch_regions.get(&node(app, id).region_sig())?.iter().map(|r| r.area.round()).collect();
    a.sort_by(f64::total_cmp);
    Some(a)
}

#[test]
fn a_line_across_a_face_divides_it_and_follows_the_solid() {
    let (mut app, host, id) = drawing_on_a_box();
    assert_eq!(app.with_drawn_outline(node(&app, &id)).len(), 4, "畫線時吸附得到面的四邊");
    let half = vec![SketchEntity::Line { id: "e_1".into(), a: [-10.0, -10.0], b: [-10.0, 0.0] }];
    app.exec(Command::SetSketchEntities { id: id.clone(), entities: half });
    assert!(node(&app, &id).on_face.is_none(), "只碰到一邊還不算");
    app.exec(Command::SetSketchEntities { id: id.clone(), entities: across(-10.0) });
    assert!(node(&app, &id).on_face.is_some() && node(&app, &id).entities.len() == 5, "{}", app.status());
    wait(&mut app, "兩塊", |a| areas(a, &id) == Some(vec![200.0, 600.0]));
    assert!(app.is_face_outline(&id, "face:0") && !app.is_face_outline(&id, "e_1"));

    // 加寬箱子：線離中心的距離不變，輪廓是新的
    app.sketch_session = None;
    app.exec(Command::SetPrimParams { id: host.clone(), params: size(60.0) });
    assert!(!app.status_is_err(), "{}", app.status());
    wait(&mut app, "加寬後", |a| areas(a, &id) == Some(vec![400.0, 800.0]));
    app.exec(Command::Undo);
    wait(&mut app, "復原後", |a| areas(a, &id) == Some(vec![200.0, 600.0]));
    assert!(node(&app, &id).on_face.is_some() && app.doc().stale_faces().is_empty());
}

#[test]
fn painting_one_piece_leaves_the_other() {
    let (mut app, _, id) = drawing_on_a_box();
    app.exec(Command::SetSketchEntities { id: id.clone(), entities: across(-10.0) });
    app.mat.brush = None;
    app.paint_region(id.clone(), [-15.0, 0.0]);
    app.paint_region(id.clone(), [-12.0, 3.0]);
    app.paint_region(id.clone(), [5.0, 0.0]);
    let fills = &node(&app, &id).fills;
    assert_eq!(fills.iter().map(|f| f.point).collect::<Vec<_>>(), [[-12.0, 3.0], [5.0, 0.0]], "同一塊只留最後的顏色");
}

#[test]
fn industrial_mode_and_old_sketches_stay_the_same() {
    let (mut app, _, id) = drawing_on_a_box();
    app.profile = UiProfile::Industrial;
    app.sync_face_sketches();
    app.exec(Command::SetSketchEntities { id: id.clone(), entities: across(0.0) });
    assert!(node(&app, &id).on_face.is_none() && node(&app, &id).entities.len() == 1);
}
