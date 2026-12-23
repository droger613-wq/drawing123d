use super::*;
use crate::App;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use session::Command;
use ui_kit::icons::Icons;

fn sample(file: &str) -> Geom {
    let path = format!("{}/../../tests/fixtures/mesh-samples/{file}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{file}：{e}"));
    let mesh = geom::stl::weld_mesh(&geom::stl::parse_stl_any(&bytes).unwrap(), 1e-4);
    let data = geom::encode_mesh_b64(&mesh);
    Geom::Mesh { hash: geom::hash_text(&data), data, name: Some(file.to_owned()), uv: None }
}

fn section(file: &str, world: DMat4) -> SectionSketch {
    SectionSketch::new(&sample(file), world).expect("應能建立剖面")
}

fn counts(s: &SectionSketch) -> [usize; 3] {
    super::counts(s.fitted.as_ref().expect("應已擬合"))
}

#[test]
fn opens_in_the_middle_with_a_usable_sketch() {
    let s = section("box_hole_40x40x10_d10.stl", DMat4::IDENTITY);
    assert_eq!(s.pos[2], 5.0);
    assert_eq!(counts(&s), [4, 0, 1]);
    assert_eq!(s.blocked_key(), None);
}

#[test]
fn each_plane_cuts_at_its_own_world_position() {
    let world = DMat4::from_translation(DVec3::new(100.0, -50.0, 7.0));
    let mut s = section("box_hole_40x40x10_d10.stl", world);
    for (plane, axis, at) in [(Plane::Xy, 2, 10.0), (Plane::Xz, 1, -38.0), (Plane::Yz, 0, 88.0)] {
        s.plane = plane;
        s.pos[axis] = at;
        s.refresh(false);
        assert_eq!(counts(&s)[0], 4, "{plane:?}");
        // 草圖存檔後的矩陣要和預覽一致，圖元都落在平面上、網格外框內
        let t = doc::t_to_mat(&doc::mat_to_t(s.frame()));
        for p in s.fitted.iter().flat_map(|f| &f.entities).flat_map(|e| sample_entity(e, 16)) {
            let w = t.transform_point3(DVec3::new(p[0], p[1], 0.0));
            assert!((w[axis] - at).abs() < 1e-6, "{plane:?}：{w}");
            assert!((w - s.lo).min_element() > -0.1 && (s.hi - w).min_element() > -0.1, "{plane:?}：{w}");
        }
    }
}

#[test]
fn missing_the_mesh_blocks_creation_with_a_reason() {
    let mut s = section("box_hole_40x40x10_d10.stl", DMat4::IDENTITY);
    // 貼齊底面時沒有切到
    s.pos[2] = s.lo.z;
    s.refresh(false);
    assert_eq!(s.blocked_key(), Some("panel.mesh.section_no_cut"));
}

#[test]
fn fitting_waits_until_the_drag_ends() {
    let mut s = section("cylinder_r20_h40.stl", DMat4::IDENTITY);
    s.pos[2] += 3.0;
    s.refresh(true);
    assert!(!s.chains.is_empty(), "拖曳中仍要即時看到切線");
    assert_eq!(s.blocked_key(), Some("panel.mesh.section_moving"));
    s.refresh(false);
    assert_eq!(counts(&s), [0, 0, 1]);
}

#[test]
fn empty_mesh_is_rejected() {
    let data = geom::encode_mesh_b64(&WeldedMesh { positions: vec![], indices: vec![] });
    let geom = Geom::Mesh { hash: geom::hash_text(&data), data, name: None, uv: None };
    assert!(SectionSketch::new(&geom, DMat4::IDENTITY).is_none());
}

type Ui3 = (App, Option<Icons>);

fn add_mesh(app: &mut App, file: &str) -> String {
    let Geom::Mesh { data, hash, .. } = sample(file) else { unreachable!() };
    app.exec(Command::AddMesh { data, hash, name: file.to_owned() });
    app.selection().first().cloned().expect("新網格應自動選取")
}

