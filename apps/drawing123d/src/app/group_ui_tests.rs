use super::*;
use geom::{PrimKind, Transform};

/// 群組（兩個方塊）與外面的一個方塊。
fn app_with_group() -> (App, String, [String; 3]) {
    let mut app = App::new();
    let ids = [0.0, 30.0, 90.0].map(|x| {
        let t = Transform { p: [x, 0.0, 0.0], ..Transform::default() };
        app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t });
        app.selection()[0].clone()
    });
    app.exec(Command::Group { ids: ids[..2].to_vec() });
    let g = app.selection()[0].clone();
    (app, g, ids)
}

#[test]
fn double_clicking_a_group_goes_in_and_empty_clicks_come_out() {
    let (mut app, g, ids) = app_with_group();
    assert!(!app.group_double_click(&ids[2]), "不是群組就照原本的雙擊");
    assert!(app.group_double_click(&g));
    assert!(app.doc().group_open() && app.selection().is_empty());
    app.toggle_select(&ids[0], false);
    assert!(!app.group_empty_click(), "第一下只取消選取");
    app.session.selection.clear();
    assert!(app.group_empty_click());
    assert!(!app.doc().group_open());
    assert_eq!(app.selection(), &[g]);
}

#[test]
fn only_things_inside_can_be_picked() {
    let (mut app, g, ids) = app_with_group();
    let key = geom::geom_key(&app.doc().flatten(false)[0].geom);
    let mesh = geom::DisplayMesh {
        positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        normals: [0.0, 0.0, 1.0].repeat(3),
        uv: vec![],
        indices: vec![0, 1, 2],
        faces: vec![geom::FaceRange { start: 0, count: 1 }],
        edges: vec![],
        edge_ranges: vec![],
        volume: 0.0,
        bbox: geom::BBox { min: [0.0; 3], max: [1.0, 1.0, 0.0] },
    };
    app.meshes.insert(key, mesh);
    let tops = |app: &App| app.collect_solid_pick_targets().iter().map(|t| t.top_id.to_owned()).collect::<Vec<_>>();
    assert_eq!(tops(&app).len(), 3);
    app.enter_group(&g);
    assert_eq!(tops(&app), ids[..2]);
    let faint = app.build_render_instances().iter().filter(|i| i.opacity < 0.5).count();
    assert_eq!(faint, 1, "外面的一個變淡");
    // 從物件樹點外面的物件：離開群組並選到它
    app.toggle_select(&ids[2], false);
    assert!(!app.doc().group_open());
    assert_eq!(app.selection(), &[ids[2].clone()]);
}

#[test]
fn whole_scene_tools_close_the_group() {
    let (mut app, g, _) = app_with_group();
    app.enter_group(&g);
    app.interact.open = true;
    app.group_tick();
    assert!(!app.doc().group_open());
    app.enter_group(&g);
    assert!(!app.doc().group_open() && app.status_is_err());
    app.interact.open = false;
    app.enter_group(&g);
    app.group_before_act(Act::Save);
    assert!(app.doc().group_open(), "存檔不用離開");
    app.group_before_act(Act::ExportStl);
    assert!(!app.doc().group_open());
}

#[test]
fn the_banner_draws_while_a_group_is_open() {
    let (mut app, g, _) = app_with_group();
    app.enter_group(&g);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let stage = ui.max_rect();
        let ctx = ui.ctx().clone();
        app.group_banner_ui(&ctx, stage);
    });
    out.textures_delta.clear();
    assert!(app.doc().group_open());
}
