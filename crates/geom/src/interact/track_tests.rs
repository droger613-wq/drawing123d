use super::*;
use crate::Vec3;
use crate::anim::math::{self, IDENTITY, M4};
use crate::anim::{AnimScene, AnimTarget, SceneNodeInfo};

fn t(id: &str) -> AnimTarget {
    AnimTarget::node(id)
}

/// 方塊 `a` 與路徑所在的物件 `b`。
fn scene(a: M4, b: M4) -> AnimScene {
    let mut out = AnimScene::default();
    for (id, rest_local) in [("a", a), ("b", b)] {
        out.nodes.insert(t(id), SceneNodeInfo { parent: None, rest_local, name: id.into() });
    }
    out
}

fn circle(r: f64, z: f64) -> Vec<Vec3> {
    (0..=96)
        .map(|i| f64::from(i % 96) / 96.0 * std::f64::consts::TAU)
        .map(|a| [r * a.cos(), r * a.sin(), z])
        .collect()
}

fn on(scene: &AnimScene, shape: TrackShape, contact: Vec3, follow: bool) -> InteractSetup {
    let mut n = InteractNode::new("n", t("a"));
    set_track(scene, &mut n, Some(t("b")), &shape, contact, follow).unwrap();
    assert_eq!(n.validate(), Ok(()));
    InteractSetup { nodes: vec![n], ..Default::default() }
}

fn place_at(scene: &AnimScene, setup: &InteractSetup, v: [f64; AXES]) -> M4 {
    let values = Values::from([("n".to_owned(), v)]);
    evaluate(scene, setup, &values).world(scene, &t("a")).unwrap()
}

fn near(a: Vec3, b: Vec3, tol: f64) {
    assert!(math::dist(a, b) < tol, "{a:?} != {b:?}");
}

#[test]
fn a_block_follows_a_circle_like_a_hinge_or_keeps_facing_the_same_way() {
    let s = scene(math::translation([15.0, 0.0, 0.0]), IDENTITY);
    let quarter = 10.0 * std::f64::consts::FRAC_PI_2;
    for follow in [true, false] {
        let set = on(&s, TrackShape::Path(circle(10.0, 0.0)), [15.0, 0.0, 0.0], follow);
        let node = &set.nodes[0];
        assert_eq!(node.dofs[0], Dof::Free);
        let mut v = node.value;
        assert!(math::max_abs_diff(&place_at(&s, &set, v), &s.nodes[&t("a")].rest_local) < 1e-9);
        v[0] += quarter;
        let m = place_at(&s, &set, v);
        // 跟著轉：維持離圓 5 mm；不轉向：只平移
        near(math::origin(&m), if follow { [0.0, 15.0, 0.0] } else { [5.0, 10.0, 0.0] }, 0.02);
        near(math::transform_vector(&m, [1.0, 0.0, 0.0]), if follow { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }, 1e-2);
    }
}

#[test]
fn open_paths_stop_at_both_ends() {
    let s = scene(math::translation([20.0, 5.0, 0.0]), IDENTITY);
    let line = TrackShape::Path(vec![[0.0; 3], [100.0, 0.0, 0.0]]);
    let set = on(&s, line, [20.0, 5.0, 0.0], true);
    let node = &set.nodes[0];
    assert_eq!((node.dofs[0], node.value[0]), (Dof::Range { min: 0.0, max: 100.0 }, 20.0));
    let base = node_base(&s, &set, &Values::new(), node).unwrap();
    let grab = Grab::new(node, &base, &node.value, [20.0, 5.0, 0.0]).unwrap();
    let drag = |x: f64| {
        let ray = Ray { orig: [x, 40.0, 300.0], dir: [0.0, 0.0, -1.0] };
        drag_to(node, &base, &grab, &ray, node.value)[0]
    };
    assert!((drag(63.0) - 63.0).abs() < 1e-3);
    assert_eq!((drag(-50.0), drag(400.0)), (0.0, 100.0));
}

#[test]
fn the_path_moves_with_the_object_it_belongs_to() {
    let turned = math::mul(&math::translation([100.0, 0.0, 0.0]), &math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], 0.7));
    let scaled = math::mul(&turned, &math::diag_scale([2.0, 1.0, 1.0]));
    let s = scene(math::translation([100.0, 0.0, 0.0]), scaled);
    let line = TrackShape::Path(vec![[100.0, 0.0, 0.0], [100.0, 50.0, 0.0]]);
    let mut set = on(&s, line, [100.0, 0.0, 0.0], true);
    let mut carrier = InteractNode::new("b", t("b"));
    carrier.dofs = Preset::Slider.dofs();
    assert!(place(&s, &mut carrier, &IDENTITY));
    set.nodes.push(carrier);
    let mut v = set.nodes[0].value;
    v[0] = 30.0;
    let values = Values::from([("n".to_owned(), v), ("b".to_owned(), [7.0, 0.0, 0.0, 0.0, 0.0, 0.0])]);
    let m = evaluate(&s, &set, &values).world(&s, &t("a")).unwrap();
    near(math::origin(&m), [107.0, 30.0, 0.0], 1e-4);
}

