//! P5R-13A：網格與實體同時選取（框選、Shift／Ctrl 加選）的回歸測試。
//!
//! 不經過 3D 視口，直接呼叫 `scene_drag_*` 與點選實體的處理；顯示用網格在實機由背景工作緒產生，
//! 測試改用核心直接產生再放進 `app.meshes`。

use super::*;
use drawing123d_engine::direct::OcctManifoldKernel;
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{encode_mesh_b64, hash_text, PrimKind, Transform, WeldedMesh};
use kernel_api::GeometryKernel;
use viewport_egui::DragMods;

const W: f32 = 1000.0;
const H: f32 = 600.0;

/// 邊長 20、以原點為中心的立方體網格（12 個三角形，朝外）。
fn cube_mesh() -> WeldedMesh {
    let positions = vec![
        -10.0, -10.0, -10.0, 10.0, -10.0, -10.0, 10.0, 10.0, -10.0, -10.0, 10.0, -10.0, //
        -10.0, -10.0, 10.0, 10.0, -10.0, 10.0, 10.0, 10.0, 10.0, -10.0, 10.0, 10.0,
    ];
    let indices = vec![0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7, 1, 2, 6, 1, 6, 5];
    WeldedMesh { positions, indices }
}

/// 實機由背景工作緒產生顯示網格；測試直接用核心產生。
pub(crate) fn fill_display_meshes(app: &mut App) {
    let mut kernel = OcctManifoldKernel::new();
    // flatten 借著 doc，先收集幾何再 insert meshes（doc() 借整個 app）
    let geoms: Vec<_> = app
        .doc()
        .flatten(false)
        .iter()
        .map(|f| (*f.geom).clone())
        .collect();
    for geom in &geoms {
        let dm = kernel.mesh(geom).expect("產生顯示網格").mesh;
        app.meshes.insert(geom_key(geom), dm);
    }
}

fn add_mesh(app: &mut App, mesh: &WeldedMesh, name: &str) -> String {
    let data = encode_mesh_b64(mesh);
    app.exec(Command::AddMesh { hash: hash_text(&data), data, name: name.into() });
    app.selection().first().cloned().expect("匯入後應自動選取")
}

/// 文件裡放一個網格物件和一個重疊的方塊，並補上顯示用網格。回傳 (App, 網格 id, 方塊 id)。
fn app_with_mesh_and_box() -> (App, String, String) {
    let mut app = App::new();
    let mesh_id = add_mesh(&mut app, &cube_mesh(), "網格");
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let box_id = app.selection().first().cloned().expect("放置後應自動選取");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    (app, mesh_id, box_id)
}

/// 模擬點到某個物體的某個面。
fn hit(id: &str, face: u32) -> viewport::PickHit {
    viewport::PickHit {
        solid_id: id.to_owned(),
        top_id: id.to_owned(),
        distance: 1.0,
        point: Vec3::ZERO,
        normal: Vec3::Z,
        face_index: face,
        planar: true,
        face_center: Vec3::ZERO,
        face_min: Vec3::ZERO,
        face_max: Vec3::ZERO,
    }
}

fn selected(app: &App) -> Vec<String> {
    let mut v = app.selection().clone();
    v.sort();
    v
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut v: Vec<String> = ids.iter().map(|s| (*s).clone()).collect();
    v.sort();
    v
}

#[test]
fn box_select_picks_mesh_and_solid() {
    let (mut app, mesh_id, box_id) = app_with_mesh_and_box();
    // 從視口左上角的空白處往右下拖，整個場景都在框內
    app.scene_drag_start(2.0, 2.0, W, H, false);
    app.scene_drag_move(W - 2.0, H - 2.0, W, H, Default::default());
    app.scene_drag_end();
    assert_eq!(selected(&app), sorted(&[&mesh_id, &box_id]));
}

/// 實機重現：有機網格的外框 8 個角投影比看得到的輪廓大很多，框住整個輪廓卻選不到。
#[test]
fn box_select_hugs_the_visible_outline() {
    let path = format!("{}/../../tests/fixtures/mesh-samples/organic_blob.stl", env!("CARGO_MANIFEST_DIR"));
    let blob = weld_mesh(&parse_stl_any(&std::fs::read(path).expect("讀取樣本")).expect("解析樣本"), 1e-4);
    let mut app = App::new();
    let id = add_mesh(&mut app, &blob, "blob");
    fill_display_meshes(&mut app);
    let bbox = app.bbox_for_ids(None).expect("外框");
    app.camera.fit_bbox(&bbox, W / H);
    app.selection_mut().clear();

    // 獨立算出實際輪廓：把每個顯示頂點投影到畫面
    let mut outline = egui::Rect::NOTHING;
    for flat in app.doc().flatten(false) {
        for p in app.meshes[&geom_key(&flat.geom)].positions.chunks_exact(3) {
            let world = flat.world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
            if let Some(s) = app.camera.world_to_screen(world.as_vec3(), W, H) {
                outline.extend_with(egui::pos2(s[0], s[1]));
            }
        }
    }
    let rect = app.screen_rect_of(&id, [W, H]).expect("畫面外框");
    assert!((rect.min - outline.min).length() < 1.0 && (rect.max - outline.max).length() < 1.0, "{rect:?} 應等於輪廓 {outline:?}");

    // 只比輪廓大 3 px 的框就該選到
    let (from, to) = (outline.min - egui::vec2(3.0, 3.0), outline.max + egui::vec2(3.0, 3.0));
    app.scene_drag_start(from.x, from.y, W, H, false);
    app.scene_drag_move(to.x, to.y, W, H, Default::default());
    app.scene_drag_end();
    assert_eq!(selected(&app), vec![id]);
}

