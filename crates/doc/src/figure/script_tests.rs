use super::*;
use crate::SceneNode;
use crate::anim_export::Interactive;
use geom::anim::bake::BakeOpts;
use geom::figure::{Body, FigureAct, Skin};
use geom::guide::{Guide, GuideStep};
use geom::interact::Entry;
use geom::{PrimKind, Transform};

const GUIDE: Interactive = Interactive { nodes: false, logic: false, physics: false, camera: false, guide: true, motions: false };

/// 兩個一樣的方塊，一個是人的身體；解說讓人走到門口。
fn room() -> (Doc, String) {
    let mut doc = Doc::default();
    let cube = |doc: &mut Doc, name: &str| {
        let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
        doc.add_solid(geom, Transform::default(), name, None)
    };
    let body = cube(&mut doc, "身體");
    cube(&mut doc, "箱子");
    let color = "#808080".to_owned();
    for n in &mut doc.nodes {
        if let SceneNode::Solid(s) = n {
            s.color = color.clone();
            s.skin = (s.id == body).then(|| Skin::rigid(0, DMat4::IDENTITY));
        }
    }
    let figure = doc.add_figure(&[body], Body::guess([-700.0, -150.0, 0.0], [700.0, 150.0, 1700.0]).rig("人".into())).unwrap();
    doc.interact.places.entries.push(Entry { id: "e1".into(), name: "門口".into(), at: [1500.0, 0.0, 0.0], turn: 0.0, object: None });
    let go = FigureAct { figure: figure.clone(), go: Some("e1".into()), ..Default::default() };
    let one = |id: &str, acts| GuideStep { id: id.into(), scene: "main".into(), acts, ..Default::default() };
    doc.set_guide(Guide { steps: vec![one("a", vec![go]), one("b", vec![])], ..Default::default() }).unwrap();
    (doc, figure)
}

#[test]
fn a_figure_in_the_guide_brings_its_bones() {
    let (doc, figure) = room();
    let mut plan = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), GUIDE).unwrap();
    assert!(doc.guide_viewer(&mut [("main", &mut plan)]).is_some());
    let acts = plan.acts.as_ref().unwrap();
    let man = &acts.cast[0];
    assert_eq!((man.id.as_str(), man.bones + man.rig.bones.len()), (figure.as_str(), plan.nodes.len()), "骨頭接在最後");
    assert_eq!(plan.nodes[man.bones].parent, Some(man.node));
    assert_eq!(acts.steps.iter().map(|s| (s.here, s.acts.len(), s.next.clone())).collect::<Vec<_>>(), [(true, 1, vec![1]), (true, 0, vec![])]);
    assert!(acts.spots.contains_key("e1"));
    assert_eq!((acts.skins.len(), plan.meshes.len()), (1, 2));
    for skin in &acts.skins {
        let mesh = plan.nodes[skin.node].mesh;
        assert!(mesh.is_some() && plan.nodes.iter().filter(|n| n.mesh == mesh).count() == 1, "不和別的物件共用網格");
        assert!(skin.joints.iter().all(|j| *j >= man.bones) && skin.joints.len() == skin.inverse.len());
    }
}

#[test]
fn other_exports_stay_the_same() {
    let (mut doc, _) = room();
    let plain = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), Interactive::default()).unwrap();
    assert!(plain.acts.is_none() && plain.meshes.len() == 1);
    doc.guide.steps[0].acts.clear();
    let idle = doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), GUIDE).unwrap();
    assert!(idle.acts.is_none() && idle.nodes.len() == plain.nodes.len(), "沒有人做事就不放骨架");
}

#[test]
fn a_game_gets_every_figure_that_can_move() {
    let (mut doc, figure) = room();
    doc.guide = Guide::default();
    let content = Interactive { motions: true, ..Default::default() };
    let plan = |doc: &Doc| doc.scene_export_plan(&[], &|_, _| true, &BakeOpts::default(), content).unwrap();
    assert!(!doc.has_motions() && plan(&doc).acts.is_none(), "沒有動作就不帶骨頭");

    let mut rig = doc.figures()[0].rig.clone();
    let track = geom::figure::Track { bone: 0, channel: geom::figure::Channel::Move, step: false, times: vec![0.0], values: vec![0.0; 3] };
    rig.motions.push(geom::figure::Motion::new("mo_1".into(), "走路".into(), 1.0, &[track]));
    doc.set_rig(rig).unwrap();
    let plan = plan(&doc);
    let script = plan.acts.unwrap();
    assert_eq!((script.cast.len(), script.skins.len(), script.cast[0].acts), (1, 1, false));
    let (animations, list) = script.motions(&plan.nodes);
    assert_eq!((animations.len(), &list[0]["id"], &list[0]["motions"][0]["name"]), (1, &figure.into(), &"走路".into()));
    assert!(script.bake(&plan.nodes, &[]).0.is_empty(), "解說沒有安排");
}
