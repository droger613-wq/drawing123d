use crate::{Command, Session};
use geom::PrimKind;
use geom::anim::AnimTarget;
use geom::interact::{CameraSetup, InteractNode, Preset, Values};

fn with_box() -> (Session, String) {
    let mut s = Session::default();
    s.execute(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Default::default() })
        .unwrap();
    let id = s.doc.nodes[0].id().to_owned();
    (s, id)
}

fn slider(target: &str) -> InteractNode {
    let mut n = InteractNode::new("node_1", AnimTarget::node(target));
    n.dofs = Preset::Slider.dofs();
    n
}

#[test]
fn each_node_command_is_one_undo_step() {
    let (mut s, id) = with_box();
    let steps = s.history.undo_len();
    s.execute(Command::UpsertInteractNode { node: slider(&id) }).unwrap();
    // 內容一樣不留復原步驟
    s.execute(Command::UpsertInteractNode { node: slider(&id) }).unwrap();
    assert_eq!(s.history.undo_len(), steps + 1);
    let values = Values::from([("node_1".to_owned(), [25.0, 0.0, 0.0, 0.0, 0.0, 0.0])]);
    s.execute(Command::ApplyInteractPose { values }).unwrap();
    assert_eq!(s.doc.nodes[0].transform().p, [25.0, 0.0, 0.0]);
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.nodes[0].transform().p, [0.0; 3]);
    assert_eq!(s.doc.interact.nodes[0].value, [0.0; 6]);
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.interact.is_empty());
}

#[test]
fn deleting_the_object_drops_the_node_and_undo_brings_it_back() {
    let (mut s, id) = with_box();
    s.execute(Command::UpsertInteractNode { node: slider(&id) }).unwrap();
    s.execute(Command::Delete { ids: vec![id] }).unwrap();
    assert!(s.doc.interact.is_empty());
    s.execute(Command::Undo).unwrap();
    assert_eq!(s.doc.interact.nodes.len(), 1);
}

#[test]
fn grouping_keeps_the_node() {
    let (mut s, a) = with_box();
    s.execute(Command::AddPrim { kind: PrimKind::Sphere, params: Default::default(), t: Default::default() })
        .unwrap();
    let b = s.doc.nodes[1].id().to_owned();
    s.execute(Command::UpsertInteractNode { node: slider(&a) }).unwrap();
    s.execute(Command::Group { ids: vec![a, b] }).unwrap();
    assert_eq!(s.doc.interact.nodes.len(), 1);
}

#[test]
fn unknown_nodes_are_reported() {
    let (mut s, _) = with_box();
    assert!(s.execute(Command::DeleteInteractNode { id: "gone".into() }).is_err());
    assert!(s.execute(Command::UpsertInteractNode { node: slider("gone") }).is_err());
}

#[test]
fn camera_settings_are_one_undo_step() {
    let mut s = Session::default();
    let steps = s.history.undo_len();
    let setup = CameraSetup { lock_turn: true, ..Default::default() };
    s.execute(Command::SetInteractCamera { setup: setup.clone() }).unwrap();
    s.execute(Command::SetInteractCamera { setup }).unwrap();
    assert_eq!(s.history.undo_len(), steps + 1);
    let bad = CameraSetup { start: Some("gone".into()), ..Default::default() };
    assert!(s.execute(Command::SetInteractCamera { setup: bad }).is_err());
    assert!(s.doc.interact.camera.lock_turn);
    s.execute(Command::Undo).unwrap();
    assert!(s.doc.interact.camera.is_empty());
}
