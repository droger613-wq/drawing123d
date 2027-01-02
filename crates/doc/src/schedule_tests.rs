use super::*;
use crate::{AssemblyInstance, AssemblyProto, PartLibraryEntry, Transform};
use geom::build::{Opening, OpeningKind, Roof, Slab, Stairs, Wall, WallAlign};
use geom::{SketchEntity, Vec2};
use std::collections::BTreeMap;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<SketchEntity> {
    let pts: [Vec2; 4] = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    (0..4)
        .map(|i| SketchEntity::Line { id: format!("e{i}"), a: pts[i], b: pts[(i + 1) % 4] })
        .collect()
}

fn simple_wall(len: f64, t: f64, h: f64) -> Wall {
    Wall { path: vec![[0.0, 0.0], [len, 0.0]], closed: false, t, h, align: WallAlign::Center, cuts: Vec::new() }
}

fn box_geom(w: f64, d: f64, h: f64) -> Geom {
    let params = BTreeMap::from([("w".into(), w), ("d".into(), d), ("h".into(), h)]);
    Geom::Prim { kind: PrimKind::Box, params }
}

#[test]
fn walls_merge_by_spec_subtract_cuts_and_skip_opening_children() {
    let mut doc = Doc::default();
    let w1 = doc.add_build(Build::Wall(simple_wall(4000.0, 200.0, 3000.0)), Transform::default()).unwrap();
    let _w2 = doc.add_build(Build::Wall(simple_wall(2000.0, 200.0, 3000.0)), Transform::default()).unwrap();
    let _w3 = doc.add_build(Build::Wall(simple_wall(3000.0, 150.0, 3000.0)), Transform::default()).unwrap();
    let before = doc.build_frames();
    let mut door = Opening::new(OpeningKind::Door, 200.0);
    door.spot.along = 1000.0;
    let d1 = doc.add_opening(&w1, door).unwrap();
    doc.settle_openings(&before);

    let report = build_schedule(&doc, &ScheduleOpts::default(), &mut |_| None);
    let walls: Vec<_> = report.rows.iter().filter(|r| r.kind == ScheduleKind::Wall).collect();
    assert_eq!(walls.len(), 2);
    let w200 = walls.iter().find(|r| r.dims_mm == [200.0, 3000.0]).unwrap();
    assert_eq!(w200.count, 2);
    assert_eq!(w200.node_ids.len(), 2);
    assert!((w200.length_mm.unwrap() - 6000.0).abs() < 1e-6);
    let expected_area = 6000.0 * 3000.0 - 900.0 * 2100.0;
    assert!((w200.area_mm2.unwrap() - expected_area).abs() < 1e-6);
    assert!((w200.volume_mm3.unwrap() - expected_area * 200.0).abs() < 1e-3);

    // Door counts once; its frame/leaf/glass child solids must NOT appear as Object rows.
    let doors: Vec<_> = report.rows.iter().filter(|r| r.kind == ScheduleKind::Door).collect();
    assert_eq!(doors.len(), 1);
    assert_eq!(doors[0].count, 1);
    assert_eq!(doors[0].node_ids, vec![d1]);
    assert!(report.rows.iter().all(|r| r.kind != ScheduleKind::Object));
}

