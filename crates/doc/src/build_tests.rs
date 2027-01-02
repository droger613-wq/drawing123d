use super::*;
use geom::build::{Roof, RoofKind, Stairs};
use geom::{Geom, Transform};

fn wall(path: &[[f64; 2]], closed: bool) -> Wall {
    Wall { path: path.to_vec(), closed, t: 200.0, h: 3000.0, align: Default::default(), cuts: Vec::new() }
}

fn at(x: f64, y: f64) -> Transform {
    Transform { p: [x, y, 0.0], ..Default::default() }
}

/// 一間 4×3 公尺的房間，第一段牆上有一扇窗。
fn room() -> (Doc, String, String) {
    let mut doc = Doc::default();
    let path = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]];
    let w = doc.add_build(Build::Wall(wall(&path, true)), at(500.0, 0.0)).unwrap();
    let mut id = String::new();
    edit(&mut doc, |doc| {
        let spot = Spot { seg: 0, along: 2000.0, sill: 900.0 };
        id = doc.add_opening(&w, Opening { spot, ..Opening::new(OpeningKind::Window, 1.0) }).unwrap();
    });
    (doc, w, id)
}

fn edit(doc: &mut Doc, change: impl FnOnce(&mut Doc)) {
    let before = doc.build_frames();
    change(doc);
    doc.settle_openings(&before);
}

fn copy(doc: &mut Doc, ids: &[String], by: [f64; 3]) -> Vec<String> {
    let clip = doc.copy_nodes(ids);
    doc.paste(&clip, by)
}

fn cuts(doc: &Doc, wall: &str) -> Vec<Cut> {
    match doc.live_build(wall) {
        Some(Build::Wall(w)) => w.cuts.clone(),
        other => panic!("{other:?}"),
    }
}

fn spots(doc: &Doc, wall: &str) -> Vec<(usize, f64, f64)> {
    cuts(doc, wall).iter().map(|c| (c.spot.seg, c.spot.along.round(), c.spot.sill.round())).collect()
}

fn origin(doc: &Doc, id: &str) -> [f64; 3] {
    doc.world_of(id).unwrap().w_axis.truncate().to_array().map(f64::round)
}

#[test]
fn a_window_cuts_its_wall_and_the_hole_follows_it() {
    let (mut doc, w, id) = room();
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0)]);
    assert_eq!(doc.opening(&id).unwrap().depth, 200.0, "框的深度跟牆一樣");
    edit(&mut doc, |d| d.translate(&[id.clone()], [300.0, 40.0, 100.0]));
    assert_eq!(spots(&doc, &w), [(0, 2300.0, 1000.0)]);
    assert_eq!(origin(&doc, &id), [2800.0, 0.0, 1000.0], "偏離牆面的推回牆裡");
    // 搬到對面的牆：方向反過來的牆，門窗的裡外不變
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, 3000.0, 0.0]));
    assert_eq!(spots(&doc, &w), [(2, 1700.0, 1000.0)]);
    assert!(doc.opening(&id).unwrap().turn);
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, 2000.0, 0.0]));
    assert!(spots(&doc, &w).is_empty() && doc.opening(&id).unwrap().host.is_none(), "離開牆就沒有洞");
    edit(&mut doc, |d| d.translate(&[id.clone()], [0.0, -2000.0, 0.0]));
    assert_eq!(spots(&doc, &w).len(), 1, "放回來又開洞");
    edit(&mut doc, |d| d.remove(&[id.clone()]));
    assert!(spots(&doc, &w).is_empty(), "刪掉就補起來");
}

#[test]
fn windows_follow_a_moved_or_resized_wall() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.rotate(&[w.clone()], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2, [0.0; 3]));
    assert_eq!(origin(&doc, &id), [0.0, 2500.0, 900.0]);
    let Some(Build::Wall(mut new)) = doc.live_build(&w).cloned() else { panic!() };
    (new.t, new.cuts) = (300.0, Vec::new());
    new.set_length(0, 2000.0).unwrap();
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(new.clone())).unwrap());
    assert_eq!(spots(&doc, &w), [(0, 1400.0, 900.0)], "變短了就往回推");
    assert_eq!(doc.opening(&id).unwrap().depth, 300.0);
    new.set_length(0, 1000.0).unwrap();
    new.set_length(1, 1000.0).unwrap();
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(new)).unwrap());
    assert!(spots(&doc, &w).is_empty(), "放不下就不開洞");
    assert!(doc.find(&id).is_some(), "窗還在");
}

