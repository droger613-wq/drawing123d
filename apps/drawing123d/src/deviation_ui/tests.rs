use super::*;
use viewport::deviation::compare;
use crate::App;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use glam::{DMat4, DVec3};
use session::Command;

fn box_mesh() -> geom::WeldedMesh {
    let path = format!("{}/../../tests/fixtures/mesh-samples/box_hole_40x40x10_d10.stl", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).unwrap();
    geom::stl::weld_mesh(&geom::stl::parse_stl_any(&bytes).unwrap(), 1e-4)
}

fn display(mesh: &geom::WeldedMesh) -> geom::DisplayMesh {
    geom::DisplayMesh {
        positions: mesh.positions.clone(),
        normals: vec![0.0; mesh.positions.len()],
        uv: Vec::new(),
        indices: mesh.indices.clone(),
        faces: Vec::new(),
        edges: Vec::new(),
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: Default::default(),
    }
}

#[test]
fn identical_shapes_have_no_deviation() {
    let mesh = box_mesh();
    let d = compare(&mesh, &DMat4::IDENTITY, &[(&display(&mesh), DMat4::IDENTITY)]).ok().expect("應能比對");
    assert!(d.max < 1e-3, "{}", d.max);
    assert!(d.missing_max < 1e-3, "{}", d.missing_max);
    assert!(d.within(0.01) > 0.999);
    assert!(d.patches.len() > mesh.indices.len() / 3, "大面要細分才看得出分布");
}

#[test]
fn an_offset_is_measured_in_millimetres() {
    let mesh = box_mesh();
    let up = DMat4::from_translation(DVec3::new(0.0, 0.0, 0.5));
    let d = compare(&mesh, &DMat4::IDENTITY, &[(&display(&mesh), up)]).ok().expect("應能比對");
    assert!((d.max - 0.5).abs() < 1e-3, "{}", d.max);
    assert!((d.missing_max - 0.5).abs() < 1e-3, "{}", d.missing_max);
    // 頂面與底面偏 0.5，側面大部分仍貼著
    let within = d.within(0.1);
    assert!(within > 0.0 && within < 0.9, "{within}");
}

#[test]
fn far_apart_objects_are_refused() {
    let mesh = box_mesh();
    let far = DMat4::from_translation(DVec3::new(500.0, 0.0, 0.0));
    let out = compare(&mesh, &DMat4::IDENTITY, &[(&display(&mesh), far)]);
    assert_eq!(out.err(), Some(DeviationError::Apart));
}

#[test]
fn colour_bands_follow_the_tolerance() {
    assert_eq!([0.05, 0.1, 0.15, 0.3, 0.5].map(|d| band(d, 0.1)), [0, 0, 1, 2, 3]);
}

#[test]
fn window_explains_what_to_select_and_leaves_the_document_alone() {
    let mut app = App::new();
    let mesh = box_mesh();
    let data = geom::encode_mesh_b64(&mesh);
    let hash = geom::hash_text(&data);
    app.exec(Command::AddMesh { data, hash, name: "box".to_owned() });
    let before = app.doc().to_project_json().unwrap();
    app.toggle_deviation();
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .allow_missing_glyphs()
        .with_context_setup(ui_kit::configure_style_and_fonts)
        .build_ui_state(
            |ui, app: &mut App| {
                let ctx = ui.ctx().clone();
                app.deviation_window_ui(&ctx);
            },
            app,
        );
    h.run_steps(3);
    assert!(h.query_by_label("請選取兩個物件：原始網格，以及要比對的實體").is_some());
    assert_eq!(h.state().doc().to_project_json().unwrap(), before);
}
