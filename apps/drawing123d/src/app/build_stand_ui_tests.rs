use super::*;
use geom::build::{Wall, WallAlign};

const W: f32 = 1000.0;
const H: f32 = 800.0;

fn under(app: &App, p: Vec3) -> Cursor {
    let p = app.camera.world_to_screen(p, W, H).expect("要在畫面內");
    Cursor { x: p[0], y: p[1], w: W, h: H }
}

#[test]
fn stairs_go_up_away_from_the_viewer() {
    assert_eq!(away_from(Vec3::new(0.1, 1.0, -0.5)), 0.0);
    assert!((away_from(Vec3::new(1.0, 0.1, -0.5)) + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    assert_eq!(away_from(Vec3::NEG_Z), 0.0);
    let mut app = App::new();
    app.start_stand(StandKind::Stairs);
    let c = under(&app, Vec3::new(30.0, 40.0, 0.0));
    app.stand_hover(c, StandKind::Stairs);
    assert_eq!(app.build.ghost.len(), 12);
    assert!(app.brush_click(c.x, c.y, W, H));
    let id = app.selection()[0].clone();
    let Some(Build::Stairs(st)) = app.doc().live_build(&id) else { panic!("{}", app.status()) };
    assert_eq!((st.rail, st.rail_h), (RailSide::Both, 900.0));
    let p = app.doc().world_of(&id).unwrap().w_axis;
    assert!((p.x - 30.0).abs() < 0.1 && (p.y - 40.0).abs() < 0.1 && p.z.abs() < 1e-3, "{p}");
    assert!(app.input.armed.is_none(), "放好就調整尺寸");
}

#[test]
fn a_roof_covers_the_selected_wall() {
    let mut app = App::new();
    let path = vec![[0.0, 0.0], [5000.0, 0.0], [5000.0, 3000.0], [0.0, 3000.0]];
    let wall = Wall { path, closed: true, t: 200.0, h: 2800.0, align: WallAlign::Left, cuts: Vec::new() };
    let t = Transform { p: [100.0, 0.0, 50.0], ..Default::default() };
    app.exec(Command::AddBuild { build: Box::new(Build::Wall(wall)), t });
    let wall_id = app.selection()[0].clone();
    app.start_stand(StandKind::Roof);
    let id = app.selection()[0].clone();
    let Some(Build::Roof(r)) = app.doc().live_build(&id) else { panic!("{}", app.status()) };
    assert!((r.w - 5000.0).abs() < 1e-6 && (r.d - 3000.0).abs() < 1e-6);
    assert_eq!(r.host.as_deref(), Some(wall_id.as_str()));
    let p = app.doc().world_of(&id).unwrap().w_axis;
    assert!((p.truncate() - DVec3::new(2600.0, 1500.0, 2850.0)).length() < 1e-6, "{p}");

    let l_path = vec![[0.0, 0.0], [6000.0, 0.0], [6000.0, 3000.0], [3000.0, 3000.0], [3000.0, 5000.0], [0.0, 5000.0]];
    let lw = Wall { path: l_path, closed: true, t: 200.0, h: 3000.0, align: WallAlign::Left, cuts: Vec::new() };
    app.exec(Command::AddBuild { build: Box::new(Build::Wall(lw)), t: Transform::default() });
    app.start_stand(StandKind::Roof);
    let lr_id = app.selection()[0].clone();
    let Some(Build::Roof(lr)) = app.doc().live_build(&lr_id) else { panic!("{}", app.status()) };
    assert_eq!(lr.outline.len(), 6);
    assert_eq!(ghost(&Build::Roof(lr.clone()), DMat4::IDENTITY).len(), 18);
}

#[test]
fn the_panels_draw() {
    let mut app = App::new();
    let railed = Stairs { rail: RailSide::Both, ..Stairs::new(3000.0) };
    let hosted = Roof { host: Some("w_1".into()), ..Roof::new(6000.0, 4000.0) };
    for build in [Build::Stairs(railed), Build::Roof(hosted)] {
        app.exec(Command::AddBuild { build: Box::new(build), t: Transform::default() });
        let ctx = eframe::egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| assert!(app.build_ui(ui).is_none(), "沒有動就不改"));
        out.textures_delta.clear();
    }
}
