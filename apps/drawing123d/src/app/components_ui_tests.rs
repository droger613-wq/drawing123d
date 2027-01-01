use super::*;
use crate::chrome::Act;
use crate::app::tray_ui::TraySection;
use doc::SceneNode;
use geom::build::{Build, Wall, component_index};
use geom::{LengthUnit, SketchEntity, Transform};
use std::time::{Duration, Instant};

const W: f32 = 1000.0;
const H: f32 = 800.0;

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

#[test]
fn toggle_in_both_profiles_and_filter() {
    let mut app = App::new();
    let ctx = egui::Context::default();
    app.apply_profile(UiProfile::Industrial, LengthUnit::Mm);
    app.run_act(Act::Components, Rect::ZERO, &ctx);
    assert!(app.components.open && !app.tray_section_open(TraySection::Tree));
    // 浮動視窗可正常繪製
    let mut out = ctx.run_ui(Default::default(), |ui| app.components_window_ui(ui.ctx()));
    out.textures_delta.clear();
    app.run_act(Act::Components, Rect::ZERO, &ctx);
    assert!(!app.components.open);

    app.apply_profile(UiProfile::Architectural, LengthUnit::M);
    app.run_act(Act::Components, Rect::ZERO, &ctx);
    assert!(app.tray_section_open(TraySection::Components));
    let mut out = ctx.run_ui(Default::default(), |ui| app.components_panel_ui(ui));
    out.textures_delta.clear();

    assert_eq!(filtered_indices(&app, None, "").len(), COMPONENTS.len());
    assert_eq!(filtered_indices(&app, Some(ComponentCategory::Openings), "").len(), 7);
    assert!(filtered_indices(&app, Some(ComponentCategory::Living), "雙人床").iter().any(|&i| COMPONENTS[i].id == "bed_double"));
}

#[test]
fn furniture_click_places_with_angle_and_undoes() {
    let mut app = App::new();
    let st = app.session.doc.add_storey(Some("1F"), 3000.0, false).unwrap();
    let idx = component_index("sofa_3").unwrap();
    app.camera.fit_bbox(&geom::BBox { min: [-3000.0, -3000.0, 0.0], max: [3000.0, 3000.0, 2000.0] }, W / H);
    let p = app.camera.world_to_screen(Vec3::new(500.0, 400.0, 0.0), W, H).unwrap();
    let c = Cursor { x: p[0], y: p[1], w: W, h: H };
    app.components.turn_deg = 90;
    app.arm_or_start(Armed::Component(idx));
    assert!(app.build_hover(c));
    let mut lines = Vec::new();
    app.build_ghost_overlays(&mut lines);
    assert_eq!(lines.len(), 14, "12 條外框線＋2 條正面朝向記號");
    assert!(app.brush_click(c.x, c.y, W, H));
    let gid = app.selection()[0].clone();
    let Some(SceneNode::Group(g)) = app.doc().find(&gid) else { panic!("應建立群組") };
    assert_eq!(g.mark.storey.as_deref(), Some(st.as_str()));
    assert!((g.t.q[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    app.exec(Command::Undo);
    assert!(app.doc().find(&gid).is_none());
    app.exec(Command::Redo);
    assert!(app.doc().find(&gid).is_some());
}

#[test]
fn opening_component_cuts_wall_with_preset_sill() {
    let mut app = App::new();
    let p = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]];
    let entities = (0..4).map(|i| SketchEntity::Line { id: format!("e_{i}"), a: p[i], b: p[(i + 1) % 4] }).collect();
    app.start_build(super::super::build_ui::DrawKind::Wall);
    app.build_tick();
    app.input.armed = None;
    app.start_sketch_at(Transform::default(), None, 0.0);
    app.build_tick();
    let sid = app.selection()[0].clone();
    app.exec(Command::SetSketchEntities { id: sid, entities });
    app.sketch_session = None;
    app.build_tick();
    wait(&mut app, "牆的網格", |a| !a.meshes.is_empty());

    let idx = component_index("window_high").unwrap();
    app.arm_or_start(Armed::Component(idx));
    app.camera.fit_bbox(&geom::BBox { min: [-75.0, -75.0, 0.0], max: [4075.0, 3075.0, 3000.0] }, W / H);
    let eye = app.camera.ray_from_screen(W / 2.0, H / 2.0, W, H).0;
    let y = if eye.y < 1500.0 { -75.0 } else { 3075.0 };
    let sp = app.camera.world_to_screen(Vec3::new(2000.0, y, 1500.0), W, H).unwrap();
    assert!(app.brush_click(sp[0], sp[1], W, H));
    let wall_id = app.doc().nodes.iter().find_map(|n| matches!(app.doc().live_build(n.id()), Some(Build::Wall(_))).then(|| n.id().to_owned())).unwrap();
    let Some(Build::Wall(Wall { cuts, .. })) = app.doc().live_build(&wall_id) else { panic!() };
    assert_eq!(cuts.len(), 1);
    assert_eq!((cuts[0].w, cuts[0].h, cuts[0].spot.sill), (800.0, 500.0, 1800.0));

    // 點空處報錯（不新增第二個）
    let empty = Cursor { x: 10.0, y: 10.0, w: W, h: H };
    assert!(app.brush_click(empty.x, empty.y, W, H));
    assert!(app.status_is_err());
}

#[test]
fn drag_drop_inside_stage_places_and_outside_cancels() {
    let mut app = App::new();
    let idx = component_index("dining_chair").unwrap();
    let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
    app.camera.fit_bbox(&geom::BBox { min: [-2000.0, -2000.0, 0.0], max: [2000.0, 2000.0, 2000.0] }, W / H);
    let ctx = Context::default();

    // 放開在視口外取消，不新增物件
    app.components.dragging = Some(idx);
    let out_pos = pos2(W + 50.0, H / 2.0);
    for pressed in [true, false] {
        let mut out = ctx.run_ui(egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(out_pos),
                egui::Event::PointerButton {
                    pos: out_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        }, |ui| app.components_drag_tick(ui.ctx(), stage));
        out.textures_delta.clear();
    }
    assert!(app.components.dragging.is_none() && app.doc().nodes.is_empty());

    // 放開在視口內放置元件
    app.components.dragging = Some(idx);
    let drop_at = pos2(W / 2.0, H / 2.0);
    for pressed in [true, false] {
        let mut out = ctx.run_ui(egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(drop_at),
                egui::Event::PointerButton {
                    pos: drop_at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        }, |ui| app.components_drag_tick(ui.ctx(), stage));
        out.textures_delta.clear();
    }
    assert!(app.components.dragging.is_none() && app.doc().nodes.len() == 1, "{}", app.status());
}