#[test]
fn a_block_slides_over_a_tilting_face_and_stops_at_its_border() {
    // 屋頂：兩片夾 60 度的斜面，稜線在 x = 0
    let p = [[-10.0, 0.0, 0.0], [0.0, 0.0, 5.0], [0.0, 40.0, 5.0], [-10.0, 40.0, 0.0], [10.0, 0.0, 0.0], [10.0, 40.0, 0.0]];
    let tri = |a: usize, b: usize, c: usize| [p[a], p[b], p[c]];
    let triangles = vec![tri(0, 1, 2), tri(0, 2, 3), tri(1, 4, 5), tri(1, 5, 2)];
    let s = scene(math::translation([-5.0, 20.0, 2.5]), IDENTITY);
    let set = on(&s, TrackShape::Surface { triangles, axis: None, round: None }, [-5.0, 20.0, 2.5], true);
    let node = &set.nodes[0];
    let base = node_base(&s, &set, &Values::new(), node).unwrap();
    let grab = Grab::new(node, &base, &node.value, [-5.0, 20.0, 2.5]).unwrap();
    let to = |x: f64, y: f64| {
        let ray = Ray { orig: [x, y, 300.0], dir: [0.0, 0.0, -1.0] };
        drag_to(node, &base, &grab, &ray, node.value)
    };
    let v = to(-8.0, 31.0);
    near([v[0], v[1], v[2]], [-8.0, 31.0, 1.0], 1e-3);
    let far = to(-8.0, 90.0);
    near([far[0], far[1], far[2]], [-8.0, 40.0, 1.0], 0.02);
}

#[test]
fn a_cylinder_becomes_a_turn_plus_a_slide_with_limits() {
    let s = scene(math::translation([15.0, 0.0, 4.0]), IDENTITY);
    let round = Some(Round { center: [0.0, 0.0, 10.0], half: 10.0 });
    let triangles = vec![[[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 10.0, 20.0]]];
    let set = on(&s, TrackShape::Surface { triangles, axis: Some([0.0, 0.0, 1.0]), round }, [15.0, 0.0, 4.0], true);
    let node = &set.nodes[0];
    assert!(node.track.is_none() && node.attach == Some(t("b")));
    assert_eq!((node.dofs[2], node.dofs[5]), (Dof::Range { min: -4.0, max: 16.0 }, Dof::Free));
    let m = place_at(&s, &set, [0.0, 0.0, 6.0, 0.0, 0.0, 90.0]);
    near(math::origin(&m), [0.0, 15.0, 10.0], 1e-9);
}

#[test]
fn three_dimensional_loops_close_without_a_jump() {
    let points: Vec<Vec3> = (0..=120)
        .map(|i| f64::from(i % 120) / 120.0 * std::f64::consts::TAU)
        .map(|a| [30.0 * a.cos(), 20.0 * a.sin(), 9.0 * (2.0 * a).sin()])
        .collect();
    let s = scene(IDENTITY, IDENTITY);
    let set = on(&s, TrackShape::Path(points), [30.0, 0.0, 0.0], true);
    let track = set.nodes[0].track.as_ref().unwrap();
    let (length, closed) = track.path_length().unwrap();
    assert!(closed);
    let at = |s: f64| track.joint(&[s, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert!(math::max_abs_diff(&at(-1e-6), &at(1e-6)) < 1e-3);
    for i in 0..400 {
        let a = length * f64::from(i) / 400.0;
        assert!(math::max_abs_diff(&at(a), &at(a + length / 400.0)) < 1.0);
    }
}

#[test]
fn chains_join_touching_lines_and_stop_at_branches() {
    let lines = vec![
        vec![[10.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
        vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
        vec![[0.0, 10.0, 0.0], [10.0, 10.0, 0.0]],
    ];
    let out = chain_through(&lines, 0);
    let ends = [out[0], out[out.len() - 1]];
    assert_eq!(out.len(), 4);
    assert!(ends.contains(&[0.0; 3]) && ends.contains(&[0.0, 10.0, 0.0]));
    let mut forked = lines.clone();
    forked.push(vec![[10.0, 10.0, 0.0], [20.0, 20.0, 0.0]]);
    assert_eq!(chain_through(&forked, 1).len(), 3);
}

#[test]
fn broken_tracks_are_refused() {
    let one = TrackGeometry::Path { points: vec![[0.0; 3]], up: vec![[0.0, 0.0, 1.0]], closed: false };
    assert!(Track::new(one, true).is_err());
    let points = vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let bad = TrackGeometry::Surface { points, tris: vec![[0, 1, 9]], axis: None, up: [0.0, 0.0, 1.0] };
    assert!(Track::new(bad, true).is_err());
}
