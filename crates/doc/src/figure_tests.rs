use super::*;
use crate::{DocData, History};
use geom::figure::{Bone, Motion, Skin};
use geom::{Geom, PrimKind};

fn rig() -> Rig {
    let bone = Bone { name: "身體".into(), parent: None, rest: Transform::default() };
    Rig { id: String::new(), name: "工人".into(), bones: vec![bone], motions: vec![Motion::new("mo_1".into(), "站".into(), 1.0, &[])] }
}

fn cube(doc: &mut Doc) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    let id = doc.add_solid(geom, Transform::default(), "身體", None);
    if let Some(SceneNode::Solid(s)) = doc.find_mut(&id) {
        s.skin = Some(Skin::rigid(0, glam::DMat4::IDENTITY));
    }
    id
}

fn figure() -> (Doc, String) {
    let mut doc = Doc::default();
    let id = cube(&mut doc);
    let g = doc.add_figure(&[id], rig()).unwrap();
    (doc, g)
}

#[test]
fn a_figure_is_saved_as_version_19() {
    let (mut doc, g) = figure();
    let json = doc.to_project_json().unwrap();
    assert!(json.contains("\"version\":19"));
    let mut back = Doc::default();
    back.load_data(Doc::parse_project_json(&json).unwrap());
    let all = back.figures();
    assert_eq!((all.len(), all[0].node.id.as_str(), all[0].rig), (1, g.as_str(), doc.figures()[0].rig));
    assert!(matches!(&all[0].node.children[0], SceneNode::Solid(s) if s.skin.is_some()));
    // 人物刪掉後，骨架不留在檔案裡
    doc.remove(&[g]);
    let json = doc.to_project_json().unwrap();
    assert!(!json.contains("rigs") && json.contains("\"version\":2"), "{json}");
}

#[test]
fn the_same_file_twice_shares_one_rig_across_scenes() {
    let (mut doc, _) = figure();
    let id = cube(&mut doc);
    doc.add_figure(&[id], rig()).unwrap();
    assert_eq!((doc.rigs.len(), doc.nodes[1].name()), (1, "工人 2"));
    let next = doc.add_scene(Some("廚房"), Some("main"), true).unwrap();
    doc.switch_scene("main").unwrap();
    doc.nodes.clear();
    assert_eq!(doc.used_rigs().len(), 1, "另一個場景還在用");
    doc.switch_scene(&next).unwrap();
    assert_eq!(doc.figures().len(), 2);
}

#[test]
fn undo_steps_share_the_rig() {
    let (mut doc, _) = figure();
    let mut history = History::default();
    history.push(&doc.to_data());
    let mut next = doc.rigs[0].as_ref().clone();
    next.motions.clear();
    assert!(doc.set_rig(next.clone()).unwrap());
    assert!(!doc.set_rig(next).unwrap());
    let back = history.undo(&doc.to_data()).unwrap();
    doc.load_data(back);
    assert_eq!(doc.figures()[0].rig.motions.len(), 1);
    let kept = history.redo(&doc.to_data()).unwrap();
    assert!(kept.rigs[0].motions.is_empty());
    assert!(!serde_json::to_string(&doc.to_data()).unwrap().contains("rigs"), "復原紀錄的文字不帶骨架");
}

#[test]
fn taking_a_figure_apart_lets_go_of_the_bones() {
    let (mut doc, g) = figure();
    doc.ungroup(&g);
    assert!(matches!(&doc.nodes[0], SceneNode::Solid(s) if s.skin.is_none()));
    assert!(doc.figures().is_empty());
    let twice = DocData { rigs: vec![doc.rigs[0].clone(), doc.rigs[0].clone()], ..doc.to_data() };
    assert!(check_rigs(&twice.rigs).is_err());
}