#[test]
fn plain_click_replaces_selection_and_picks_the_face() {
    let (mut app, mesh_id, box_id) = app_with_mesh_and_box();
    app.click_solid_hit(hit(&mesh_id, 0), PickFilter::Auto, false, false);
    app.click_solid_hit(hit(&box_id, 2), PickFilter::Auto, false, false);
    assert_eq!(selected(&app), vec![box_id.clone()]);
    assert!(matches!(&app.sub_sel, Some(SubSelection::Faces { solid_id, faces, .. }) if *solid_id == box_id && faces == &[2]));
}

#[test]
fn shift_click_adds_another_object() {
    let (mut app, mesh_id, box_id) = app_with_mesh_and_box();
    app.click_solid_hit(hit(&mesh_id, 0), PickFilter::Auto, false, false);
    app.click_solid_hit(hit(&box_id, 2), PickFilter::Auto, true, false);
    assert_eq!(selected(&app), sorted(&[&mesh_id, &box_id]));
    assert!(app.sub_sel.is_none(), "加選物體後不該留著面選取");
}

#[test]
fn ctrl_click_adds_then_removes() {
    let (mut app, mesh_id, box_id) = app_with_mesh_and_box();
    app.click_solid_hit(hit(&mesh_id, 0), PickFilter::Auto, false, false);
    app.click_solid_hit(hit(&box_id, 2), PickFilter::Auto, false, true);
    assert_eq!(selected(&app), sorted(&[&mesh_id, &box_id]));
    app.click_solid_hit(hit(&box_id, 2), PickFilter::Auto, false, true);
    assert_eq!(selected(&app), vec![mesh_id]);
}

#[test]
fn shift_click_on_same_solid_still_toggles_faces() {
    let (mut app, mesh_id, _) = app_with_mesh_and_box();
    app.click_solid_hit(hit(&mesh_id, 0), PickFilter::Auto, false, false);
    app.click_solid_hit(hit(&mesh_id, 1), PickFilter::Auto, true, false);
    assert_eq!(selected(&app), vec![mesh_id.clone()]);
    assert!(matches!(&app.sub_sel, Some(SubSelection::Faces { faces, .. }) if faces == &[0, 1]));
}

#[test]
fn solid_filter_shift_click_adds_objects() {
    let (mut app, mesh_id, box_id) = app_with_mesh_and_box();
    app.click_solid_hit(hit(&mesh_id, 0), PickFilter::Solid, false, false);
    app.click_solid_hit(hit(&box_id, 0), PickFilter::Solid, true, false);
    assert_eq!(selected(&app), sorted(&[&mesh_id, &box_id]));
}

#[test]
fn click_assembly_instance_selects_instance_only() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let box_id = app.selection().first().cloned().expect("放置後應自動選取");
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let mut moved = identity;
    moved[12] = 40.0;
    let inst = |matrix| geom::StepAssemblyInstance { proto_id: 0, matrix, color: None, name: None, parent: None };
    app.exec(Command::ImportAssembly {
        data: "step".into(),
        hash: "h".into(),
        name: "asm".into(),
        path: None,
        asm: geom::StepAssembly { proto_count: 1, instances: vec![inst(identity), inst(moved)] },
    });
    let asm_id = app.selection().first().cloned().expect("匯入後應自動選取組裝");
    let inst_id = app.doc().assembly(&asm_id).expect("組裝節點").instances[1].id.clone();
    // 組裝實例的 PickHit：solid_id 是 instance id、top_id 是組裝 id
    let mut h = hit(&inst_id, 0);
    h.top_id = asm_id.clone();
    app.click_solid_hit(h, PickFilter::Auto, false, false);
    assert_eq!(app.selected_instance(), Some((asm_id.clone(), inst_id)));
    assert_eq!(selected(&app), vec![asm_id]);
    // 只有被選的實例反白（方塊＋兩個實例共 3 個 render instance）
    let renders = app.build_render_instances();
    assert_eq!(renders.iter().filter(|r| r.selected).count(), 1);
    // 點一般實體清掉實例選取
    app.click_solid_hit(hit(&box_id, 0), PickFilter::Auto, false, false);
    assert!(app.selected_instance().is_none());
    assert_eq!(selected(&app), vec![box_id]);
}

