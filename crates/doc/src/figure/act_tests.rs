use super::*;
use geom::Transform;
use geom::anim::eval::Poses;
use geom::figure::act_frame;
use geom::figure::{Body, Grip, Preset};
use geom::guide::Guide;
use geom::interact::Entry;
use geom::{Geom, PrimKind};
use glam::DVec3;

fn cube(doc: &mut Doc, name: &str, p: Vec3) -> String {
    let geom = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
    doc.add_solid(geom, Transform { p, ..Default::default() }, name, None)
}

/// 一個人、一個方塊和一個定點。
fn room() -> (Doc, String, String) {
    let mut doc = Doc::default();
    let body = cube(&mut doc, "身體", [0.0; 3]);
    let mut rig = Body::guess([-700.0, -150.0, 0.0], [700.0, 150.0, 1700.0]).rig("人".into());
    let sit = rig.motion_from_keys("坐下".into(), &Preset::Sit.keys()).unwrap();
    rig.motions.push(sit);
    let figure = doc.add_figure(&[body], rig).unwrap();
    let knob = cube(&mut doc, "把手", [2000.0, 0.0, 1000.0]);
    doc.interact.places.entries.push(Entry { id: "e1".into(), name: "門口".into(), at: [1500.0, 0.0, 0.0], turn: 0.0, object: None });
    (doc, figure, knob)
}

fn act(figure: &str) -> FigureAct {
    FigureAct { figure: figure.into(), ..Default::default() }
}

fn step(id: &str, acts: Vec<FigureAct>) -> GuideStep {
    GuideStep { id: id.into(), scene: "main".into(), acts, ..Default::default() }
}

fn guide(steps: Vec<GuideStep>) -> Guide {
    Guide { steps, ..Default::default() }
}

fn near(_: &AnimTarget) -> Option<Bounds> {
    Some(([1980.0, -20.0, 980.0], [2020.0, 20.0, 1020.0]))
}

#[test]
fn a_step_lasts_until_the_people_are_done() {
    let (mut doc, g, knob) = room();
    let go = FigureAct { go: Some("e1".into()), reach: Some(AnimTarget::node(&knob)), ..act(&g) };
    let again = step("b", vec![go.clone()]);
    doc.set_guide(guide(vec![step("a", vec![go]), again])).unwrap();
    let look: Vec<_> = doc.guide.steps.iter().map(|s| doc.step_look(s)).collect();
    assert!(look.iter().all(|l| !l.lost()));
    let (cue, end) = doc.act_secs(&doc.guide.steps[0]).unwrap();
    assert!(cue == end && look[0].secs >= end, "{cue} {end} {}", look[0].secs);
    assert!(look[1].secs < look[0].secs, "已經站在那裡就不用再走");
    // 秒數和畫面算的一樣
    let stage = doc.act_stage(&doc.guide.steps[0], &[], &near).unwrap();
    assert!((stage.end() - end).abs() < 1e-9 && (stage.cue() - cue).abs() < 1e-9);
    let first = &doc.guide.steps[0];
    let stage = doc.act_stage(&doc.guide.steps[1], &[first], &near).unwrap();
    assert!((stage.end() - doc.act_secs(&doc.guide.steps[1]).unwrap().1).abs() < 1e-9);
}

#[test]
fn deleted_things_are_reported_and_new_ones_must_exist() {
    let (mut doc, g, knob) = room();
    let reach = FigureAct { reach: Some(AnimTarget::node(&knob)), ..act(&g) };
    doc.set_guide(guide(vec![step("a", vec![reach.clone()])])).unwrap();
    doc.remove(&[knob]);
    assert!(doc.step_look(&doc.guide.steps[0]).act_lost);
    let mut kept = doc.guide.clone();
    kept.steps[0].text = "改說明".into();
    assert!(doc.set_guide(kept).unwrap(), "其他的還是可以改");
    let bad = [
        FigureAct { go: Some("沒有".into()), ..act(&g) },
        FigureAct { motion: Some("沒有".into()), ..act(&g) },
        act("沒有"),
        FigureAct { hold: Hold::Take(Grip::new(AnimTarget::node(&g))), ..act(&g) },
    ];
    for a in bad {
        assert!(doc.set_guide(guide(vec![step("a", vec![a])])).is_err());
    }
}

#[test]
fn a_tool_inside_a_moved_group_lands_in_the_hand() {
    let (mut doc, g, knob) = room();
    let take = FigureAct { go: Some("e1".into()), hold: Hold::Take(Grip::new(AnimTarget::node(&knob))), ..act(&g) };
    doc.set_guide(guide(vec![step("a", vec![take])])).unwrap();
    let stage = doc.act_stage(&doc.guide.steps[0], &[], &near).unwrap();
    let scene = doc.anim_scene_nodes();
    let frame = act_frame(&stage, 0.0, &scene, &Poses::default());
    assert_eq!(frame.figures.len(), 1);
    assert_eq!(frame.poses.local.len(), 1, "還沒拿起來時工具在原來的位置");
    let frame = act_frame(&stage, stage.end(), &scene, &Poses::default());
    let at = |id: &str| DMat4::from_cols_array(&frame.poses.world(&scene, &AnimTarget::node(id)).unwrap()).w_axis.truncate();
    assert!(at(&g).distance(DVec3::new(1500.0, 0.0, 0.0)) < 100.0);
    assert!(at(&knob).distance(DVec3::new(1500.0, 0.0, 800.0)) < 700.0, "{}", at(&knob));
    assert_ne!(at(&knob), DVec3::new(2000.0, 0.0, 1000.0));
}

#[test]
fn a_guide_without_people_shows_nothing_extra() {
    let (mut doc, g, _) = room();
    doc.set_guide(guide(vec![step("a", vec![act(&g)])])).unwrap();
    assert!(doc.act_stage(&doc.guide.steps[0], &[], &near).is_none(), "沒有安排事情的人照模型的樣子");
}
