use super::*;
use geom::SketchEntity;
use geom::build::{Opening, OpeningKind, Spot};

fn lines(pts: &[[f64; 2]]) -> Vec<SketchEntity> {
    pts.windows(2).enumerate().map(|(i, p)| SketchEntity::Line { id: format!("e_{i}"), a: p[0], b: p[1] }).collect()
}

const ROOM: [[f64; 2]; 5] = [[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0], [0.0, 0.0]];

fn sketch(s: &mut Session, pts: &[[f64; 2]]) -> String {
    let t = Transform { p: [0.0, 0.0, 100.0], ..Default::default() };
    s.execute(Command::AddSketch { t, host_id: None, name: None, entities: lines(pts) }).unwrap();
    s.selection[0].clone()
}

fn house() -> (Session, String, String) {
    let mut s = Session::default();
    let id = sketch(&mut s, &ROOM);
    s.execute(Command::BuildWalls { sketch_id: id, lines: Vec::new(), spec: WallSpec::default(), consume: true }).unwrap();
    let wall = s.selection[0].clone();
    let opening = Opening { spot: Spot { seg: 0, along: 2000.0, sill: 0.0 }, ..Opening::new(OpeningKind::Door, 1.0) };
    s.execute(Command::AddOpening { wall: wall.clone(), opening }).unwrap();
    let door = s.selection[0].clone();
    (s, wall, door)
}

fn holes(s: &Session, wall: &str) -> usize {
    match s.doc.live_build(wall) {
        Some(Build::Wall(w)) => w.cuts.len(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_sketch_becomes_walls_and_a_slab() {
    let (s, wall, _) = house();
    assert_eq!((s.doc.nodes.len(), holes(&s, &wall)), (2, 1), "草圖用完就拿掉");
    assert_eq!(s.doc.world_of(&wall).unwrap().w_axis.z, 100.0);
    let mut s = Session::default();
    let id = sketch(&mut s, &ROOM);
    let slab = |points| Command::BuildSlabs { sketch_id: id.clone(), points, t: 150.0, top: true, consume: false };
    assert!(s.execute(slab(Vec::new())).is_err());
    s.execute(slab(vec![[100.0, 100.0]])).unwrap();
    assert!(matches!(s.doc.live_build(&s.selection[0]), Some(Build::Slab(_))));
    assert_eq!(s.doc.nodes.len(), 2, "草圖留著");
}

#[test]
fn holes_undo_together_with_the_door() {
    let (mut s, wall, door) = house();
    s.execute(Command::Delete { ids: vec![door.clone()] }).unwrap();
    assert_eq!(holes(&s, &wall), 0);
    s.execute(Command::Undo).unwrap();
    assert_eq!(holes(&s, &wall), 1);
    s.execute(Command::Delete { ids: vec![wall] }).unwrap();
    assert!(s.doc.nodes.is_empty(), "刪牆，門一起刪");
}

#[test]
fn a_locked_wall_keeps_its_doors_in_place() {
    let (mut s, wall, door) = house();
    s.execute(Command::SetLocked { ids: vec![wall.clone()], locked: true }).unwrap();
    let moved = Command::Translate { ids: vec![door], delta: [500.0, 0.0, 0.0] };
    assert!(s.execute(moved).unwrap_err().contains("已鎖定"));
}

#[test]
fn a_failed_build_changes_nothing() {
    let (mut s, wall, _) = house();
    let before = s.doc.to_data();
    let bad = WallSpec { t: 0.0, ..WallSpec::default() };
    let id = sketch(&mut s, &ROOM);
    assert!(s.execute(Command::BuildWalls { sketch_id: id, lines: Vec::new(), spec: bad, consume: true }).is_err());
    s.execute(Command::Undo).unwrap();
    let opening = Opening { w: 9000.0, ..Opening::new(OpeningKind::Window, 1.0) };
    assert!(s.execute(Command::AddOpening { wall, opening }).is_err());
    assert_eq!(s.doc.to_data().nodes, before.nodes);
}

#[test]
fn add_component_selects_assigns_storey_and_undoes() {
    let mut s = Session::default();
    let st = s.doc.add_storey(Some("1F"), 3000.0, false).unwrap();
    let msg = s
        .execute(Command::AddComponent {
            component: "sofa_3".into(),
            t: Transform { p: [500.0, 600.0, 0.0], ..Default::default() },
            name: None,
        })
        .unwrap();
    assert_eq!(msg, "已放置內建元件");
    let gid = s.selection[0].clone();
    assert_eq!(s.doc.find(&gid).unwrap().mark().storey.as_deref(), Some(st.as_str()));
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.find(&gid).is_none());
    s.execute(Command::Redo).unwrap();
    assert!(s.doc.find(&gid).is_some());

    // 編輯零件期間不可放置元件
    s.part_edit = Some(crate::edit_state::PartEditState {
        part_id: "p".into(),
        part_name: "p".into(),
        saved_doc: s.doc.clone(),
        saved_history: s.history.clone(),
        saved_selection: s.selection.clone(),
        saved_dirty: s.dirty,
        saved_clipboard: Vec::new(),
        saved_paste_count: 0,
    });
    assert!(
        s.execute(Command::AddComponent {
            component: "armchair".into(),
            t: Transform::default(),
            name: None,
        })
        .unwrap_err()
        .contains("正在編輯零件")
    );
}

#[test]
fn slab_opening_and_hosted_roof_undo_atomically() {
    let mut s = Session::default();
    let sk = sketch(&mut s, &ROOM);
    s.execute(Command::BuildWalls { sketch_id: sk.clone(), lines: Vec::new(), spec: WallSpec::default(), consume: false }).unwrap();
    let wall = s.selection[0].clone();
    let Some(Build::Wall(wd)) = s.doc.live_build(&wall) else { panic!() };
    let (mut rf_data, rf_t) = geom::build::Roof::over_wall(wd).unwrap();
    rf_data.host = Some(wall.clone());
    let rf_world = doc::mat_to_t(s.doc.world_of(&wall).unwrap() * doc::t_to_mat(&rf_t));
    s.execute(Command::AddBuild { build: Box::new(Build::Roof(rf_data)), t: rf_world }).unwrap();
    let roof = s.selection[0].clone();
    assert!((s.doc.world_of(&roof).unwrap().w_axis.z - 3100.0).abs() < 1e-6);

    s.execute(Command::Translate { ids: vec![wall.clone()], delta: [0.0, 0.0, 500.0] }).unwrap();
    assert!((s.doc.world_of(&roof).unwrap().w_axis.z - 3600.0).abs() < 1e-6);
    s.execute(Command::Undo).unwrap();
    assert!((s.doc.world_of(&roof).unwrap().w_axis.z - 3100.0).abs() < 1e-6);

    s.execute(Command::BuildSlabs { sketch_id: sk, points: vec![[2000.0, 1500.0]], t: 150.0, top: true, consume: false }).unwrap();
    let slab = s.selection[0].clone();
    s.execute(Command::Translate { ids: vec![slab.clone()], delta: [0.0, 0.0, 3000.0] }).unwrap();
    s.execute(Command::AddBuild { build: Box::new(Build::Stairs(geom::build::Stairs::new(3000.0))), t: Transform { p: [2000.0, 500.0, 0.0], ..Default::default() } }).unwrap();
    let Some(Build::Slab(sl)) = s.doc.live_build(&slab) else { panic!() };
    assert_eq!(sl.cuts.len(), 1);
    s.execute(Command::Undo).unwrap();
    let Some(Build::Slab(sl_after)) = s.doc.live_build(&slab) else { panic!() };
    assert!(sl_after.cuts.is_empty());
}

