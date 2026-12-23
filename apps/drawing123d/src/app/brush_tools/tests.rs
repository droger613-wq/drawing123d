//! 橡皮擦與顏料桶：從螢幕位置點下去到文件改變。

use super::*;
use geom::{DisplayMesh, FaceRange, PrimKind, SketchEntity, Transform, geom_key};

const W: f32 = 1000.0;
const H: f32 = 800.0;

/// 測試不等幾何運算：放一個方塊，再直接給它一片 20×20 的網格當拾取目標。
fn app_with_box() -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let id = app.selection()[0].clone();
    let key = geom_key(&app.doc().flatten(false)[0].geom);
    let mesh = DisplayMesh {
        positions: vec![-10.0, -10.0, 5.0, 10.0, -10.0, 5.0, 10.0, 10.0, 5.0, -10.0, 10.0, 5.0],
        normals: [0.0, 0.0, 1.0].repeat(4),
        uv: vec![],
        indices: vec![0, 1, 2, 0, 2, 3],
        faces: vec![FaceRange { start: 0, count: 2 }],
        edges: vec![],
        edge_ranges: vec![],
        volume: 0.0,
        bbox: geom::BBox { min: [-10.0, -10.0, 5.0], max: [10.0, 10.0, 5.0] },
    };
    app.meshes.insert(key, mesh);
    app.session.selection.clear();
    (app, id)
}

fn add_lines(app: &mut App) -> String {
    let line = |id: &str, y: f64| SketchEntity::Line { id: id.into(), a: [40.0, y], b: [90.0, y] };
    app.exec(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: vec![line("e_1", 0.0), line("e_2", 20.0), line("e_3", 40.0)],
    });
    app.selection()[0].clone()
}

fn at(app: &App, x: f32, y: f32, z: f32) -> [f32; 2] {
    app.camera.world_to_screen(Vec3::new(x, y, z), W, H).expect("要在畫面內")
}

fn lines_left(app: &App, sketch: &str) -> Vec<String> {
    match app.doc().get(sketch) {
        Some(SceneNode::Sketch(sk)) => sk.entities.iter().map(|e| geom::sketch::entity_id(e).to_owned()).collect(),
        _ => vec![],
    }
}

#[test]
fn eraser_click_deletes_a_line_or_an_object() {
    let (mut app, solid) = app_with_box();
    let sketch = add_lines(&mut app);
    app.input.armed = Some(Armed::Erase);
    let p = at(&app, 65.0, 20.0, 0.0);
    assert!(app.brush_click(p[0], p[1], W, H));
    assert_eq!(lines_left(&app, &sketch), ["e_1", "e_3"], "{}", app.status());
    let p = at(&app, 0.0, 0.0, 5.0);
    app.brush_click(p[0], p[1], W, H);
    assert!(app.doc().get(&solid).is_none());
    assert_eq!(app.input.armed, Some(Armed::Erase), "擦完可以繼續擦");
}

#[test]
fn eraser_drag_is_one_undo_step_and_esc_cancels_it() {
    let (mut app, _) = app_with_box();
    let sketch = add_lines(&mut app);
    let steps = app.history_undo_len();
    let (a, b) = (at(&app, 65.0, -8.0, 0.0), at(&app, 65.0, 28.0, 0.0));
    let stroke = |app: &mut App| {
        app.input.armed = Some(Armed::Erase);
        assert!(app.erase_drag_start(a[0], a[1], W, H));
        assert!(app.erase_drag_move(b[0], b[1], W, H));
    };
    stroke(&mut app);
    assert!(app.erase_marks_line(&sketch, "e_1") && app.erase_marks_line(&sketch, "e_2"));
    assert!(!app.erase_marks_line(&sketch, "e_3"));
    assert_eq!(lines_left(&app, &sketch).len(), 3, "放開前不改文件");
    app.input.armed = None;
    assert!(app.erase_drag_end());
    assert_eq!(app.history_undo_len(), steps, "中途取消不算");

    stroke(&mut app);
    app.erase_drag_end();
    assert_eq!(lines_left(&app, &sketch), ["e_3"]);
    assert_eq!(app.history_undo_len(), steps + 1);
}

#[test]
fn eraser_on_empty_space_changes_nothing() {
    let (mut app, _) = app_with_box();
    let steps = app.history_undo_len();
    app.input.armed = Some(Armed::Erase);
    app.brush_click(2.0, 2.0, W, H);
    assert!(app.status_is_err());
    assert_eq!(app.history_undo_len(), steps);
}

#[test]
fn paint_colors_the_clicked_object_without_selecting_it() {
    let (mut app, solid) = app_with_box();
    app.mat.picker.color_hex = "#123456".into();
    app.input.armed = Some(Armed::Paint);
    let p = at(&app, 0.0, 0.0, 5.0);
    assert!(app.brush_click(p[0], p[1], W, H));
    assert_eq!(app.doc().flatten(false)[0].color, "#123456", "{}", app.status());
    assert!(app.selection().is_empty());
    assert!(app.doc().get(&solid).is_some());
    // 內建貼圖：建立文件材質與套用要一次復原
    let steps = app.history_undo_len();
    let id = geom::texture::BUILTIN_TEXTURES[0].id.to_owned();
    app.load_brush(Some(BrushSource::Builtin(id)));
    app.brush_click(p[0], p[1], W, H);
    assert!(app.doc().flatten(false)[0].mat.is_some_and(|m| m.custom.is_some()));
    assert_eq!(app.history_undo_len(), steps + 1);
}

#[test]
fn other_tools_are_left_alone() {
    let (mut app, _) = app_with_box();
    assert!(!app.brush_click(10.0, 10.0, W, H));
    app.input.armed = Some(Armed::Extrude);
    assert!(!app.brush_click(10.0, 10.0, W, H) && !app.erase_drag_start(10.0, 10.0, W, H));
    assert!(!app.erase_drag_end());
}