/// 只畫下方面板，直接用按鈕文字操作。
fn panel(mut app: App) -> Harness<'static, Ui3> {
    app.toggle_mesh_to_solid();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 700.0))
        .with_theme(egui::Theme::Light)
        .allow_missing_glyphs()
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .build_ui_state(
            |ui, (app, icons): &mut Ui3| {
                let ctx = ui.ctx().clone();
                let icons = icons.get_or_insert_with(|| Icons::load(&ctx));
                app.arrange_panel_ui(&ctx, icons, ui.max_rect());
            },
            (app, None),
        );
    h.run_steps(3);
    h
}

fn click(h: &mut Harness<'static, Ui3>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn creating_enters_the_sketch_and_undoes_in_one_step() {
    let mut app = App::new();
    let mesh_id = add_mesh(&mut app, "box_hole_40x40x10_d10.stl");
    let before = app.doc().to_project_json().unwrap();
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    click(&mut h, "建立草圖");

    let app = &mut h.state_mut().0;
    assert!(app.arrange.is_none(), "建立後面板應關閉");
    assert!(app.sketch_session.is_some(), "應進入草圖編輯");
    assert!(app.doc().find(&mesh_id).is_some(), "原網格要保留");
    let id = app.selection()[0].clone();
    let Some(crate::SceneNode::Sketch(sk)) = app.doc().find(&id) else { panic!("應選取新草圖") };
    assert_eq!(sk.entities.len(), 5);
    assert_eq!(sk.constraints.len(), 8, "四角重合、兩水平兩垂直");
    app.exec(Command::Undo);
    assert!(app.doc().find(&id).is_none());
    assert!(app.doc().find(&mesh_id).is_some(), "一次復原只移除草圖");
    assert_eq!(app.doc().to_project_json().unwrap(), before);
}

#[test]
fn constraints_can_be_left_out_and_added_later_in_the_sketch() {
    let mut app = App::new();
    add_mesh(&mut app, "box_hole_40x40x10_d10.stl");
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    click(&mut h, "自動加約束");
    click(&mut h, "建立草圖");
    let app = &mut h.state_mut().0;
    let id = app.selection()[0].clone();
    let count = |app: &App| app.doc().sketch_constraints(&id).map(<[_]>::len);
    assert_eq!(count(app), Some(0));
    app.exec(Command::AutoConstrain { sketch_id: id.clone(), tolerance: 0.05 });
    assert_eq!(count(app), Some(8));
    app.exec(Command::Undo);
    assert_eq!(count(app), Some(0), "一次復原");
}

#[test]
fn enter_creates_and_cancel_leaves_no_trace() {
    let mut app = App::new();
    add_mesh(&mut app, "cylinder_r20_h40.stl");
    let before = app.doc().to_project_json().unwrap();
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    click(&mut h, "取消");
    assert!(h.state().0.arrange.is_none());
    assert_eq!(h.state().0.doc().to_project_json().unwrap(), before);

    h.state_mut().0.toggle_mesh_to_solid();
    h.run_steps(3);
    click(&mut h, "剖面重建");
    h.state_mut().0.mesh_enter();
    h.run_steps(3);
    assert!(h.state().0.sketch_session.is_some());
}

#[test]
fn several_meshes_keep_the_option_disabled() {
    let mut app = App::new();
    let a = add_mesh(&mut app, "cylinder_r20_h40.stl");
    let b = add_mesh(&mut app, "box_hole_40x40x10_d10.stl");
    *app.selection_mut() = vec![a, b];
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    assert!(h.query_by_label("剖面重建一次只能處理一個網格").is_some(), "要說明為什麼不能選");
    assert!(h.query_by_label("建立草圖").is_none());
}

fn lofting(file: &str) -> SectionSketch {
    let mut s = section(file, DMat4::IDENTITY);
    s.loft.on = true;
    s.refresh_loft(false);
    s
}

#[test]
fn loft_sections_of_a_cylinder_make_a_surface() {
    let s = lofting("cylinder_r20_h40.stl");
    assert_eq!(s.blocked_key(), None);
    let sketches = s.loft_sketches();
    assert_eq!(sketches.len(), 3);
    let curves: Vec<_> = sketches
        .iter()
        .map(|(t, e)| {
            let curve = geom::nurbs::NurbsCurveData::from_profile_entities(e).expect("剖面應是封閉輪廓");
            curve.transformed(&doc::t_to_mat(t).to_cols_array())
        })
        .collect();
    nurbs::loft(&curves).expect("應可放樣");
}