#[test]
fn slab_stairs_roof_use_params_and_modified_wall_falls_back_to_mesh() {
    let mut doc = Doc::default();
    let slab = Slab { entities: rect(0.0, 0.0, 5000.0, 4000.0), point: [2500.0, 2000.0], t: 150.0, top: false, cuts: Vec::new() };
    let slab_id = doc.add_build(Build::Slab(slab), Transform::default()).unwrap();
    let _st = doc.add_build(Build::Stairs(Stairs::new(3000.0)), Transform::default()).unwrap();
    let _rf = doc.add_build(Build::Roof(Roof::new(6000.0, 4000.0)), Transform::default()).unwrap();
    let mod_id = doc.add_build(Build::Wall(simple_wall(3000.0, 200.0, 3000.0)), Transform::default()).unwrap();
    // Mutate geom so live_build returns None and mesh fallback kicks in.
    if let Some(SceneNode::Solid(s)) = doc.find_mut(&mod_id) {
        s.geom = box_geom(3000.0, 200.0, 2800.0);
    }

    let report = build_schedule(&doc, &ScheduleOpts::default(), &mut |id| {
        assert_ne!(id, slab_id, "live slab must not request mesh");
        (id == mod_id).then_some(MeshMeasure { size_mm: [3000.0, 200.0, 2800.0], volume_mm3: 1_680_000_000.0 })
    });
    let sr = report.rows.iter().find(|r| r.kind == ScheduleKind::Slab).unwrap();
    assert!((sr.area_mm2.unwrap() - 20_000_000.0).abs() < 1e-6);
    assert!((sr.volume_mm3.unwrap() - 3_000_000_000.0).abs() < 1e-3);
    assert!(report.rows.iter().any(|r| r.kind == ScheduleKind::Stairs && r.area_mm2.unwrap() > 0.0));
    assert!(report.rows.iter().any(|r| r.kind == ScheduleKind::Roof && r.area_mm2.unwrap() > 0.0));
    let obj = report.rows.iter().find(|r| r.kind == ScheduleKind::Object).unwrap();
    assert_eq!(obj.node_ids, vec![mod_id]);
    assert_eq!(obj.volume_mm3, Some(1_680_000_000.0));
}

#[test]
fn parts_merge_instances_and_assembly_links_and_objects_group_by_sorted_dims() {
    let mut doc = Doc::default();
    doc.part_library.parts.push(PartLibraryEntry {
        part_id: "p1".into(),
        name: "Bolt M8".into(),
        source_name: "bolt.stp".into(),
        source_step_hash: "h1".into(),
        source_step_path: None,
        proto_id: 0,
        data: String::new(),
        color: None,
        holes: Vec::new(),
        shared_holes: Vec::new(),
    });
    doc.nodes.push(SceneNode::Instance(crate::InstanceNode {
        id: "inst_1".into(),
        name: "Bolt M8".into(),
        auto: None,
        mark: Default::default(),
        t: Transform::default(),
        part_id: "p1".into(),
        color: None,
        hidden: false,
        holes: Vec::new(),
        shared_holes: Vec::new(),
        explode_dir: None,
        explode_dist: None,
        props: Vec::new(),
    }));
    doc.add_assembly(
        "Asm",
        "asm.stp".into(),
        "h2".into(),
        None,
        String::new(),
        vec![AssemblyProto { proto_id: 0, name: None, color: None }, AssemblyProto { proto_id: 1, name: Some("Washer".into()), color: None }],
        vec![
            AssemblyInstance { id: "ai1".into(), proto_id: 0, matrix: glam::DMat4::IDENTITY.to_cols_array(), name: None, parent: None, color: None, hidden: false, part_id: Some("p1".into()), holes: Vec::new(), shared_holes: Vec::new(), explode_dir: None, explode_dist: None },
            AssemblyInstance { id: "ai2".into(), proto_id: 1, matrix: glam::DMat4::IDENTITY.to_cols_array(), name: None, parent: None, color: None, hidden: false, part_id: None, holes: Vec::new(), shared_holes: Vec::new(), explode_dir: None, explode_dist: None },
        ],
    );
    // Two auto-named boxes rotated 90° (same sorted dimensions) merge; renamed box stays separate.
    doc.add_auto_solid(box_geom(100.0, 200.0, 300.0), Transform::default(), "tool.prim_box.label", "方塊", None);
    doc.add_auto_solid(box_geom(200.0, 100.0, 300.0), Transform::default(), "tool.prim_box.label", "方塊", None);
    let custom_id = doc.add_solid(box_geom(100.0, 200.0, 300.0), Transform::default(), "Custom", None);
    doc.find_mut(&custom_id).unwrap().set_name("Custom".into());
    // Plain solid-only group counts as one object.
    let a = doc.add_solid(box_geom(50.0, 50.0, 50.0), Transform::default(), "Leg", None);
    let b = doc.add_solid(box_geom(50.0, 50.0, 50.0), Transform::default(), "Leg", None);
    let gid = doc.group(&[a, b], None).unwrap();

    let report = build_schedule(&doc, &ScheduleOpts::default(), &mut |id| {
        (id == gid).then_some(MeshMeasure { size_mm: [500.0, 500.0, 400.0], volume_mm3: 250_000.0 })
    });
    let parts: Vec<_> = report.rows.iter().filter(|r| r.kind == ScheduleKind::Part).collect();
    assert_eq!(parts.len(), 2);
    let bolt = parts.iter().find(|r| r.name == "Bolt M8").unwrap();
    assert_eq!(bolt.count, 2);
    assert_eq!(bolt.node_ids.len(), 2);
    assert!(parts.iter().any(|r| r.name == "Washer" && r.count == 1));

    let objs: Vec<_> = report.rows.iter().filter(|r| r.kind == ScheduleKind::Object).collect();
    assert_eq!(objs.len(), 3);
    assert!(objs.iter().any(|r| r.name == "方塊" && r.count == 2));
    assert!(objs.iter().any(|r| r.name == "Custom" && r.count == 1));
    assert!(objs.iter().any(|r| r.node_ids == [gid.as_str()] && r.count == 1));
}

