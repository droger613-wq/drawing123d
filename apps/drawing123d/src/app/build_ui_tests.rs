use super::*;
use geom::{SketchEntity, Transform};
use std::time::{Duration, Instant};

const W: f32 = 1000.0;
const H: f32 = 800.0;

fn room() -> Vec<SketchEntity> {
    let p = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]];
    (0..4).map(|i| SketchEntity::Line { id: format!("e_{i}"), a: p[i], b: p[(i + 1) % 4] }).collect()
}

fn wait(app: &mut App, what: &str, ready: impl Fn(&App) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + Duration::from_secs(30);
    while !ready(app) {
        assert!(Instant::now() < end, "等待核心逾時：{what}（{}）", app.status());
        app.ensure_meshes();
        app.ensure_sketch_regions();
        app.build_tick();
        app.poll_worker(&ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 用牆或樓板工具畫一間房間，再離開草圖。
fn draw(app: &mut App, kind: DrawKind) -> String {
    app.start_build(kind);
    assert!(matches!(app.input.armed, Some(Armed::SketchPlane(_))));
    app.build_tick();
    app.input.armed = None;
    app.start_sketch_at(Transform::default(), None, 0.0);
    app.build_tick();
    let id = app.selection()[0].clone();
    app.exec(Command::SetSketchEntities { id: id.clone(), entities: room() });
    app.build_tick();
    assert!(app.doc().find(&id).is_some(), "還在畫");
    app.sketch_session = None;
    id
}

fn walls(app: &App) -> Vec<Wall> {
    let ids: Vec<String> = app.doc().nodes.iter().map(|n| n.id().to_owned()).collect();
    ids.iter().filter_map(|id| if let Some(Build::Wall(w)) = app.doc().live_build(id) { Some(w.clone()) } else { None }).collect()
}

#[test]
fn leaving_the_sketch_turns_the_lines_into_a_wall_or_a_slab() {
    let mut app = App::new();
    let sketch = draw(&mut app, DrawKind::Wall);
    app.build_tick();
    assert_eq!(walls(&app).len(), 1, "{}", app.status());
    assert!(walls(&app)[0].closed && app.doc().find(&sketch).is_none());
    let sketch = draw(&mut app, DrawKind::Slab);
    wait(&mut app, "樓板", |a| a.doc().find(&sketch).is_none());
    assert!(matches!(app.doc().live_build(&app.selection()[0]), Some(Build::Slab(_))), "{}", app.status());
}

#[test]
fn choosing_another_tool_drops_the_wall() {
    let mut app = App::new();
    app.start_build(DrawKind::Wall);
    app.input.armed = Some(Armed::Erase);
    app.build_tick();
    app.input.armed = None;
    app.start_sketch_at(Transform::default(), None, 0.0);
    app.build_tick();
    assert!(app.build.drawing.is_none());
}

#[test]
fn clicking_a_wall_places_a_window_where_the_outline_was() {
    let mut app = App::new();
    draw(&mut app, DrawKind::Wall);
    app.build_tick();
    wait(&mut app, "牆的網格", |a| !a.meshes.is_empty());
    app.camera.fit_bbox(&geom::BBox { min: [-75.0, -75.0, 0.0], max: [4075.0, 3075.0, 3000.0] }, W / H);
    // 從外面看得到的那一面牆上的一點
    let eye = app.camera.ray_from_screen(W / 2.0, H / 2.0, W, H).0;
    let y = if eye.y < 1500.0 { -75.0 } else { 3075.0 };
    let p = app.camera.world_to_screen(Vec3::new(2000.0, y, 1500.0), W, H).expect("要在畫面內");
    let c = Cursor { x: p[0], y: p[1], w: W, h: H };
    app.input.armed = Some(Armed::Opening(OpeningKind::Window));
    assert!(app.opening_hover(c));
    let mut lines = Vec::new();
    app.opening_overlays(&mut lines);
    assert_eq!(lines.len(), 4, "先看到外框");
    assert!(app.brush_click(c.x, c.y, W, H));
    let cuts = walls(&app)[0].cuts.clone();
    assert_eq!((cuts.len(), cuts[0].spot.sill), (1, 900.0), "{}", app.status());
    let (from, dir) = app.camera.ray_from_screen(c.x, c.y, W, H);
    let seen = format!("洞 {:?}，牆 {:?}，相機 {eye}，點 {y}，射線 {from} {dir}，外框 {lines:?}", cuts[0], walls(&app)[0].path);
    assert!((cuts[0].spot.along - 2000.0).abs() < 20.0, "{seen}");
    assert!(matches!(app.input.armed, Some(Armed::Opening(_))), "可以繼續放");
}

#[test]
fn the_panels_draw() {
    let mut app = App::new();
    draw(&mut app, DrawKind::Wall);
    app.build_tick();
    let wall = app.selection()[0].clone();
    let show = |app: &mut App| {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| assert!(app.build_ui(ui).is_none(), "沒有動就不改"));
        out.textures_delta.clear();
    };
    show(&mut app);
    let o = Opening { spot: geom::build::Spot { seg: 0, along: 2000.0, sill: 0.0 }, ..Opening::new(OpeningKind::Door, 1.0) };
    app.exec(Command::AddOpening { wall, opening: o });
    assert!(app.doc().opening(&app.selection()[0]).is_some(), "{}", app.status());
    show(&mut app);
}
