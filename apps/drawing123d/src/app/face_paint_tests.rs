use super::*;
use geom::{PrimKind, TexturePlace, Transform};
use std::time::{Duration, Instant};

fn cube() -> (App, String) {
    let mut app = App::new();
    let params = [("w", 40.0), ("d", 20.0), ("h", 10.0)].map(|(k, v)| (k.to_owned(), v)).into();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params, t: Transform::default() });
    let id = app.selection()[0].clone();
    settle(&mut app);
    (app, id)
}

/// 等目前的形狀算好網格，再拆開塗過的面。
fn settle(app: &mut App) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        app.ensure_meshes();
        app.poll_worker(&egui::Context::default());
        if app.doc().flatten(false).iter().all(|f| app.meshes.contains_key(&geom_key(&f.geom))) {
            break app.sync_face_paints();
        }
        assert!(Instant::now() < end, "等待核心逾時");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn top(color: &str) -> FacePaint {
    FacePaint { point: [0.0, 0.0, 10.0], normal: [0.0, 0.0, 1.0], color: color.into(), mat: None, place: TexturePlace::default() }
}

fn colors(app: &App) -> Vec<(usize, [f32; 3])> {
    app.build_render_instances().iter().map(|i| (app.meshes[&i.geom_key].faces.len(), i.color)).collect()
}

#[test]
fn a_painted_face_is_drawn_on_its_own() {
    let (mut app, id) = cube();
    assert_eq!(colors(&app).len(), 1);
    app.exec(Command::SetFacePaints { id: id.clone(), paints: vec![top("#ff0000")] });
    settle(&mut app);
    let parts = colors(&app);
    assert_eq!(parts.iter().map(|p| p.0).sum::<usize>(), 6, "六面都還在");
    assert!(parts.contains(&(1, [1.0, 0.0, 0.0])), "{parts:?}");
    let edges: usize = app.build_render_instances().iter().map(|i| app.meshes[&i.geom_key].edges.len()).sum();
    assert_eq!(edges, app.meshes[&app.faces.shown[&id].base].edges.len(), "邊線只畫一次");

    // 加高後仍然是頂面；復原塗色後畫回一整塊
    let params = [("w", 40.0), ("d", 20.0), ("h", 30.0)].map(|(k, v)| (k.to_owned(), v)).into();
    app.exec(Command::SetPrimParams { id, params });
    settle(&mut app);
    let red = app.build_render_instances().into_iter().find(|i| i.color == [1.0, 0.0, 0.0]).unwrap();
    assert!(app.meshes[&red.geom_key].positions.chunks_exact(3).all(|p| p[2] == 30.0));
    app.exec(Command::Undo);
    app.exec(Command::Undo);
    settle(&mut app);
    assert_eq!(colors(&app).len(), 1);
    assert!(!app.meshes.keys().any(|k| k.starts_with("__painted_")), "不用的網格要收掉");
}

#[test]
fn dragging_moves_or_turns_the_texture() {
    let paint = top("#ffffff");
    let (a, b) = (DVec2::new(10.0, 0.0), DVec2::new(0.0, 10.0));
    assert_eq!(moved(&paint, a, b, false).offset, [-10.0, 10.0]);
    let turned = moved(&paint, a, b, true);
    assert!((turned.angle - 90.0).abs() < 1e-9);
    // 繞著 (30, 0) 轉：那一點的圖案不動
    let mut far = top("#ffffff");
    far.point = [30.0, 0.0, 10.0];
    far.place.offset = [7.0, 3.0];
    let after = FacePaint { place: moved(&far, DVec2::new(40.0, 0.0), DVec2::new(30.0, 10.0), true), ..far.clone() };
    let (x, y) = (far.uv(far.point, 10.0), after.uv(far.point, 10.0));
    assert!((x[0] - y[0]).abs() < 1e-4 && (x[1] - y[1]).abs() < 1e-4, "{x:?} {y:?}");
}

#[test]
fn an_adjustment_is_one_undo_step() {
    let (mut app, id) = cube();
    app.exec(Command::SetFacePaints { id: id.clone(), paints: vec![top("#ff0000")] });
    settle(&mut app);
    app.faces.current = Some((id.clone(), 0));
    for angle in [10.0, 20.0, 30.0] {
        let mut p = top("#ff0000");
        p.place.angle = angle;
        app.faces.live = Some(p);
        app.sync_face_paints();
    }
    app.keep_adjusted();
    let angle = |a: &App| match a.doc().find(&id) {
        Some(SceneNode::Solid(s)) => s.paints[0].place.angle,
        _ => panic!(),
    };
    assert_eq!(angle(&app), 30.0);
    app.exec(Command::Undo);
    assert_eq!(angle(&app), 0.0);
}
