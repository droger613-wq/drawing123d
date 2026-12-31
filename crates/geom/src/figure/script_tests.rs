use super::*;
use crate::anim::math::{self, IDENTITY};
use crate::anim::SceneNodeInfo;
use crate::figure::{Body, Grip, Hold};
use crate::glb::GlbPath;

const HAMMER: Bounds = ([-30.0, -20.0, 0.0], [30.0, 20.0, 300.0]);

fn at(p: Vec3) -> [f64; 16] {
    let mut m = IDENTITY;
    (m[12], m[13], m[14]) = (p[0], p[1], p[2]);
    m
}

fn node(local: [f64; 16], parent: Option<usize>, mesh: Option<usize>) -> GlbSceneNode {
    GlbSceneNode { name: String::new(), extras: None, parent, local, mesh }
}

/// 一個人、一把鎚子和兩個定點；`steps` 是每一步要做的事。
fn script(steps: Vec<ScriptStep>) -> (Script, Vec<GlbSceneNode>, Vec<Option<Bounds>>) {
    let rig = Arc::new(Body::guess([-700.0, -150.0, 0.0], [700.0, 150.0, 1700.0]).rig("人".into()));
    let hammer = at([2000.0, 0.0, 800.0]);
    let mut nodes = vec![node(IDENTITY, None, None), node(hammer, None, Some(0))];
    nodes.extend(rig.bones.iter().map(|b| node(math::trs(&b.rest), Some(b.parent.map_or(0, |p| 2 + usize::from(p))), None)));
    let info = |rest_local| SceneNodeInfo { parent: None, rest_local, name: String::new() };
    let names = [AnimTarget::node("g"), AnimTarget::node("hammer")];
    let scene = AnimScene { nodes: names.iter().cloned().zip([info(IDENTITY), info(hammer)]).collect(), ..Default::default() };
    let spots = [("bench", ([1500.0, 0.0, 0.0], 0.0)), ("wall", ([0.0, 1500.0, 0.0], 90.0))];
    let out = Script {
        scene,
        cast: vec![Member { id: "g".into(), rig, base: DMat4::IDENTITY, node: 0, bones: 2, acts: true }],
        spots: spots.map(|(id, to)| (id.to_owned(), to)).into(),
        nodes: names.into_iter().zip(0..).collect(),
        steps,
        ..Default::default()
    };
    (out, nodes, vec![Some(HAMMER)])
}

fn step(act: FigureAct, next: &[usize]) -> ScriptStep {
    ScriptStep { here: true, acts: vec![FigureAct { figure: "g".into(), ..act }], clip: None, next: next.to_vec() }
}

fn go(to: &str) -> FigureAct {
    FigureAct { go: Some(to.into()), ..Default::default() }
}

fn grab() -> FigureAct {
    FigureAct { hold: Hold::Take(Grip::new(AnimTarget::node("hammer"))), ..go("bench") }
}

fn takes(script: &Script, nodes: &[GlbSceneNode], boxes: &[Option<Bounds>]) -> Vec<Take> {
    script.takes(&|n| node_bounds(nodes, boxes, n))
}

fn track(reel: &Reel, node: usize, path: GlbPath) -> Option<&crate::glb::GlbChannel> {
    reel.channels.iter().find(|c| c.node == node && c.path == path)
}

fn last(reel: &Reel, node: usize) -> DVec3 {
    let values = &track(reel, node, GlbPath::Translation).unwrap().values;
    DVec3::from_slice(&values[values.len() - 3..])
}