#[test]
fn loft_accepts_one_hundred_sections() {
    let mut s = lofting("cylinder_r20_h40.stl");
    s.loft.count = 100;
    s.refresh_loft(false);
    assert_eq!(s.blocked_key(), None);
    let curves: Vec<_> = s
        .loft_sketches()
        .iter()
        .map(|(t, e)| {
            let curve = geom::nurbs::NurbsCurveData::from_profile_entities(e).expect("剖面應是封閉輪廓");
            curve.transformed(&doc::t_to_mat(t).to_cols_array())
        })
        .collect();
    assert_eq!(curves.len(), 100);
    nurbs::loft(&curves).expect("100 張剖面應可放樣");
}

#[test]
fn loft_keeps_only_the_outer_contour() {
    let s = lofting("box_hole_40x40x10_d10.stl");
    assert_eq!(s.blocked_key(), None);
    assert!(s.loft.slices.iter().all(|x| x.entities.len() == 4 && x.others == 1));
}

#[test]
fn loft_needs_two_different_positions() {
    let mut s = lofting("cylinder_r20_h40.stl");
    s.loft.to = s.loft.from;
    s.refresh_loft(false);
    assert_eq!(s.blocked_key(), Some("panel.mesh.loft_same"));
    // 貼著端面的位置切不到
    s.loft.from = s.range.map(|r| r.0);
    s.loft.to = s.range.map(|r| r.1);
    s.refresh_loft(false);
    assert_eq!(s.blocked_key(), Some("panel.mesh.loft_bad_slice"));
}

#[test]
fn loft_creates_all_sketches_in_one_step_and_opens_the_loft_tool() {
    let mut app = App::new();
    let mesh_id = add_mesh(&mut app, "cylinder_r20_h40.stl");
    let before = app.doc().to_project_json().unwrap();
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    click(&mut h, "多剖面放樣");
    click(&mut h, "建立剖面並放樣");

    let app = &mut h.state_mut().0;
    assert_eq!(app.selection().len(), 3);
    assert!(matches!(app.arrange, Some(Arrange::Nurbs(_))), "應開啟放樣工具");
    assert!(app.doc().find(&mesh_id).is_some(), "原網格要保留");
    app.exec(Command::Undo);
    assert_eq!(app.doc().to_project_json().unwrap(), before, "一次復原移除全部草圖");
}

#[test]
fn spline_option_is_off_by_default_and_keeps_straight_parts() {
    let mut s = section("box_hole_40x40x10_d10.stl", DMat4::IDENTITY);
    assert!(!s.spline);
    s.spline = true;
    s.fitted = None;
    s.refresh(false);
    // 直線仍是直線，圓孔仍是圓
    assert_eq!(counts(&s), [4, 0, 1]);
    assert_eq!(s.blocked_key(), None);
}

/// 從世界座標 `from` 往 `to` 看，點一下。
fn pick(s: &mut SectionSketch, from: DVec3, to: DVec3) -> bool {
    let hit = s.pick(from.as_vec3(), (to - from).normalize().as_vec3());
    s.refresh(false);
    hit
}

#[test]
fn picking_a_tilted_face_cuts_parallel_to_it() {
    // 整塊帶孔的板斜放：軸向平面會把圓孔切成橢圓，平行頂面才是圓
    let world = DMat4::from_translation(DVec3::new(30.0, -20.0, 5.0))
        * DMat4::from_rotation_x(0.5)
        * DMat4::from_rotation_y(0.3);
    let mut s = section("box_hole_40x40x10_d10.stl", world);
    let above = s.lo.midpoint(s.hi) + world.transform_vector3(DVec3::Z) * 100.0;
    let side = world.transform_vector3(DVec3::X) * 12.0;
    let down = world.transform_vector3(DVec3::NEG_Z);
    assert!(!pick(&mut s, above + side, above + side + down), "沒選任意角度時點網格不該有反應");
    s.plane = Plane::Custom;
    assert!(pick(&mut s, above + side, above + side + down));
    assert_eq!(counts(&s), [4, 0, 1], "{:?}", s.fitted.as_ref().map(|f| &f.entities));
    let radius = s.fitted.iter().flat_map(|f| &f.entities).find_map(|e| match e {
        SketchEntity::Circle { r, .. } => Some(*r),
        _ => None,
    });
    assert!((radius.expect("要有圓孔") - 5.0).abs() < 0.05, "{radius:?}");
    // 切面平行頂面，深度 1 mm
    let frame = s.frame();
    assert!(frame.z_axis.truncate().dot(-down) > 1.0 - 1e-9);
    assert!((s.pos[3] - 1.0).abs() < 1e-3, "{}", s.pos[3]);
    // 草圖存檔後的矩陣要和預覽一致
    let t = doc::t_to_mat(&doc::mat_to_t(frame));
    assert!((0..4).all(|c| (t.col(c) - frame.col(c)).length() < 1e-6));
}

