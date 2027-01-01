//! 剖面顯示貼齊實體的面時的裁切。
use super::*;

/// x = 10 上的一片三角形，法線朝 `nx`，接一條同平面的框線。
fn face_at_ten(nx: f32) -> DisplayMesh {
    DisplayMesh {
        positions: vec![10.0, 0.0, 0.0, 10.0, 5.0, 0.0, 10.0, 0.0, 5.0],
        normals: [nx, 0.0, 0.0].repeat(3),
        uv: Vec::new(),
        indices: vec![0, 1, 2],
        faces: Vec::new(),
        edges: vec![10.0, 0.0, 0.0, 10.0, 5.0, 0.0],
        edge_ranges: Vec::new(),
        volume: 0.0,
        bbox: BBox::default(),
    }
}

#[test]
fn only_the_face_of_the_kept_side_stays() {
    let top = clip_mesh(&face_at_ten(1.0), &DMat4::IDENTITY, 0, 10.0);
    assert_eq!((top.indices.len(), top.edges.len()), (3, 6));
    let bottom = clip_mesh(&face_at_ten(-1.0), &DMat4::IDENTITY, 0, 10.0);
    assert!(bottom.indices.is_empty() && bottom.edges.is_empty());
}

/// 剖面在 `z` 時重切一次，回傳（目前的 key, 要移除的 key）。
fn refresh(state: &mut AnalysisState, meshes: &HashMap<String, DisplayMesh>, z: f64) -> (String, Vec<String>) {
    state.section_view = true;
    state.section_axis = 0;
    state.section_z = z;
    let (doc, i18n) = (Doc::default(), I18n::new("zh-TW"));
    let mut exits = Vec::new();
    let flats = vec![("s_1".to_owned(), "face".to_owned(), DMat4::IDENTITY)];
    let core = AnalysisCore { doc: &doc, i18n: &i18n, meshes, flats, editing: false };
    AnalysisCtx { state, core, exits: &mut exits }.refresh_section_view();
    let removed = exits
        .iter()
        .filter_map(|e| match e {
            AnalysisExit::RemoveMesh(k) => Some(k.clone()),
            _ => None,
        })
        .collect();
    (state.clipped["s_1"].clone(), removed)
}

#[test]
fn moving_the_plane_gives_the_cut_a_new_key() {
    let meshes = HashMap::from([("face".to_owned(), face_at_ten(1.0))]);
    let mut state = AnalysisState::default();
    let (first, removed) = refresh(&mut state, &meshes, 5.0);
    assert!(removed.is_empty());
    let (same, removed) = refresh(&mut state, &meshes, 5.0);
    assert!(same == first && removed.is_empty(), "位置沒變不重切");
    let (second, removed) = refresh(&mut state, &meshes, 12.0);
    assert_ne!(second, first);
    assert_eq!(removed, vec![first]);
}

#[test]
fn a_typed_position_is_not_pulled_back_to_the_range() {
    let ctx = egui::Context::default();
    let mut z = 54.0;
    let mut frame = |events: Vec<egui::Event>| {
        let input = egui::RawInput { events, ..Default::default() };
        let mut center = egui::Pos2::ZERO;
        let mut out = ctx.run_ui(input, |ui| {
            center = position_field(ui, &mut z, 54.0, 114.0).rect.center();
            position_slider(ui, &mut z, 54.0, 114.0);
        });
        out.textures_delta.clear();
        (center, z)
    };
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![]);
    let (at, _) = frame(vec![]);
    frame(vec![egui::Event::PointerMoved(at)]);
    frame(vec![press(at, true)]);
    frame(vec![press(at, false)]);
    frame(vec![]);
    frame(vec![egui::Event::Text("9".into())]);
    let (_, typed) = frame(vec![egui::Event::Text("4".into())]);
    assert_eq!(typed, 94.0);
    // 打完離開欄位，超出範圍的才拉回來
    frame(vec![egui::Event::Text("0".into())]);
    let away = egui::pos2(9000.0, 9000.0);
    frame(vec![egui::Event::PointerMoved(away), press(away, true)]);
    frame(vec![press(away, false)]);
    let (_, left) = frame(vec![]);
    assert_eq!(left, 114.0);
}