#[test]
fn boxes_are_measured_in_the_model() {
    let (_, mut nodes, boxes) = script(vec![]);
    let near = |a: Option<Bounds>, b: Bounds| {
        let (lo, hi) = a.unwrap();
        assert!(DVec3::from(lo).distance(b.0.into()) + DVec3::from(hi).distance(b.1.into()) < 1e-6, "{lo:?} {hi:?}");
    };
    near(node_bounds(&nodes, &boxes, 1), ([1970.0, -20.0, 800.0], [2030.0, 20.0, 1100.0]));
    assert!(node_bounds(&nodes, &boxes, 0).is_none(), "沒有形狀");
    nodes[0].local = at([0.0, 100.0, 0.0]);
    nodes[1].parent = Some(0);
    let moved = ([1970.0, 80.0, 800.0], [2030.0, 120.0, 1100.0]);
    near(node_bounds(&nodes, &boxes, 1), moved);
    near(node_bounds(&nodes, &boxes, 0), moved);
}

#[test]
fn every_way_to_a_step_is_played_once() {
    // 0 → 1；1 可以回到 0 或去 2
    let (s, nodes, boxes) = script(vec![step(go("bench"), &[1]), step(go("wall"), &[0, 2]), step(go("wall"), &[])]);
    let list = takes(&s, &nodes, &boxes);
    let steps: Vec<_> = list.iter().map(|t| t.step).collect();
    assert_eq!(steps[..2], [0, 1]);
    // 從牆邊再走回來和一開始不同，但走幾圈都一樣
    assert_eq!(steps.iter().filter(|s| **s == 0).count(), 2, "{steps:?}");
    assert!(list.len() <= 7, "{steps:?}");
    assert_eq!(list[0].from, [(None, false)]);
    let again = list.iter().rposition(|t| t.step == 0).unwrap();
    assert!(list[again].from.iter().all(|(f, away)| f.is_some_and(|f| list[f].step == 1) && !away));
    // 每一種都接得上：從別人的結尾開始
    for t in &list {
        let start = &track(&t.reels[0], 0, GlbPath::Translation).unwrap().values[..3];
        for (from, _) in &t.from {
            let end = from.map_or(DVec3::ZERO, |f| last(&list[f].reels[0], 0));
            assert!(end.distance(DVec3::from_slice(start)) < 1.0, "{start:?} {end}");
        }
    }
}

#[test]
fn a_tool_goes_with_the_hand_and_stays_there() {
    let away = ScriptStep { next: vec![2], ..Default::default() };
    let (s, nodes, boxes) = script(vec![step(grab(), &[1]), away, step(go("wall"), &[])]);
    let list = takes(&s, &nodes, &boxes);
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].from, [(Some(0), true)], "中間去過別的場景");
    let home = DVec3::new(2000.0, 0.0, 800.0);
    let first = &list[0].reels[0];
    let hammer = &track(first, 1, GlbPath::Translation).unwrap().values;
    assert!(DVec3::from_slice(&hammer[..3]).distance(home) < 1.0, "還沒拿起來");
    assert!(last(first, 1).distance(home) > 50.0);
    let wall = last(&list[1].reels[0], 1);
    assert!(wall.distance(DVec3::new(0.0, 1500.0, 800.0)) < 900.0, "鎚子跟著走過去：{wall}");
    // 站著等的那一段會重複，頭尾接得上
    let (from, to) = first.again;
    assert!(to > from && from > 0.0);
    assert!(first.channels.iter().any(|c| c.node >= 2), "骨頭在動");
    assert!(first.channels.iter().all(|c| c.times.last().is_some_and(|t| (t - to).abs() < 1e-9)));
}

#[test]
fn the_viewer_finds_the_animations_by_name() {
    let (s, nodes, boxes) = script(vec![step(go("bench"), &[1]), step(go("wall"), &[])]);
    let (animations, list) = s.bake(&nodes, &boxes);
    assert_eq!(animations.len(), 2);
    assert!(animations.iter().all(|a| a.compact && a.name.starts_with(PREFIX)));
    assert_eq!(list[1]["reels"][0]["anim"], animations[1].name.as_str());
    assert_eq!((&list[0]["from"], &list[1]["from"]), (&json!([[null, false]]), &json!([[0, false]])));
}
