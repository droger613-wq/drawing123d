//! P5R-13A：網格與實體同時選取（框選、Shift／Ctrl 加選）的回歸測試。
//!
//! 不經過 3D 視口，直接呼叫 `scene_drag_*` 與點選實體的處理；顯示用網格在實機由背景工作緒產生，
//! 測試改用核心直接產生再放進 `app.meshes`。

use super::*;
use drawing123d_engine::direct::OcctManifoldKernel;
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{encode_mesh_b64, hash_text, PrimKind, Transform, WeldedMesh};
use kernel_api::GeometryKernel;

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
fn fill_display_meshes(app: &mut App) {
    let mut kernel = OcctManifoldKernel::new();
    for flat in app.session.doc.flatten(false) {
        let dm = kernel.mesh(&flat.geom).expect("產生顯示網格").mesh;
        app.meshes.insert(geom_key(&flat.geom), dm);
    }
}

fn add_mesh(app: &mut App, mesh: &WeldedMesh, name: &str) -> String {
    let data = encode_mesh_b64(mesh);
    app.exec(Command::AddMesh { hash: hash_text(&data), data, name: name.into() });
    app.session.selection.first().cloned().expect("匯入後應自動選取")
}

/// 文件裡放一個網格物件和一個重疊的方塊，並補上顯示用網格。回傳 (App, 網格 id, 方塊 id)。
fn app_with_mesh_and_box() -> (App, String, String) {
    let mut app = App::new();
    let mesh_id = add_mesh(&mut app, &cube_mesh(), "網格");
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let box_id = app.session.selection.first().cloned().expect("放置後應自動選取");
    fill_display_meshes(&mut app);
    app.session.selection.clear();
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
    let mut v = app.session.selection.clone();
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
    app.scene_drag_move(W - 2.0, H - 2.0, W, H, false);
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
    app.session.selection.clear();

    // 獨立算出實際輪廓：把每個顯示頂點投影到畫面
    let mut outline = egui::Rect::NOTHING;
    for flat in app.session.doc.flatten(false) {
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
    app.scene_drag_move(to.x, to.y, W, H, false);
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
    let box_id = app.session.selection.first().cloned().expect("放置後應自動選取");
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
    let asm_id = app.session.selection.first().cloned().expect("匯入後應自動選取組裝");
    let inst_id = app.session.doc.assembly(&asm_id).expect("組裝節點").instances[1].id.clone();
    // 組裝實例的 PickHit：solid_id 是 instance id、top_id 是組裝 id
    let mut h = hit(&inst_id, 0);
    h.top_id = asm_id.clone();
    app.click_solid_hit(h, PickFilter::Auto, false, false);
    assert_eq!(app.assembly.selected_instance, Some((asm_id.clone(), inst_id)));
    assert_eq!(selected(&app), vec![asm_id]);
    // 只有被選的實例反白（方塊＋兩個實例共 3 個 render instance）
    let renders = app.build_render_instances();
    assert_eq!(renders.iter().filter(|r| r.selected).count(), 1);
    // 點一般實體清掉實例選取
    app.click_solid_hit(hit(&box_id, 0), PickFilter::Auto, false, false);
    assert!(app.assembly.selected_instance.is_none());
    assert_eq!(selected(&app), vec![box_id]);
}

#[test]
fn text_tool_arms_then_click_places_anchor_at_hit_point() {
    let mut app = App::new();
    // 用一般實體方塊：文字定位認的是 B-rep 平面，網格物件的顯示面
    // 不分面、inspect_face 判非平面，點了只會提示改點平面
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    let mesh_id = app.session.selection.first().cloned().expect("放置後應自動選取");
    fill_display_meshes(&mut app);
    app.session.selection.clear();
    let bbox = app.bbox_for_ids(None).expect("方塊外框");
    let (cx, cy, top) = ((bbox.min[0] + bbox.max[0]) / 2.0, (bbox.min[1] + bbox.max[1]) / 2.0, bbox.max[2]);

    // 按文字工具先進入待定位，不直接開面板
    app.arm_or_start(crate::input::Armed::Text);
    assert_eq!(app.input.armed, Some(crate::input::Armed::Text));
    assert!(app.feature_session.is_none());

    // 點頂面偏心位置：錨點是射線命中點，不是面中心
    app.text_place_click(Vec3::new((cx + 3.0) as f32, (cy - 4.0) as f32, 50.0), Vec3::NEG_Z);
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
