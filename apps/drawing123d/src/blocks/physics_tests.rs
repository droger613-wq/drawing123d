use super::*;
use geom::anim::math;
use geom::anim::{AnimScene, AnimTarget};
use logic_run::{Event, Physics};
use geom::interact::{Dof, InteractNode, Values, evaluate_with};
use geom::{Geom, PrimKind, Transform};
use serde_json::json;
use std::collections::{HashMap, HashSet};

const FRAME: f64 = 1.0 / 60.0;

/// 地上一個方塊、旁邊一個放在節點上的推板。
struct World {
    doc: Doc,
    scene: AnimScene,
    physics: PlayPhysics,
    values: Values,
    hidden: HashSet<String>,
    held: Option<AnimTarget>,
    ball: String,
    plate: String,
}

impl World {
    fn new() -> Self {
        let mut doc = Doc::default();
        let mut add = |x: f64, z: f64, name: &str| {
            let g = Geom::Prim { kind: PrimKind::Box, params: PrimKind::Box.default_params() };
            doc.add_solid(g, Transform { p: [x, 0.0, z], ..Default::default() }, name, None)
        };
        let (ball, plate) = (add(0.0, 100.0, "方塊"), add(-60.0, 0.0, "推板"));
        let mut node = InteractNode::new("node_1", AnimTarget::node(&plate));
        node.dofs = [Dof::Free; 6];
        doc.set_interact_node(node).unwrap();
        let setup = json!({ "speeds": [ball], "touching": [[ball, ""], [ball, plate]], "moves": [ball] });
        let physics = start(&doc, &setup).unwrap();
        let scene = doc.anim_scene();
        Self { doc, scene, physics, values: HashMap::new(), hidden: HashSet::new(), held: None, ball, plate }
    }

    fn step(&mut self, commands: &[Physics]) -> Vec<Event> {
        let poses = evaluate_with(&self.scene, &self.doc.interact, &self.values, &Default::default());
        let frame = Frame { dt: FRAME, scene: &self.scene, poses: &poses, held: self.held.as_ref(), hidden: &self.hidden };
        self.physics.step(commands, &frame)
    }

    fn run(&mut self, frames: usize) -> Vec<Event> {
        (0..frames).flat_map(|_| self.step(&[])).collect()
    }

    fn slide(&mut self, x: f64) {
        self.values.insert("node_1".into(), [x, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    /// 畫面上看到的位置。
    fn at(&self, id: &str) -> [f64; 3] {
        let mut poses = evaluate_with(&self.scene, &self.doc.interact, &self.values, &Default::default());
        self.physics.overlay(&self.scene, &mut poses);
        math::origin(&poses.world(&self.scene, &AnimTarget::node(id)).unwrap())
    }

    fn drop_ball(&mut self) {
        let object = self.ball.clone();
        self.step(&[Physics::Body { object, moves: true }, Physics::Run { on: true }]);
    }
}

#[test]
fn nothing_moves_until_physics_starts() {
    let mut w = World::new();
    let (ball, start) = (w.ball.clone(), w.at(&w.ball));
    w.step(&[Physics::Body { object: ball.clone(), moves: true }]);
    assert_eq!(w.run(30), []);
    assert_eq!(w.at(&ball), start);
    w.step(&[Physics::Run { on: true }]);
    assert_eq!(w.run(90), [Event::Ground { objects: vec![ball.clone()] }]);
    assert!(w.at(&ball)[2] < start[2] - 90.0);
    assert_eq!(w.physics.sensed().touching, [(ball.clone(), String::new())]);
    // 停止時停在當下
    w.step(&[Physics::Push { object: ball.clone(), by: [0.0, 0.0, 900.0] }]);
    w.step(&[Physics::Run { on: false }]);
    let up = w.at(&ball);
    w.run(10);
    assert_eq!(w.at(&ball), up);
    assert_eq!(w.physics.sensed().speeds[&ball], [0.0; 3]);
}

#[test]
fn a_moving_node_pushes_and_everything_can_go_home() {
    let mut w = World::new();
    let (ball, plate) = (w.ball.clone(), w.plate.clone());
    let start = (w.at(&ball), w.at(&plate));
    w.drop_ball();
    w.run(90);
    let mut hits = Vec::new();
    for k in 1..=60 {
        w.slide(2.0 * k as f64);
        hits.extend(w.step(&[]));
    }
    assert!((w.at(&plate)[0] - 60.0).abs() < 1e-6 && w.at(&ball)[0] > 70.0, "{:?}", w.at(&ball));
    let both = |e: &Event| matches!(e, Event::Hit { objects, others } if objects.contains(&ball) && others.contains(&plate));
    assert!(hits.iter().any(both), "{hits:?}");

    // 節點用半秒走回去，方塊立刻回到空中再掉下來
    w.step(&[Physics::Home]);
    assert!((w.at(&ball)[2] - start.0[2]).abs() < 3.0 && w.at(&ball)[0].abs() < 1e-6);
    for k in (0..30).rev() {
        w.slide(4.0 * k as f64);
        w.step(&[]);
    }
    w.run(5);
    assert_eq!(w.at(&plate), start.1);
}

#[test]
fn a_node_continues_from_where_physics_left_the_object() {
    let mut w = World::new();
    let plate = w.plate.clone();
    w.step(&[Physics::Body { object: plate.clone(), moves: true }, Physics::Run { on: true }]);
    w.step(&[Physics::Push { object: plate.clone(), by: [0.0, 900.0, 0.0] }]);
    w.run(120);
    let y = w.at(&plate)[1];
    assert!(y > 20.0, "推走了 {y}");
    // 手抓著不動也不會掉下去，往旁邊拖是接著現在的位置
    w.held = Some(AnimTarget::node(&plate));
    w.values.insert("node_1".into(), [0.0, 0.0, 80.0, 0.0, 0.0, 0.0]);
    w.run(60);
    let held = w.at(&plate);
    assert!((held[1] - y).abs() < 1.0 && (held[2] - 80.0).abs() < 1.0, "{held:?}");
    w.held = None;
    w.run(90);
    assert!(w.at(&plate)[2] < 5.0, "放開就掉下來");
}

#[test]
fn hidden_objects_do_not_block() {
    let mut w = World::new();
    let ball = w.ball.clone();
    w.hidden.insert(w.plate.clone());
    w.drop_ball();
    w.run(60);
    let rest = w.at(&ball);
    for k in 1..=15 {
        w.slide(8.0 * k as f64);
        w.step(&[]);
    }
    let now = w.at(&ball);
    assert!((0..3).all(|k| (now[k] - rest[k]).abs() < 1.0), "{rest:?} {now:?}");
    assert!((w.at(&w.plate)[0] - 60.0).abs() < 1e-6, "隱藏的也跟著節點走 {:?}", w.at(&w.plate));
    let velocity = Physics::Velocity { object: ball.clone(), axis: 0, value: 200.0 };
    w.step(&[velocity, Physics::Gravity { percent: 0.0 }]);
    assert!(w.at(&ball)[0] > 1.0);
    w.step(&[Physics::Back { object: ball.clone() }]);
    assert!((w.at(&ball)[2] - 100.0).abs() < 1.0);
}
