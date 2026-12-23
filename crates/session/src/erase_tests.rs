//! 橡皮擦：一筆一個復原步驟、線上的約束一併移除、擦空的草圖整張刪除。

use super::*;
use doc::SceneNode;
use geom::{PrimKind, SketchConstraint, SketchEntity, Transform};

fn line(id: &str, y: f64) -> SketchEntity {
    SketchEntity::Line { id: id.into(), a: [0.0, y], b: [50.0, y] }
}

/// 一個方塊加一張兩條線的草圖，兩條線各有一個水平約束。
fn scene() -> (Session, String, String) {
    let mut s = Session::default();
    s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() }).unwrap();
    let solid = s.selection[0].clone();
    s.execute(Command::AddSketch {
        t: Transform::default(),
        host_id: None,
        name: None,
        entities: vec![line("e_1", 0.0), line("e_2", 20.0)],
    })
    .unwrap();
    let sketch = s.selection[0].clone();
    for id in ["e_1", "e_2"] {
        s.execute(Command::AddConstraint {
            sketch_id: sketch.clone(),
            constraint: SketchConstraint::Horizontal { enabled: true, id: format!("c_{id}"), line: id.into() },
        })
        .unwrap();
    }
    (s, solid, sketch)
}

fn counts(s: &Session, sketch: &str) -> (usize, usize) {
    match s.doc.get(sketch) {
        Some(SceneNode::Sketch(sk)) => (sk.entities.len(), sk.constraints.len()),
        _ => (0, 0),
    }
}

#[test]
fn one_stroke_is_one_undo_step() {
    let (mut s, solid, sketch) = scene();
    s.execute(Command::Erase {
        ids: vec![solid.clone()],
        sketch_entities: vec![(sketch.clone(), vec!["e_1".into()])],
    })
    .unwrap();
    assert!(s.doc.get(&solid).is_none());
    assert_eq!(counts(&s, &sketch), (1, 1), "只留另一條線與它的約束");
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.get(&solid).is_some());
    assert_eq!(counts(&s, &sketch), (2, 2));
}

#[test]
fn sketch_without_lines_is_removed() {
    let (mut s, _, sketch) = scene();
    let all = vec!["e_1".into(), "e_2".into()];
    s.execute(Command::Erase { ids: vec![], sketch_entities: vec![(sketch.clone(), all)] }).unwrap();
    assert!(s.doc.get(&sketch).is_none());
    assert!(!s.selection.contains(&sketch), "選取不可留著已刪掉的草圖");
    s.execute(Command::Undo).unwrap();
    assert_eq!(counts(&s, &sketch), (2, 2));
}

#[test]
fn nothing_hit_is_an_error_without_history() {
    let (mut s, _, sketch) = scene();
    s.dirty = false;
    let erase = Command::Erase { ids: vec!["none".into()], sketch_entities: vec![(sketch, vec!["none".into()])] };
    assert!(s.execute(erase).is_err());
    assert!(!s.dirty);
}