#[test]
fn copies_get_their_own_holes() {
    let (mut doc, w, id) = room();
    let mut made = Vec::new();
    edit(&mut doc, |d| made = copy(d, &[w.clone(), id.clone()], [9000.0, 0.0, 0.0]));
    let walls: Vec<&String> = made.iter().filter(|m| doc.live_build(m).is_some()).collect();
    assert_eq!((walls.len(), spots(&doc, walls[0])), (1, vec![(0, 2000.0, 900.0)]));
    assert_eq!(spots(&doc, &w).len(), 1, "原來的牆照舊");
    edit(&mut doc, |d| made = copy(d, &[w.clone()], [0.0, 9000.0, 0.0]));
    assert!(spots(&doc, &made[0]).is_empty(), "只複製牆就沒有洞");
    edit(&mut doc, |d| made = copy(d, &[id.clone()], [-1300.0, 0.0, 0.0]));
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0), (0, 700.0, 900.0)]);
}

#[test]
fn scaling_a_window_changes_its_size() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.find_mut(&id).unwrap().transform_mut().s = [1.5, 1.0, 0.5]);
    let c = &cuts(&doc, &w)[0];
    assert_eq!((c.w.round(), c.h.round()), (1800.0, 600.0));
    assert_eq!(doc.find(&id).unwrap().transform().s, [1.0; 3]);
}

#[test]
fn changing_a_door_keeps_its_parts_painted() {
    let (mut doc, w, _) = room();
    let spot = Spot { seg: 1, along: 1500.0, sill: 0.0 };
    let door = doc.add_opening(&w, Opening { spot, ..Opening::new(OpeningKind::Door, 1.0) }).unwrap();
    let leaf = |d: &Doc| match d.find(&door) {
        Some(SceneNode::Group(g)) => g.children[1].clone(),
        other => panic!("{other:?}"),
    };
    let id = leaf(&doc).id().to_owned();
    let Some(SceneNode::Solid(s)) = doc.find_mut(&id) else { panic!() };
    s.color = "#123456".into();
    let o = Opening { w: 800.0, flip: true, ..doc.opening(&door).unwrap().clone() };
    edit(&mut doc, |d| d.set_opening(&door, o.clone()).unwrap());
    let SceneNode::Solid(s) = leaf(&doc) else { panic!() };
    assert_eq!((s.id, s.color.as_str()), (id, "#123456"));
    assert!(cuts(&doc, &w).iter().any(|c| c.w == 800.0));
    assert!(doc.set_opening(&door, Opening { w: 9000.0, ..o }).is_err());
}

#[test]
fn a_wall_changed_by_other_tools_is_left_alone() {
    let (mut doc, w, id) = room();
    let Some(SceneNode::Solid(s)) = doc.find_mut(&w) else { panic!() };
    let changed = Geom::Fillet { native_ids: false, base: Box::new(s.geom.clone()), edges: vec![1], r: 5.0 };
    s.geom = changed.clone();
    edit(&mut doc, |d| d.translate(&[id.clone()], [300.0, 0.0, 0.0]));
    let Some(SceneNode::Solid(s)) = doc.find(&w) else { panic!() };
    assert_eq!(s.geom, changed);
    assert!(doc.live_build(&w).is_none() && doc.set_build(&w, Build::Wall(wall(&[[0.0, 0.0], [9.0, 0.0]], false))).is_err());
}

#[test]
fn a_door_opened_for_editing_keeps_its_hole() {
    let (mut doc, w, id) = room();
    edit(&mut doc, |d| d.open_group(&id).unwrap());
    assert_eq!(spots(&doc, &w).len(), 1);
    edit(&mut doc, |d| drop(d.close_group()));
    assert_eq!(spots(&doc, &w), [(0, 2000.0, 900.0)]);
}

#[test]
fn walls_and_windows_survive_saving() {
    let (doc, w, id) = room();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":21"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    assert_eq!((spots(&back, &w), back.opening(&id)), (spots(&doc, &w), doc.opening(&id)));
}