#[test]
fn typed_angles_tilt_the_plane_about_the_same_point() {
    let mut s = section("cylinder_r20_h40.stl", DMat4::IDENTITY);
    s.plane = Plane::Custom;
    s.refresh(false);
    assert_eq!(counts(&s), [0, 0, 1], "預設是通過中心的水平面");
    s.tilted.tilt = [90.0, 0.0];
    s.custom_changed();
    s.refresh(false);
    assert_eq!(counts(&s), [4, 0, 0], "立起來切圓柱是長方形");
    assert!((s.range[3].0 + 20.0).abs() < 0.1 && (s.range[3].1 - 20.0).abs() < 0.1, "{:?}", s.range[3]);
}

#[test]
fn custom_plane_also_works_for_lofting() {
    let mut s = lofting("cylinder_r20_h40.stl");
    s.plane = Plane::Custom;
    s.pick(glam::Vec3::new(3.0, 4.0, 200.0), glam::Vec3::NEG_Z);
    s.refresh_loft(false);
    assert_eq!(s.blocked_key(), None);
    let first = s.loft.slices.first().map(|x| x.pos);
    s.tilted.tilt = [10.0, 0.0];
    s.custom_changed();
    s.refresh_loft(false);
    assert_ne!(s.loft.slices.first().map(|x| x.pos), first, "角度改了要重切");
}

#[test]
fn choosing_any_angle_shows_how_to_pick_and_creates_the_sketch() {
    let mut app = App::new();
    add_mesh(&mut app, "box_hole_40x40x10_d10.stl");
    let mut h = panel(app);
    click(&mut h, "剖面重建");
    click(&mut h, "任意角度");
    assert_eq!(h.state().0.arrange_cursor_hint(), Some("點一個面當切面"));
    h.state_mut().0.arrange_click(glam::Vec3::new(15.0, 15.0, 200.0), glam::Vec3::NEG_Z, 0.0, 0.0, 100.0, 100.0);
    h.run_steps(3);
    click(&mut h, "建立草圖");
    assert!(h.state().0.sketch_session.is_some(), "應進入草圖編輯");
}

#[test]
fn panel_can_be_dragged_aside_and_still_works() {
    let mut app = App::new();
    add_mesh(&mut app, "box_hole_40x40x10_d10.stl");
    let mut h = panel(app);
    let rect = |h: &Harness<'static, Ui3>| h.ctx.memory(|m| m.area_rect(egui::Id::new("mesh_panel"))).expect("面板應已畫出");
    let before = rect(&h);
    // 抓標題文字拖，不可變成選取文字
    let from = h.get_by_label("網格轉實體").rect().center();
    h.hover_at(from);
    h.drag_at(from);
    h.hover_at(from + egui::vec2(-40.0, -80.0));
    h.hover_at(from + egui::vec2(-80.0, -160.0));
    h.drop_at(from + egui::vec2(-80.0, -160.0));
    h.run_steps(3);
    let moved = rect(&h).center_bottom() - before.center_bottom();
    assert!((moved - egui::vec2(-80.0, -160.0)).length() < 2.0, "{moved:?}");

    // 換轉換方式後面板高度會變，底邊仍留在搬到的位置
    click(&mut h, "剖面重建");
    let moved = rect(&h).center_bottom() - before.center_bottom();
    assert!((moved - egui::vec2(-80.0, -160.0)).length() < 2.0, "{moved:?}");
    click(&mut h, "建立草圖");
    assert!(h.state().0.sketch_session.is_some(), "搬過後按鈕仍可用");
}