#[test]
fn text_tool_arms_then_click_places_anchor_at_hit_point() {
    let mut app = App::new();
    // 用一般實體方塊：文字定位認的是 B-rep 平面，網格物件的顯示面
    // 不分面、inspect_face 判非平面，點了只會提示改點平面
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let mesh_id = app.selection().first().cloned().expect("放置後應自動選取");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    let bbox = app.bbox_for_ids(None).expect("方塊外框");
    let (cx, cy, top) = ((bbox.min[0] + bbox.max[0]) / 2.0, (bbox.min[1] + bbox.max[1]) / 2.0, bbox.max[2]);

    // 按文字工具先進入待定位，不直接開面板
    app.arm_or_start(crate::input::Armed::Text);
    assert_eq!(app.input.armed, Some(crate::input::Armed::Text));
    assert!(app.feature_session.is_none());

    // 點頂面偏心位置：錨點是射線命中點，不是面中心
    app.text_place_click(Vec3::new((cx + 3.0) as f32, (cy - 4.0) as f32, 50.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    assert_eq!(app.input.armed, None);
    let fs = app.feature_session.as_ref().expect("點面後應開文字面板");
    let FeatureKind::TextExtrude { t, host_id, anchor_world, normal_world } = &fs.kind else {
        panic!("應為文字特徵");
    };
    assert!((*anchor_world - Vec3::new((cx + 3.0) as f32, (cy - 4.0) as f32, top as f32)).length() < 1e-4, "{anchor_world:?}");
    assert!((*normal_world - Vec3::Z).length() < 1e-4);
    assert_eq!(host_id.as_deref(), Some(mesh_id.as_str()));
    assert!((t.p[0] - (cx + 3.0)).abs() < 1e-6 && (t.p[1] - (cy - 4.0)).abs() < 1e-6 && (t.p[2] - top).abs() < 1e-6);
    // 20mm 小面：預設字高依面尺寸縮小，不再是 20
    let size: f64 = fs.text_size_buf.parse().unwrap();
    assert!(size < 5.0, "小面自動字高 {size}");

    // 面板開啟中再點面：錨點移位
    app.feature_click(Vec3::new((cx - 5.0) as f32, (cy + 5.0) as f32, 50.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    let fs = app.feature_session.as_ref().unwrap();
    let FeatureKind::TextExtrude { anchor_world, .. } = &fs.kind else { panic!("應為文字特徵") };
    assert!((*anchor_world - Vec3::new((cx - 5.0) as f32, (cy + 5.0) as f32, top as f32)).length() < 1e-4, "{anchor_world:?}");

    // 手改字高後點空地：落地面、無 host、字高不被自動值覆寫
    let fs = app.feature_session.as_mut().unwrap();
    fs.text_size_auto = false;
    fs.text_size_buf = "12".into();
    app.feature_click(Vec3::new(100.0, 100.0, 50.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    let fs = app.feature_session.as_ref().unwrap();
    let FeatureKind::TextExtrude { host_id, anchor_world, .. } = &fs.kind else { panic!("應為文字特徵") };
    assert!((*anchor_world - Vec3::new(100.0, 100.0, 0.0)).length() < 1e-4, "{anchor_world:?}");
    assert!(host_id.is_none());
    assert_eq!(fs.text_size_buf, "12");
}

#[test]
fn sketch_tool_asks_for_the_plane_first_then_starts_on_it() {
    use crate::input::Armed;
    use crate::sketch_ctrl::SketchTool;
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let box_id = app.selection().first().cloned().expect("放置後應自動選取");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    let bbox = app.bbox_for_ids(None).expect("方塊外框");
    let (cx, cy, top) = ((bbox.min[0] + bbox.max[0]) / 2.0, (bbox.min[1] + bbox.max[1]) / 2.0, bbox.max[2]);

    // 沒選面就按草圖工具：先待選面，不直接進草圖
    app.arm_or_start(Armed::SketchPlane(SketchTool::Rect));
    assert_eq!(app.input.armed, Some(Armed::SketchPlane(SketchTool::Rect)));
    assert!(app.sketch_session.is_none());

    // 點實體頂面：草圖畫在那個面上（高度 = 頂面），套用先前選的矩形工具
    app.sketch_plane_click(Vec3::new((cx + 3.0) as f32, (cy - 4.0) as f32, 50.0), Vec3::NEG_Z, SketchTool::Rect, 0.0, 0.0, 0.0, W, H);
    assert_eq!(app.input.armed, None);
    let ss = app.sketch_session.as_ref().expect("點面後應進入草圖");
    assert_eq!(ss.tool, SketchTool::Rect);
    let world = app.doc().world_of(&ss.sketch_id).expect("草圖矩陣");
    assert!((world.transform_point3(glam::DVec3::ZERO).z - top).abs() < 1e-6);
    assert!((world.transform_vector3(glam::DVec3::Z) - glam::DVec3::Z).length() < 1e-6);
    let Some(SceneNode::Sketch(sk)) = app.doc().find(&ss.sketch_id) else { panic!("應為草圖") };
    assert_eq!(sk.host_id.as_deref(), Some(box_id.as_str()));

    // 點空白處：用水平面（Z = 0），沒有宿主
    app.sketch_session = None;
    app.arm_or_start(Armed::SketchPlane(SketchTool::Circle));
    app.sketch_plane_click(Vec3::new((cx + 500.0) as f32, cy as f32, 50.0), Vec3::NEG_Z, SketchTool::Circle, 0.0, 0.0, 0.0, W, H);
    let ss = app.sketch_session.as_ref().expect("點空白處應進入水平面草圖");
    assert_eq!(ss.tool, SketchTool::Circle);
    let world = app.doc().world_of(&ss.sketch_id).expect("草圖矩陣");
    assert!(world.transform_point3(glam::DVec3::ZERO).z.abs() < 1e-6);
    let Some(SceneNode::Sketch(sk)) = app.doc().find(&ss.sketch_id) else { panic!("應為草圖") };
    assert!(sk.host_id.is_none());

    // 選正面／側面：點空白處畫在垂直的預設平面上
    use crate::input::SketchPlaneChoice;
    for (choice, normal, x_axis, y_axis) in [
        (SketchPlaneChoice::Front, glam::DVec3::NEG_Y, glam::DVec3::X, glam::DVec3::Z),
        (SketchPlaneChoice::Side, glam::DVec3::X, glam::DVec3::Y, glam::DVec3::Z),
    ] {
        app.sketch_session = None;
        app.arm_or_start(Armed::SketchPlane(SketchTool::Rect));
        app.input.sketch_plane = choice;
        app.sketch_plane_click(Vec3::new((cx + 500.0) as f32, cy as f32, 50.0), Vec3::NEG_Z, SketchTool::Rect, 0.0, 0.0, 0.0, W, H);
        let ss = app.sketch_session.as_ref().expect("點空白處應進入垂直平面草圖");
        let world = app.doc().world_of(&ss.sketch_id).expect("草圖矩陣");
        assert!((world.transform_vector3(glam::DVec3::Z) - normal).length() < 1e-6, "{choice:?} 法向");
        assert!((world.transform_vector3(glam::DVec3::X) - x_axis).length() < 1e-6, "{choice:?} X 軸");
        assert!((world.transform_vector3(glam::DVec3::Y) - y_axis).length() < 1e-6, "{choice:?} Y 軸");
    }
}

#[test]
fn text_anchor_snaps_to_the_face_corner_near_the_click() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    let bbox = app.bbox_for_ids(None).expect("方塊外框");
    let corner = Vec3::new(bbox.max[0] as f32, bbox.max[1] as f32, bbox.max[2] as f32);
    // 頂面一個角點：點在它附近幾個像素外，錨點應吸到角點
    let s = app.camera.world_to_screen(corner, W, H).expect("角點應在畫面內");
    let (x, y) = (s[0] - 4.0, s[1] + 3.0);
    let (orig, dir) = app.camera.ray_from_screen(x, y, W, H);
    app.arm_or_start(crate::input::Armed::Text);
    app.text_place_click(orig, dir, x, y, W, H);
    let fs = app.feature_session.as_ref().expect("點面後應開文字面板");
    let FeatureKind::TextExtrude { anchor_world, .. } = &fs.kind else { panic!("應為文字特徵") };
    assert!((*anchor_world - corner).length() < 1e-3, "錨點 {anchor_world:?} 應吸到角點 {corner:?}");
}

#[test]
fn snapping_a_sphere_onto_a_box_face_centers_it_on_the_face() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let box_id = app.selection().first().cloned().expect("方塊");
    app.exec(Command::AddPrim {
        kind: PrimKind::Sphere,
        params: Default::default(),
        t: Transform { p: [200.0, 200.0, 0.0], ..Transform::default() },
    });
    let ball_id = app.selection().first().cloned().expect("球");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    let box_bb = app.bbox_for_ids(Some(&[box_id.clone()])).expect("方塊外框");
    let ball_bb = app.bbox_for_ids(Some(&[ball_id.clone()])).expect("球外框");
    let radius = (ball_bb.max[0] - ball_bb.min[0]) / 2.0;
    let ball_c = [(ball_bb.min[0] + ball_bb.max[0]) / 2.0, (ball_bb.min[1] + ball_bb.max[1]) / 2.0];
    let (bx, by, top) = ((box_bb.min[0] + box_bb.max[0]) / 2.0, (box_bb.min[1] + box_bb.max[1]) / 2.0, box_bb.max[2]);

    app.toggle_snap_face();
    // 先點球（曲面），再點方塊頂面偏離中心、靠近邊的位置：球仍要疊在頂面中心
    app.snap_click(Vec3::new(ball_c[0] as f32, ball_c[1] as f32, 500.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    app.snap_click(Vec3::new((bx + 8.0) as f32, (by - 8.0) as f32, 500.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    let bb = app.bbox_for_ids(Some(&[ball_id])).expect("貼齊後的球外框");
    let (cx, cy) = ((bb.min[0] + bb.max[0]) / 2.0, (bb.min[1] + bb.max[1]) / 2.0);
    assert!((cx - bx).abs() < 0.5 && (cy - by).abs() < 0.5, "球心 ({cx}, {cy}) 應在頂面中心 ({bx}, {by})");
    assert!((bb.min[2] - top).abs() < 0.5, "球底 {} 應貼在頂面高度 {top}", bb.min[2]);
    assert!(((bb.max[0] - bb.min[0]) / 2.0 - radius).abs() < 0.5, "球大小不該變");
}

#[test]
fn snapping_a_cylinder_side_onto_a_box_face_aligns_centers_and_touches() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    fill_display_meshes(&mut app);
    app.exec(Command::AddPrim {
        kind: PrimKind::Cylinder,
        params: Default::default(),
        t: Transform { p: [100.0, 0.0, 0.0], ..Transform::default() },
    });
    let cyl_id = app.selection().first().cloned().expect("圓柱");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    let cyl_before = app.bbox_for_ids(Some(&[cyl_id.clone()])).expect("圓柱外框");
    let (cy_c, cz_c) = ((cyl_before.min[1] + cyl_before.max[1]) / 2.0, (cyl_before.min[2] + cyl_before.max[2]) / 2.0);
    let box_bb = {
        let all = app.bbox_for_ids(None).expect("外框");
        all
    };
    let _ = box_bb;

    app.toggle_snap_face();
    // 第一步點圓柱側面（朝 -X 的那一側），第二步點方塊 +X 面偏離中心的位置
    app.snap_click(Vec3::new(50.0, cy_c as f32, cz_c as f32), Vec3::X, 0.0, 0.0, W, H);
    app.snap_click(Vec3::new(50.0, 3.0, (cz_c + 2.0) as f32), Vec3::NEG_X, 0.0, 0.0, W, H);
    let bb = app.bbox_for_ids(Some(&[cyl_id])).expect("貼齊後的圓柱外框");
    // 方塊 +X 面在 x = 10：圓柱側面切在這個平面上（只在外側），柱軸中心正對面中心 (y = 0)
    assert!((bb.min[0] - 10.0).abs() < 0.5, "圓柱最近點 {} 應貼在 x = 10", bb.min[0]);
    assert!(((bb.min[1] + bb.max[1]) / 2.0).abs() < 0.5, "柱心 y 應對到面中心 0");
    assert!(((bb.min[2] + bb.max[2]) / 2.0 - cz_c).abs() < 0.5, "柱心高度應對到面中心");
}

/// 方塊（0,0 為中心、頂面 z = 20）加一個放在遠處的曲面體，回傳曲面體 id。
fn box_and_far_body(kind: PrimKind) -> (App, String) {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    app.exec(Command::AddPrim { kind, params: Default::default(), t: Transform { p: [100.0, 0.0, 0.0], ..Transform::default() } });
    let id = app.selection().first().cloned().expect("曲面體");
    fill_display_meshes(&mut app);
    app.selection_mut().clear();
    (app, id)
}

#[test]
fn snapping_a_hemisphere_dome_puts_the_dome_tip_on_the_face_center_upright() {
    let (mut app, id) = box_and_far_body(PrimKind::Hemisphere);
    let before = app.bbox_for_ids(Some(&[id.clone()])).expect("外框");
    let top = app.bbox_for_ids(None).map(|b| b.max[2]).unwrap_or(0.0).min(20.0);
    app.toggle_snap_face();
    // 點圓頂偏離頂點的位置（法向是歪的）；再點方塊頂面偏離中心處
    app.snap_click(Vec3::new(104.0, 2.0, 80.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    app.snap_click(Vec3::new(6.0, -5.0, 80.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    let bb = app.bbox_for_ids(Some(&[id])).expect("貼齊後外框");
    let height = before.max[2] - before.min[2];
    // 圓頂朝下：頂點切在方塊頂面（z = 20），圓盤朝上、軸線垂直；中心對到面中心
    assert!((bb.min[2] - top).abs() < 0.6, "圓頂頂點 {} 應貼在 {top}", bb.min[2]);
    assert!((bb.max[2] - bb.min[2] - height).abs() < 0.6, "高度應維持 {height}，實際 {}", bb.max[2] - bb.min[2]);
    assert!(((bb.min[0] + bb.max[0]) / 2.0).abs() < 0.6 && ((bb.min[1] + bb.max[1]) / 2.0).abs() < 0.6, "中心應在面中心");
}

#[test]
fn snapping_a_cone_side_lays_the_clicked_side_flat_on_the_face() {
    let (mut app, id) = box_and_far_body(PrimKind::Cone);
    let before = app.bbox_for_ids(Some(&[id.clone()])).expect("外框");
    let mid = (before.min[2] + before.max[2]) as f32 / 2.0;
    app.toggle_snap_face();
    // 點圓錐側面（朝 -X 那一側的母線），再點方塊頂面偏離中心處：點到的那一面貼在頂面上，不是錐尖
    app.snap_click(Vec3::new(50.0, 0.0, mid), Vec3::X, 0.0, 0.0, W, H);
    app.snap_click(Vec3::new(6.0, -5.0, 80.0), Vec3::NEG_Z, 0.0, 0.0, W, H);
    let bb = app.bbox_for_ids(Some(&[id])).expect("貼齊後外框");
    assert!((bb.min[2] - 20.0).abs() < 0.6, "圓錐最低處 {} 應切在頂面 z = 20", bb.min[2]);
    // 躺下來了：高度不是原本直立的高度；而且中心被拉到面中心附近，不會留在遠處
    assert!(((bb.max[2] - bb.min[2]) - (before.max[2] - before.min[2])).abs() > 1.0, "圓錐應該側躺，不是直立");
    let cx = (bb.min[0] + bb.max[0]) / 2.0;
    assert!(cx.abs() < 25.0, "圓錐應移到方塊上方附近，實際中心 x = {cx}");
}

/// 從點的外側垂直往它看的射線（讓端點拾取的遮擋判斷成立）與它在畫面上的位置。
fn ray_at(app: &App, p: Vec3, from: Vec3) -> (Vec3, Vec3, f32, f32) {
    let sp = app.camera.world_to_screen(p, W, H).expect("點要在畫面內");
    (p + from * 50.0, -from, sp[0], sp[1])
}

#[test]
fn snapping_a_cone_tip_vertex_onto_a_box_corner_only_translates() {
    let (mut app, id) = box_and_far_body(PrimKind::Cone);
    let before = app.bbox_for_ids(Some(&[id.clone()])).expect("外框");
    let tip = Vec3::new(
        ((before.min[0] + before.max[0]) / 2.0) as f32,
        ((before.min[1] + before.max[1]) / 2.0) as f32,
        before.max[2] as f32,
    );
    app.toggle_snap_face();
    let (o, d, x, y) = ray_at(&app, tip, Vec3::Z);
    app.snap_click(o, d, x, y, W, H);
    // 目標：方塊頂面角點 (10, 10, 20)
    let (o, d, x, y) = ray_at(&app, Vec3::new(10.0, 10.0, 20.0), Vec3::Z);
    app.snap_click(o, d, x, y, W, H);
    let bb = app.bbox_for_ids(Some(&[id])).expect("貼齊後外框");
    // 只平移：尺寸不變，錐尖（原本在外框頂端）落在角點
    assert!(((bb.max[2] - bb.min[2]) - (before.max[2] - before.min[2])).abs() < 1e-6, "只能平移，不能旋轉");
    let (cx, cy) = ((bb.min[0] + bb.max[0]) / 2.0, (bb.min[1] + bb.max[1]) / 2.0);
    assert!((cx - 10.0).abs() < 1e-3 && (cy - 10.0).abs() < 1e-3, "錐尖應在角點 (10, 10)，實際 ({cx}, {cy})");
    assert!((bb.max[2] - 20.0).abs() < 1e-3, "錐尖高度應在 20，實際 {}", bb.max[2]);
}

#[test]
fn snapping_a_cone_tip_vertex_onto_a_face_puts_it_on_the_face_center() {
    let (mut app, id) = box_and_far_body(PrimKind::Cone);
    let before = app.bbox_for_ids(Some(&[id.clone()])).expect("外框");
    let tip = Vec3::new(
        ((before.min[0] + before.max[0]) / 2.0) as f32,
        ((before.min[1] + before.max[1]) / 2.0) as f32,
        before.max[2] as f32,
    );
    app.toggle_snap_face();
    let (o, d, x, y) = ray_at(&app, tip, Vec3::Z);
    app.snap_click(o, d, x, y, W, H);
    // 目標：方塊頂面中央偏一點（遠離任何角點與邊中點），沒有特徵點時取面中心
    let target = Vec3::new(2.0, 3.0, 20.0);
    let sp = app.camera.world_to_screen(target, W, H).expect("畫面內");
    app.snap_click(target + Vec3::Z * 50.0, Vec3::NEG_Z, sp[0], sp[1], W, H);
    let bb = app.bbox_for_ids(Some(&[id])).expect("貼齊後外框");
    assert!(((bb.max[2] - bb.min[2]) - (before.max[2] - before.min[2])).abs() < 1e-6, "端點對面只平移");
    assert!((bb.max[2] - 20.0).abs() < 1e-3, "錐尖應貼在頂面，實際 {}", bb.max[2]);
    let (cx, cy) = ((bb.min[0] + bb.max[0]) / 2.0, (bb.min[1] + bb.max[1]) / 2.0);
    assert!(cx.abs() < 3.5 && cy.abs() < 4.5, "錐尖應落在頂面中央附近，實際 ({cx}, {cy})");
}

#[test]
fn dragging_the_gizmo_center_ball_sets_the_pivot_that_rotation_uses() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    fill_display_meshes(&mut app);
    let ids = app.selection().clone();
    assert_eq!(ids.len(), 1);
    let before = app.gizmo_base_center();
    assert!((before.z - 10.0).abs() < 1e-3, "預設中心在物體外框中心");

    // 拖中心球到方塊的一個角（10, 10, 0）
    let corner = glam::DVec3::new(10.0, 10.0, 0.0);
    app.gizmo.begin_drag(
        viewport::gizmo::GizmoHandle::Pivot,
        &app.camera,
        before.as_dvec3(),
        None,
        100.0,
        100.0,
        W,
        H,
        ids.clone(),
        Default::default(),
    );
    app.gizmo.update_drag(&app.camera, 200.0, 200.0, W, H, Default::default(), &app.snap.cfg, &[]);
    app.gizmo.set_pivot_target(Some(corner));
    assert!(app.gizmo.end_drag(app.doc_rev).is_none(), "移動中心球不產生文件指令");
    assert!((app.gizmo_base_center().as_dvec3() - corner).length() < 1e-4, "Gizmo 中心應該在角點");

    // 繞這個中心轉 90°：中心 (0,0) 繞 (10,10) 轉到 (20,0)，角點自己不動
    let pivot = app.gizmo_base_center().as_dvec3().to_array();
    app.exec_gizmo(Command::Rotate { ids: ids.clone(), axis: [0.0, 0.0, 1.0], angle_deg: 90.0, pivot });
    let bb = app.bbox_for_ids(Some(&ids)).expect("轉後外框");
    let (cx, cy) = ((bb.min[0] + bb.max[0]) / 2.0, (bb.min[1] + bb.max[1]) / 2.0);
    assert!((cx - 20.0).abs() < 0.01 && cy.abs() < 0.01, "方塊中心應轉到 (20, 0)，實際 ({cx}, {cy})");
    assert!((app.gizmo_base_center().as_dvec3() - corner).length() < 1e-4, "轉完後中心仍在角點");

    // 沿 X 移動 5：中心跟著物體走
    app.exec_gizmo(Command::Translate { ids: ids.clone(), delta: [5.0, 0.0, 0.0] });
    assert!((app.gizmo_base_center().as_dvec3() - (corner + glam::DVec3::new(5.0, 0.0, 0.0))).length() < 1e-4);

    // 點一下中心球（沒拖）：還原到物體中心
    app.gizmo.begin_drag(
        viewport::gizmo::GizmoHandle::Pivot,
        &app.camera,
        app.gizmo_base_center().as_dvec3(),
        None,
        100.0,
        100.0,
        W,
        H,
        ids.clone(),
        Default::default(),
    );
    assert!(app.gizmo.end_drag(app.doc_rev).is_none());
    let center = app.gizmo_base_center();
    assert!((center.x - 25.0).abs() < 0.01 && center.y.abs() < 0.01, "還原後應是物體外框中心，實際 {center:?}");
}

#[test]
fn gizmo_pivot_drag_snaps_to_a_vertex_then_a_face_center() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    fill_display_meshes(&mut app);
    // 游標在方塊頂面角點 (10, 10, 20) 附近 4 像素：吸到角點
    let corner = Vec3::new(10.0, 10.0, 20.0);
    let sp = app.camera.world_to_screen(corner, W, H).expect("畫面內");
    let p = app.pivot_drag_point(corner + Vec3::Z * 50.0, Vec3::NEG_Z, sp[0] + 4.0, sp[1], W, H, false).expect("應有位置");
    assert!((p - corner).length() < 1e-3, "應吸到角點，實際 {p:?}");
    assert!(app.face_snap_hover_for_tests(), "要有吸附標記");
    // 按住 Alt 不吸附：取射線打到的表面點，不是角點
    let q = app.pivot_drag_point(Vec3::new(2.0, 3.0, 70.0), Vec3::NEG_Z, sp[0] + 4.0, sp[1], W, H, true).expect("表面點");
    assert!((q - Vec3::new(2.0, 3.0, 20.0)).length() < 1e-3, "Alt 時取表面點，實際 {q:?}");
}

#[test]
fn gizmo_pivot_drag_snaps_to_sketch_line_crossing_and_midpoint() {
    let mut app = App::new();
    // 水平面上的草圖：兩條交叉的線，交叉點在 (0, 0, 0)，端點 (±20, 0)、(0, ±20)
    let line = |id: &str, a: [f64; 2], b: [f64; 2]| geom::SketchEntity::Line { id: id.to_owned(), a, b };
    app.exec(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: vec![line("l1", [-20.0, 0.0], [20.0, 0.0]), line("l2", [0.0, -20.0], [0.0, 20.0])],
    });
    // 交叉點（也是兩條線的中點）：游標在它附近 5 像素
    let cross = Vec3::ZERO;
    let sp = app.camera.world_to_screen(cross, W, H).expect("畫面內");
    let p = app.pivot_drag_point(cross + Vec3::Z * 50.0, Vec3::NEG_Z, sp[0] + 5.0, sp[1], W, H, false).expect("應有位置");
    assert!((p - cross).length() < 1e-3, "應吸到交叉點，實際 {p:?}");
    // 端點 (20, 0, 0)
    let end = Vec3::new(20.0, 0.0, 0.0);
    let sp = app.camera.world_to_screen(end, W, H).expect("畫面內");
    let p = app.pivot_drag_point(end + Vec3::Z * 50.0, Vec3::NEG_Z, sp[0] + 3.0, sp[1] + 2.0, W, H, false).expect("應有位置");
    assert!((p - end).length() < 1e-3, "應吸到端點，實際 {p:?}");
    // 按住 Alt 不吸附：沒有實體可打，回 None
    assert!(app.pivot_drag_point(end + Vec3::Z * 50.0, Vec3::NEG_Z, sp[0], sp[1], W, H, true).is_none());
}

#[test]
fn moving_a_box_along_an_axis_snaps_its_corner_to_a_sketch_line_end() {
    let mut app = App::new();
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let ids = app.selection().clone();
    fill_display_meshes(&mut app);
    // 方塊角 (10, -10, 0) 沿 X 移動時，會碰到地面上的線端點 (40, -10, 0)
    let line = geom::SketchEntity::Line { id: "l1".to_owned(), a: [40.0, -10.0], b: [80.0, -10.0] };
    app.exec(Command::AddSketch { t: Transform::default(), host_id: None, name: None, entities: vec![line] });
    *app.selection_mut() = ids.clone();
    let center = app.gizmo_base_center();
    let (src, dst) = app.gizmo_snap_sets(&ids);
    assert!(!src.is_empty() && !dst.is_empty(), "來源與目標特徵點都要有");

    let at = |x: f32| app.camera.world_to_screen(center + Vec3::X * x, W, H).expect("畫面內");
    let (s0, s1) = (at(0.0), at(28.5));
    app.gizmo.begin_drag(
        viewport::gizmo::GizmoHandle::Move(0),
        &app.camera,
        center.as_dvec3(),
        None,
        s0[0],
        s0[1],
        W,
        H,
        ids,
        Default::default(),
    );
    app.gizmo.set_snap_sets(src, dst);
    app.gizmo.update_drag(&app.camera, s1[0], s1[1], W, H, Default::default(), &app.snap.cfg, &[]);
    let d = app.gizmo.drag.as_ref().expect("拖拉中");
    assert!((d.delta_vec[0] - 30.0).abs() < 1e-3, "應吸到線端點，位移 30，實際 {:?}", d.delta_vec);
    let t = d.feature_snap.expect("要有吸附標記");
    assert!((t.point - Vec3::new(40.0, -10.0, 0.0)).length() < 1e-3, "目標點應是線端點，實際 {:?}", t.point);

    // 按住 Alt 不吸附：維持游標算出的位移
    app.gizmo.update_drag(&app.camera, s1[0], s1[1], W, H, DragMods { alt: true, shift: false, copy: false }, &app.snap.cfg, &[]);
    let d = app.gizmo.drag.as_ref().expect("拖拉中");
    assert!((d.delta_vec[0] - 28.5).abs() < 0.05 && d.feature_snap.is_none(), "Alt 不吸附，實際 {:?}", d.delta_vec);
}

#[test]
fn moving_a_box_snaps_its_edge_midpoint_to_another_solid_edge_midpoint() {
    let mut app = App::new();
    // 固定的方塊（邊長 20，x 從 -10 到 10）與遠處一個要拖的方塊
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform { p: [60.0, 0.0, 0.0], ..Transform::default() } });
    let ids = app.selection().clone();
    fill_display_meshes(&mut app);
    let (src, dst) = app.gizmo_snap_sets(&ids);
    let has_mid = |v: &[Vec3], p: Vec3| v.iter().any(|q| (*q - p).length() < 1e-3);
    // 被拖方塊（x 50..70）頂面朝 -X 那條邊的中點 (50, 0, 20)；固定方塊的對應邊中點 (10, 0, 20)
    assert!(has_mid(&src, Vec3::new(50.0, 0.0, 20.0)), "來源要有直線邊中點");
    assert!(dst.iter().any(|p| p.kind == viewport::facesnap::FaceSnapKind::Midpoint && (p.point - Vec3::new(10.0, 0.0, 20.0)).length() < 1e-3), "目標要有直線邊中點");
}
