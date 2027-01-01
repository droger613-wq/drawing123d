use super::*;
use geom::{PrimKind, Transform};
use glam::Vec3;
use viewport::gizmo::GizmoHandle;
use viewport_egui::DragMods;

/// 一個選取中的方塊。
fn one_box() -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let id = app.selection()[0].clone();
    (app, id)
}

fn xs(app: &App) -> Vec<f64> {
    let mut v: Vec<f64> = app.doc().nodes.iter().map(|n| n.transform().p[0]).collect();
    v.sort_by(f64::total_cmp);
    v
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

/// 放一份在 +X 300 的地方，回傳（App、原件的 x）。
fn copied() -> (App, f64) {
    let (mut app, id) = one_box();
    let x = xs(&app)[0];
    let series = CopySeries::from_command(&Command::Translate { ids: vec![id.clone()], delta: [300.0, 0.0, 0.0] }).unwrap();
    app.gizmo.enabled = true;
    app.run_copy_series(series, false);
    assert!(close(&xs(&app), &[x, x + 300.0]), "{:?}", app.status());
    assert!(app.selection().len() == 1 && app.selection()[0] != id, "複製完要選到複本");
    (app, x)
}

fn adjust(app: &mut App, f: impl FnOnce(&mut CopySeries)) {
    let mut s = app.copy_series.take().expect("要能繼續調整");
    f(&mut s);
    app.run_copy_series(s, true);
}

#[test]
fn x5_repeats_outward_and_slash5_divides_between() {
    let (mut app, x) = copied();
    adjust(&mut app, |s| s.times = 5);
    assert!(close(&xs(&app), &[0.0, 300.0, 600.0, 900.0, 1200.0, 1500.0].map(|d| x + d)), "{:?}", xs(&app));
    adjust(&mut app, |s| s.split = true);
    assert!(close(&xs(&app), &[0.0, 60.0, 120.0, 180.0, 240.0, 300.0].map(|d| x + d)), "{:?}", xs(&app));
    // 改距離時方向與份數不變
    adjust(&mut app, |s| assert!(s.set_amount(500.0)));
    assert!(close(&xs(&app)[4..], &[x + 400.0, x + 500.0]), "{:?}", xs(&app));
    // 整串只有一個復原步驟
    app.exec(Command::Undo);
    assert!(close(&xs(&app), &[x]));
    assert!(!app.copy_series_open(), "復原後不能再調整");
}

#[test]
fn typed_text_goes_to_the_right_field() {
    let (mut app, _) = copied();
    assert!(app.copy_series_open());
    app.copy_series_type("/4");
    let s = app.copy_series.as_ref().unwrap();
    assert_eq!((s.split, s.times_buf.as_str(), s.focus), (true, "4", Some(Field::Times)));
    app.copy_series_type("x");
    let s = app.copy_series.as_ref().unwrap();
    assert_eq!((s.split, s.times_buf.as_str()), (false, ""));
    app.copy_series_type("2");
    assert_eq!(app.copy_series.as_ref().unwrap().focus, Some(Field::Amount));
}

#[test]
fn turning_copies_fill_a_circle_without_doubling() {
    let turn = |deg: f64, times: u32, split: bool| {
        let cmd = Command::Rotate { ids: vec!["a".into()], axis: [0.0, 0.0, 1.0], angle_deg: deg, pivot: [0.0; 3] };
        let mut s = CopySeries::from_command(&cmd).unwrap();
        (s.times, s.split) = (times, split);
        s.pattern().map(|p| p.matrices().unwrap().len())
    };
    assert_eq!(turn(45.0, 7, false), Ok(7));
    assert_eq!(turn(45.0, 8, false), Ok(7), "第八份和原件重疊，不放");
    assert_eq!(turn(360.0, 6, true), Ok(5), "一圈等分六份，原件算一份");
    assert_eq!(turn(90.0, 3, true), Ok(3));
    assert_eq!(turn(45.0, 9, false), Err("err.copy_series.over_turn"));
    assert_eq!(turn(45.0, 0, false), Err("err.copy_series.times"));
}

#[test]
fn holding_ctrl_while_dragging_leaves_the_original() {
    let (mut app, id) = one_box();
    let x = xs(&app)[0];
    app.gizmo.enabled = true;
    let (w, h) = (1000.0, 700.0);
    let at = |app: &App, x: f32| app.camera.world_to_screen(Vec3::new(x, 0.0, 0.0), w, h).expect("要在畫面內");
    let (from, to) = (at(&app, 0.0), at(&app, 40.0));
    let base = [(id.clone(), app.doc().get(&id).unwrap().transform().clone())].into();
    assert!(app.gizmo.begin_drag(GizmoHandle::Move(0), &app.camera, DVec3::ZERO, None, from[0], from[1], w, h, vec![id], base));
    let mods = DragMods { copy: true, ..Default::default() };
    app.gizmo.update_drag(&app.camera, to[0], to[1], w, h, mods, &app.snap.cfg, &[]);
    assert_eq!(app.copy_ghosts().len(), 1, "拖拉中要看得到複本");
    app.finish_gizmo_drag();
    let after = xs(&app);
    assert_eq!(after.len(), 2);
    assert!(after.iter().any(|v| (v - x).abs() < 1e-9), "原件不動：{after:?}");
    assert!(!app.gizmo.copying);
}