#[test]
fn every_building_element_survives_saving() {
    let mut doc = Doc::default();
    let roofs = [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed].map(|kind| Build::Roof(Roof { kind, ..Roof::new(6000.0, 4000.0) }));
    let others = [Build::Wall(wall(&[[0.0, 0.0], [4000.0, 0.0]], false)), Build::Stairs(Stairs::new(3000.0))];
    let made: Vec<_> = roofs.into_iter().chain(others).map(|b| (doc.add_build(b.clone(), at(0.0, 0.0)).unwrap(), b)).collect();
    let json = doc.to_project_json().unwrap();
    // 早期開發版存出來的屋頂（兩個 "kind"）也要打得開
    let old = json.replace(r#""kind":"roof","form":"#, r#""kind":"roof","kind":"#);
    assert_ne!(old, json);
    for text in [json, old] {
        let mut back = Doc::default();
        back.load_data(Doc::parse_project_json(&text).unwrap());
        for (id, build) in &made {
            assert_eq!(back.live_build(id), Some(build));
        }
    }
}

#[test]
fn components_create_numbered_groups_and_survive_saving() {
    let mut doc = Doc::default();
    let s1 = doc.add_component("sofa_3", at(100.0, 200.0), None).unwrap();
    let s2 = doc.add_component("sofa_3", at(400.0, 200.0), None).unwrap();
    let s3 = doc.add_component("sofa_3", at(800.0, 200.0), Some("3-Seat Sofa")).unwrap();
    assert_eq!(doc.find(&s1).unwrap().name(), "三人沙發 1");
    assert_eq!(doc.find(&s2).unwrap().name(), "三人沙發 2");
    assert_eq!(doc.find(&s3).unwrap().name(), "3-Seat Sofa 1");
    let Some(SceneNode::Group(g)) = doc.find(&s1) else { panic!("應為群組") };
    assert!(!g.children.is_empty());
    assert!(g.children.iter().all(|c| matches!(c, SceneNode::Solid(_))));
    let child_count = g.children.len();
    assert!(doc.add_component("no_such_item", at(0.0, 0.0), None).is_err());
    assert!(doc.add_component("door_single", at(0.0, 0.0), None).is_err());

    let json = doc.to_project_json().unwrap();
    assert!(!json.contains("\"version\":21"), "一般家具群組不需升到 v21：{json}");
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let Some(SceneNode::Group(g_back)) = back.find(&s1) else { panic!("讀檔後應為群組") };
    assert_eq!(g_back.name, "三人沙發 1");
    assert_eq!(g_back.children.len(), child_count);
}

fn rect_slab(x0: f64, y0: f64, x1: f64, y1: f64, t: f64, top: bool) -> Slab {
    let pts = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let entities = (0..4)
        .map(|i| geom::SketchEntity::Line { id: format!("l{i}"), a: pts[i], b: pts[(i + 1) % 4] })
        .collect();
    Slab { entities, point: [(x0 + x1) * 0.5, (y0 + y1) * 0.5], t, top, cuts: Vec::new() }
}

fn slab_cuts(doc: &Doc, id: &str) -> Vec<geom::build::SlabCut> {
    match doc.live_build(id) {
        Some(Build::Slab(s)) => s.cuts.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn stairs_cut_only_the_floor_slab_above_and_update_live() {
    let mut doc = Doc::default();
    let mut slab = |z: f64, top: bool| {
        doc.add_build(Build::Slab(rect_slab(0.0, 0.0, 8000.0, 6000.0, 150.0, top)), Transform { p: [0.0, 0.0, z], ..Default::default() })
            .unwrap()
    };
    let (s1, s2, s3) = (slab(0.0, false), slab(3000.0, true), slab(6000.0, true));
    let mut st = String::new();
    edit(&mut doc, |d| {
        st = d.add_build(Build::Stairs(geom::build::Stairs::new(3000.0)), at(2000.0, 1000.0)).unwrap();
    });
    assert!(slab_cuts(&doc, &s1).is_empty(), "一樓樓板不該開孔");
    assert_eq!(slab_cuts(&doc, &s2).len(), 1, "二樓樓板應自動開孔");
    assert!(slab_cuts(&doc, &s3).is_empty(), "三樓樓板不該開孔");

    let before_cut = slab_cuts(&doc, &s2)[0].points[0];
    edit(&mut doc, |d| d.translate(&[st.clone()], [500.0, 200.0, 0.0]));
    let after_cut = slab_cuts(&doc, &s2)[0].points[0];
    assert!((after_cut[0] - before_cut[0] - 500.0).abs() < 1e-6 && (after_cut[1] - before_cut[1] - 200.0).abs() < 1e-6);

    edit(&mut doc, |d| d.rotate(&[st.clone()], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2, [2500.0, 1200.0, 0.0]));
    assert_eq!(slab_cuts(&doc, &s2).len(), 1);

    let Some(Build::Stairs(mut wide)) = doc.live_build(&st).cloned() else { panic!() };
    wide.w = 1400.0;
    edit(&mut doc, |d| d.set_build(&st, Build::Stairs(wide)).unwrap());
    let cut_area = geom::sketch::signed_area_2d(&slab_cuts(&doc, &s2)[0].points).abs();
    assert!((cut_area - 1400.0 * 16.0 * 270.0).abs() < 1.0, "{cut_area}");

    edit(&mut doc, |d| d.remove(&[st.clone()]));
    assert!(slab_cuts(&doc, &s2).is_empty(), "刪樓梯應補回樓板");

    // 先有樓梯、後加樓板也應立即開孔
    let mut s2_new = String::new();
    edit(&mut doc, |d| {
        st = d.add_build(Build::Stairs(geom::build::Stairs::new(3000.0)), at(2000.0, 1000.0)).unwrap();
        s2_new = d.add_build(Build::Slab(rect_slab(0.0, 0.0, 8000.0, 6000.0, 150.0, true)), Transform { p: [0.0, 0.0, 3000.0], ..Default::default() }).unwrap();
    });
    assert_eq!(slab_cuts(&doc, &s2_new).len(), 1);
}

#[test]
fn hosted_roof_follows_wall_and_detaches_on_move_or_delete() {
    let mut doc = Doc::default();
    let rect_path = [[0.0, 0.0], [6000.0, 0.0], [6000.0, 4000.0], [0.0, 4000.0]];
    let w = doc.add_build(Build::Wall(wall(&rect_path, true)), at(0.0, 0.0)).unwrap();
    let Some(Build::Wall(wd)) = doc.live_build(&w) else { panic!() };
    let (mut rf_data, rf_t) = geom::build::Roof::over_wall(wd).unwrap();
    rf_data.host = Some(w.clone());
    let rf = doc.add_build(Build::Roof(rf_data), rf_t).unwrap();

    edit(&mut doc, |d| d.translate(&[w.clone()], [1000.0, 500.0, 0.0]));
    assert_eq!(origin(&doc, &rf), [4000.0, 2500.0, 3000.0]);

    edit(&mut doc, |d| d.rotate(&[w.clone()], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2, [0.0; 3]));
    assert_eq!(origin(&doc, &rf), [-2500.0, 4000.0, 3000.0]);

    let Some(Build::Wall(mut nw)) = doc.live_build(&w).cloned() else { panic!() };
    (nw.h, nw.t) = (3600.0, 250.0);
    nw.set_length(0, 7000.0).unwrap();
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(nw)).unwrap());
    let Some(Build::Roof(nr)) = doc.live_build(&rf) else { panic!() };
    assert!((nr.gable - 250.0).abs() < 1e-6);
    assert!((doc.world_of(&rf).unwrap().w_axis.z - 3600.0).abs() < 1e-6);

    // 改牆為 L 形，屋頂自動長出輪廓
    let l_path = vec![[0.0, 0.0], [6000.0, 0.0], [6000.0, 3000.0], [3000.0, 3000.0], [3000.0, 5000.0], [0.0, 5000.0]];
    let Some(Build::Wall(mut lw)) = doc.live_build(&w).cloned() else { panic!() };
    lw.path = l_path;
    edit(&mut doc, |d| d.set_build(&w, Build::Wall(lw)).unwrap());
    let Some(Build::Roof(lr)) = doc.live_build(&rf) else { panic!() };
    assert_eq!(lr.outline.len(), 6);

    // 一起複製牆與屋頂：複製出的屋頂改掛複製出的牆
    let mut made = Vec::new();
    edit(&mut doc, |d| made = copy(d, &[w.clone(), rf.clone()], [15000.0, 0.0, 0.0]));
    let copied_w = made.iter().find(|id| matches!(doc.live_build(id), Some(Build::Wall(_)))).unwrap();
    let copied_rf = made.iter().find(|id| matches!(doc.live_build(id), Some(Build::Roof(_)))).unwrap();
    let Some(Build::Roof(crf)) = doc.live_build(copied_rf) else { panic!() };
    assert_eq!(crf.host.as_deref(), Some(copied_w.as_str()));

    // 手動移走屋頂後脫鉤
    edit(&mut doc, |d| d.translate(&[rf.clone()], [200.0, 0.0, 0.0]));
    let Some(Build::Roof(detached)) = doc.live_build(&rf) else { panic!() };
    assert!(detached.host.is_none());

    // 刪牆時掛著的屋頂保留但脫鉤
    edit(&mut doc, |d| d.remove(&[copied_w.clone()]));
    let Some(Build::Roof(orphan)) = doc.live_build(copied_rf) else { panic!() };
    assert!(orphan.host.is_none());
}

#[test]
fn stair_slab_overlap_boundary_edge_cases() {
    // Straight stairs: steps=10, going=300 => run = 9 * 300 = 2700, w = 1000 => x in [-500, 500], y in [0, 2700]
    let make_stair = || geom::build::Stairs { steps: 10, h: 1800.0, going: 300.0, w: 1000.0, ..geom::build::Stairs::new(1800.0) };

    // 1. External stair directly touching slab's left edge (x = 0) => 0 cuts
    let mut doc = Doc::default();
    let s1 = doc
        .add_build(Build::Slab(rect_slab(0.0, 0.0, 6000.0, 2700.0, 150.0, true)), Transform { p: [0.0, 0.0, 1800.0], ..Default::default() })
        .unwrap();
    edit(&mut doc, |d| {
        d.add_build(Build::Stairs(make_stair()), at(-500.0, 0.0)).unwrap();
    });
    assert!(slab_cuts(&doc, &s1).is_empty(), "貼在樓板外側邊緣的樓梯不該開孔");

    // 2. Flush full-span stair (depth matches slab y in [0, 2700], narrower x in [1000, 2000]) => 1 cut
    let mut doc = Doc::default();
    let s2 = doc
        .add_build(Build::Slab(rect_slab(0.0, 0.0, 6000.0, 2700.0, 150.0, true)), Transform { p: [0.0, 0.0, 1800.0], ..Default::default() })
        .unwrap();
    edit(&mut doc, |d| {
        d.add_build(Build::Stairs(make_stair()), at(1500.0, 0.0)).unwrap();
    });
    assert_eq!(slab_cuts(&doc, &s2).len(), 1, "滿跨但較窄的樓梯應自動開孔");

    // 3. Exact same footprint stair and slab => 0 cuts (swallowed guard)
    let mut doc = Doc::default();
    let s3 = doc
        .add_build(Build::Slab(rect_slab(-500.0, 0.0, 500.0, 2700.0, 150.0, true)), Transform { p: [0.0, 0.0, 1800.0], ..Default::default() })
        .unwrap();
    edit(&mut doc, |d| {
        d.add_build(Build::Stairs(make_stair()), at(0.0, 0.0)).unwrap();
    });
    assert!(slab_cuts(&doc, &s3).is_empty(), "完全覆蓋樓板的樓梯應被 swallowed 防護攔下");
}

#[test]
fn new_build_fields_survive_save_and_history_undo() {
    let mut doc = Doc::default();
    let l_path = [[0.0, 0.0], [6000.0, 0.0], [6000.0, 3000.0], [3000.0, 3000.0], [3000.0, 5000.0], [0.0, 5000.0]];
    let w = doc.add_build(Build::Wall(wall(&l_path, true)), at(0.0, 0.0)).unwrap();
    let Some(Build::Wall(wd)) = doc.live_build(&w) else { panic!() };
    let (mut rf_data, rf_t) = Roof::over_wall(wd).unwrap();
    rf_data.host = Some(w.clone());
    assert_eq!(rf_data.outline.len(), 6);
    let rf = doc.add_build(Build::Roof(rf_data.clone()), rf_t).unwrap();

    let sl = doc
        .add_build(Build::Slab(rect_slab(0.0, 0.0, 6000.0, 5000.0, 150.0, true)), Transform { p: [0.0, 0.0, 3000.0], ..Default::default() })
        .unwrap();
    let mut st = String::new();
    let stair_spec = Stairs { rail: geom::build::RailSide::Both, rail_h: 950.0, ..Stairs::new(3000.0) };
    edit(&mut doc, |d| {
        st = d.add_build(Build::Stairs(stair_spec.clone()), at(1500.0, 500.0)).unwrap();
    });
    assert_eq!(slab_cuts(&doc, &sl).len(), 1);
    let orig_cuts = slab_cuts(&doc, &sl);

    let json = doc.to_project_json().unwrap();
    let mut loaded = Doc::default();
    loaded.load_data(Doc::parse_project_json(&json).unwrap());
    let Some(Build::Roof(lr)) = loaded.live_build(&rf) else { panic!() };
    assert_eq!(lr.host.as_deref(), Some(w.as_str()));
    assert_eq!(lr.outline.len(), 6);
    assert_eq!(lr.outline, rf_data.outline);
    let Some(Build::Stairs(lst)) = loaded.live_build(&st) else { panic!() };
    assert_eq!((lst.rail, lst.rail_h), (geom::build::RailSide::Both, 950.0));
    assert_eq!(slab_cuts(&loaded, &sl), orig_cuts);

    let mut history = crate::History::default();
    history.push(&doc.to_data());
    let restored = history.undo(&doc.to_data()).expect("History::undo must succeed with a Roof in Doc");
    let mut back = Doc::default();
    back.load_data(restored);
    let Some(Build::Roof(br)) = back.live_build(&rf) else { panic!() };
    assert_eq!(br.host.as_deref(), Some(w.as_str()));
    assert_eq!(slab_cuts(&back, &sl), orig_cuts);
}