#[test]
fn storey_grouping_tag_filter_and_csv_bom_escaping() {
    let mut doc = Doc::default();
    let f1 = doc.add_storey(None, 3000.0, false).unwrap();
    let t1 = doc.add_tag("結構").unwrap();
    let w1 = doc.add_build(Build::Wall(simple_wall(2000.0, 200.0, 3000.0)), Transform::default()).unwrap();
    doc.assign_storey(std::slice::from_ref(&w1), Some(&f1)).unwrap();
    doc.assign_tag(std::slice::from_ref(&w1), Some(&t1)).unwrap();

    let f2 = doc.add_storey(None, 3000.0, false).unwrap();
    let w2 = doc.add_build(Build::Wall(simple_wall(2000.0, 200.0, 3000.0)), Transform::default()).unwrap();
    doc.assign_storey(std::slice::from_ref(&w2), Some(&f2)).unwrap();
    if let Some(n) = doc.find_mut(&w2) {
        n.set_name("Wall, \"North\"\nMain".into());
        n.set_auto(None);
    }

    let b_unassigned = doc.add_solid(box_geom(1000.0, 1000.0, 1000.0), Transform::default(), "Free", None);
    doc.assign_storey(&[b_unassigned], None).unwrap();

    let opts = ScheduleOpts { group_by_storey: true, tag: None, unit: Some(LengthUnit::M) };
    let r = build_schedule(&doc, &opts, &mut |_| None);
    assert!(r.group_by_storey);
    assert_eq!(r.rows[0].storey_id.as_deref(), Some(f1.as_str()));
    assert_eq!(r.rows[1].storey_id.as_deref(), Some(f2.as_str()));
    assert_eq!(r.rows[2].storey_id, None);

    let tagged = build_schedule(&doc, &ScheduleOpts { tag: Some(t1), ..Default::default() }, &mut |_| None);
    assert_eq!(tagged.rows.len(), 1);
    let untagged = build_schedule(&doc, &ScheduleOpts { tag: Some(String::new()), ..Default::default() }, &mut |_| None);
    assert_eq!(untagged.total_count, 2);

    let csv_bytes = schedule_csv(&r, &CsvLabels::zh_tw());
    assert!(csv_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    let text = std::str::from_utf8(&csv_bytes[3..]).unwrap();
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert!(lines[0].starts_with("樓層,類別,名稱,規格,數量,長度 (m),面積 (m²),體積 (m³)"));
    assert!(text.contains("\"Wall, \"\"North\"\"\nMain\""), "got: {text}");
    assert!(text.contains("未指定"));
}
