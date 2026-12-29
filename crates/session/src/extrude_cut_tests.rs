use super::*;
use crate::Command;
use drawing123d_engine::direct::OcctManifoldKernel;
use geom::{PrimKind, SketchEntity, Transform};
use kernel_api::GeometryKernel;

const HOLE: f64 = std::f64::consts::PI * 25.0;

fn at(x: f64, y: f64, z: f64) -> Transform {
    Transform { p: [x, y, z], ..Transform::default() }
}

/// 三個 20 mm 方塊上下相接，草圖在最上面那個的頂面；旁邊另有一個沒接到的。
fn stack() -> (Session, Vec<String>, String) {
    let mut s = Session::default();
    let mut ids = Vec::new();
    let size: std::collections::BTreeMap<String, f64> =
        ["w", "d", "h"].iter().map(|k| ((*k).to_owned(), 20.0)).collect();
    for t in [at(0.0, 0.0, 0.0), at(0.0, 0.0, -20.0), at(0.0, 0.0, -40.0), at(30.0, 0.0, -20.0)] {
        s.execute(Command::AddPrim { kind: PrimKind::Box, params: size.clone(), t }).unwrap();
        ids.push(s.selection[0].clone());
    }
    let k = &mut OcctManifoldKernel::new();
    let top = k.mesh(&s.doc.flatten(false)[0].geom).unwrap().mesh.bbox.max[2];
    s.execute(Command::AddSketch {
        t: at(0.0, 0.0, top),
        host_id: Some(ids[0].clone()),
        name: None,
        entities: vec![SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 5.0 }],
    })
    .unwrap();
    let sketch = s.selection[0].clone();
    (s, ids, sketch)
}

fn reach(s: &Session, k: &mut OcctManifoldKernel, sketch: &str, dist: f64, mode: FeatureBoolMode) -> Vec<String> {
    let Some(SceneNode::Sketch(sk)) = s.doc.find(sketch) else { panic!("沒有草圖") };
    let regions = k.sketch_regions(&sk.entities).unwrap();
    let sweep = SketchSweep { sketch_id: sketch, point: [0.0, 0.0], dist, draft: 0.0, mode };
    s.solids_cut_through(sweep, &regions, |g| k.mesh(g).ok().map(|out| Cow::Owned(out.mesh)))
}

fn volumes(s: &Session, k: &mut OcctManifoldKernel) -> Vec<f64> {
    s.doc.flatten(false).iter().map(|f| k.mesh(&f.geom).unwrap().mesh.volume).collect()
}

#[test]
fn a_cut_goes_through_every_solid_it_enters() {
    let (mut s, ids, sketch) = stack();
    let k = &mut OcctManifoldKernel::new();
    let auto = FeatureBoolMode::Auto;
    assert!(reach(&s, k, &sketch, -20.0, auto).is_empty(), "剛好到底");
    assert_eq!(reach(&s, k, &sketch, -30.0, auto), ids[1..2]);
    assert!(reach(&s, k, &sketch, -30.0, FeatureBoolMode::New).is_empty());
    assert!(reach(&s, k, &sketch, 30.0, auto).is_empty(), "聯集不影響別的實體");
    let through = reach(&s, k, &sketch, -83.0, auto);
    assert_eq!(through, ids[1..3]);

    let saved = |s: &Session| serde_json::to_string(&s.doc.to_data()).unwrap();
    let before = saved(&s);
    let name = s.doc.get(&ids[1]).unwrap().name().to_owned();
    let cmd = Command::ExtrudeSketch {
        sketch_id: sketch,
        point: [0.0, 0.0],
        dist: -83.0,
        draft: 0.0,
        mode: auto,
        through,
    };
    assert_eq!(s.preview_solids_for(&cmd).unwrap().len(), 3);
    let done = s.execute_checked(k, cmd).unwrap();
    assert_eq!(done, "擠出完成（差集，共 3 個實體）");
    for (v, cut) in volumes(&s, k).iter().zip([true, true, true, false]) {
        let expected = 8000.0 - if cut { HOLE * 20.0 } else { 0.0 };
        assert!((v - expected).abs() < 40.0, "{v} / {expected}");
    }
    // 被穿過的實體還是原來那一個
    assert_eq!(s.doc.get(&ids[1]).unwrap().name(), name);
    s.execute(Command::Undo).unwrap();
    assert_eq!(saved(&s), before, "一次復原全部");
}

#[test]
fn hidden_solids_stay_whole() {
    let (mut s, ids, sketch) = stack();
    let k = &mut OcctManifoldKernel::new();
    s.doc.get_mut(&ids[1]).unwrap().set_hidden(true);
    assert_eq!(reach(&s, k, &sketch, -83.0, FeatureBoolMode::Cut), ids[2..3]);
}
