use super::*;
use crate::Vec3;
use crate::anim::math::{self, IDENTITY, M4};
use crate::anim::{AnimScene, AnimTarget, SceneNodeInfo};

fn t(id: &str) -> AnimTarget {
    AnimTarget::node(id)
}

fn scene(items: &[(&str, Option<&str>, M4)]) -> AnimScene {
    let mut out = AnimScene::default();
    for (id, parent, local) in items {
        let info = SceneNodeInfo { parent: parent.map(t), rest_local: *local, name: (*id).into() };
        out.nodes.insert(t(id), info);
    }
    out
}

fn node(id: &str, preset: Preset) -> InteractNode {
    let mut n = InteractNode::new(format!("n_{id}"), t(id));
    n.dofs = preset.dofs();
    n
}

fn setup(nodes: Vec<InteractNode>) -> InteractSetup {
    InteractSetup { nodes, ..Default::default() }
}

fn values(items: &[(&str, usize, f64)]) -> Values {
    let mut out = Values::new();
    for (id, axis, v) in items {
        out.entry((*id).to_owned()).or_insert([0.0; AXES])[*axis] = *v;
    }
    out
}

fn near(a: Vec3, b: Vec3) {
    assert!(math::dist(a, b) < 1e-6, "{a:?} != {b:?}");
}

fn world_point(s: &AnimScene, n: &InteractSetup, v: &Values, id: &str, p: Vec3) -> Vec3 {
    math::transform_point(&evaluate(s, n, v).world(s, &t(id)).unwrap(), p)
}

/// 從正上方往下看，對準 (x, y)。
fn down(x: f64, y: f64) -> Ray {
    Ray { orig: [x, y, 500.0], dir: [0.0, 0.0, -1.0] }
}

#[test]
fn hinge_turns_about_the_node_not_the_object_origin() {
    let s = scene(&[("door", None, math::translation([10.0, 0.0, 0.0]))]);
    let mut n = node("door", Preset::Hinge);
    n.p = [-10.0, 0.0, 0.0];
    let v = values(&[("n_door", 5, 90.0)]);
    near(world_point(&s, &setup(vec![n]), &v, "door", [0.0; 3]), [0.0, 10.0, 0.0]);
}

#[test]
fn slider_uses_the_node_direction() {
    let s = scene(&[("a", None, IDENTITY)]);
    let mut n = node("a", Preset::Slider);
    n.q = math::quat_from_axis_angle([0.0, 1.0, 0.0], -std::f64::consts::FRAC_PI_2);
    let v = values(&[("n_a", 0, 7.0)]);
    near(world_point(&s, &setup(vec![n]), &v, "a", [0.0; 3]), [0.0, 0.0, 7.0]);
}

#[test]
fn resting_values_move_nothing() {
    let s = scene(&[("a", None, math::translation([1.0, 2.0, 3.0]))]);
    let mut n = node("a", Preset::Hinge);
    n.value[5] = 30.0;
    let n = setup(vec![n]);
    assert!(evaluate(&s, &n, &Values::new()).local.is_empty());
}

#[test]
fn attached_object_follows_and_adds_its_own_motion() {
    let s = scene(&[("arm", None, IDENTITY), ("hand", None, math::translation([10.0, 0.0, 0.0]))]);
    let mut hand = node("hand", Preset::Hinge);
    hand.attach = Some(t("arm"));
    let n = setup(vec![node("arm", Preset::Hinge), hand]);
    let v = values(&[("n_arm", 5, 90.0), ("n_hand", 5, 90.0)]);
    near(world_point(&s, &n, &v, "hand", [0.0; 3]), [0.0, 10.0, 0.0]);
    near(world_point(&s, &n, &v, "hand", [1.0, 0.0, 0.0]), [-1.0, 10.0, 0.0]);
}

#[test]
fn a_shifted_object_moves_on_top_of_its_joint_and_takes_attached_ones_along() {
    let s = scene(&[("arm", None, IDENTITY), ("hand", None, math::translation([10.0, 0.0, 0.0])), ("free", None, IDENTITY)]);
    let mut hand = node("hand", Preset::Hinge);
    hand.attach = Some(t("arm"));
    let n = setup(vec![node("arm", Preset::Hinge), hand]);
    let v = values(&[("n_arm", 5, 90.0)]);
    let shifts = super::Shifts::from([(t("arm"), [0.0, 5.0, 1.0]), (t("free"), [3.0, 0.0, 0.0])]);
    let poses = super::evaluate_shifted(&s, &n, &v, &super::Locals::new(), &shifts);
    let at = |id: &str| math::origin(&poses.world(&s, &t(id)).unwrap());
    near(at("arm"), [0.0, 5.0, 1.0]);
    near(at("hand"), [0.0, 15.0, 1.0]);
    near(at("free"), [3.0, 0.0, 0.0]);
    let base = |id| super::node_base_with(&s, &n, &v, n.node(id).unwrap(), &super::Locals::new(), &shifts).unwrap();
    near(math::origin(&base("n_arm")), [0.0, 5.0, 1.0]);
}

#[test]
fn child_of_a_moving_scaled_group_keeps_its_world_motion() {
    let group = math::mul(&math::translation([5.0, 0.0, 0.0]), &math::diag_scale([2.0; 3]));
    let s = scene(&[("g", None, group), ("a", Some("g"), math::translation([1.0, 0.0, 0.0]))]);
    let n = setup(vec![node("g", Preset::Planar), node("a", Preset::Slider)]);
    let v = values(&[("n_g", 1, 3.0), ("n_a", 0, 4.0)]);
    // 群組放大兩倍，節點的 4 mm 仍是世界的 4 mm
    near(world_point(&s, &n, &v, "a", [0.0; 3]), [11.0, 3.0, 0.0]);
}

#[test]
fn baking_a_pose_leaves_the_joint_where_it_was() {
    let mut s = scene(&[("a", None, math::translation([10.0, 0.0, 0.0]))]);
    let mut n = node("a", Preset::Hinge);
    n.p = [-10.0, 0.0, 0.0];
    let v = values(&[("n_a", 5, 40.0)]);
    let full = values(&[("n_a", 5, 90.0)]);
    let before = setup(vec![n.clone()]);
    let want = world_point(&s, &before, &full, "a", [1.0, 2.0, 3.0]);
    let pose = evaluate(&s, &before, &v).local[&t("a")];
    s.nodes.get_mut(&t("a")).unwrap().rest_local = pose;
    n.value[5] = 40.0;
    near(world_point(&s, &setup(vec![n]), &full, "a", [1.0, 2.0, 3.0]), want);
}

#[test]
fn dragging_a_hinge_reaches_the_pointer_direction() {
    let s = scene(&[("a", None, IDENTITY)]);
    let n = node("a", Preset::Hinge);
    let set = setup(vec![n.clone()]);
    let base = node_base(&s, &set, &Values::new(), &n).unwrap();
    let grab = Grab::new(&n, &base, &[0.0; AXES], [10.0, 0.0, 0.0]).unwrap();
    let v = drag_to(&n, &base, &grab, &down(0.0, 30.0), [0.0; AXES]);
    assert!((v[5] - 90.0).abs() < 0.1, "{v:?}");
}

#[test]
fn free_rotation_counts_past_a_full_turn() {
    let s = scene(&[("a", None, IDENTITY)]);
    let n = node("a", Preset::Hinge);
    let base = node_base(&s, &setup(vec![n.clone()]), &Values::new(), &n).unwrap();
    let grab = Grab::new(&n, &base, &[0.0; AXES], [10.0, 0.0, 0.0]).unwrap();
    let mut v = [0.0; AXES];
    for i in 1..=45 {
        let a = f64::from(i * 10).to_radians();
        v = drag_to(&n, &base, &grab, &down(10.0 * a.cos(), 10.0 * a.sin()), v);
    }
    assert!((v[5] - 450.0).abs() < 0.1, "{v:?}");
}

#[test]
fn drag_stops_at_the_limit_and_other_axes_keep_going() {
    let s = scene(&[("a", None, IDENTITY)]);
    let mut n = node("a", Preset::Planar);
    n.dofs[0] = Dof::Range { min: -5.0, max: 20.0 };
    let base = node_base(&s, &setup(vec![n.clone()]), &Values::new(), &n).unwrap();
    let grab = Grab::new(&n, &base, &[0.0; AXES], [0.0; 3]).unwrap();
    let v = drag_to(&n, &base, &grab, &down(100.0, 40.0), [0.0; AXES]);
    assert_eq!(v[0], 20.0);
    assert!((v[1] - 40.0).abs() < 1e-2, "{v:?}");
    assert_eq!(v[2..], [0.0; 4]);
}

#[test]
fn drag_along_the_view_direction_does_not_jump() {
    let s = scene(&[("a", None, IDENTITY)]);
    let mut n = InteractNode::new("n", t("a"));
    n.dofs[2] = Dof::Free;
    let base = node_base(&s, &setup(vec![n.clone()]), &Values::new(), &n).unwrap();
    let grab = Grab::new(&n, &base, &[0.0; AXES], [0.0; 3]).unwrap();
    assert_eq!(drag_to(&n, &base, &grab, &down(80.0, 0.0), [0.0; AXES]), [0.0; AXES]);
}

#[test]
fn hinge_seen_edge_on_can_still_be_pulled_back() {
    // 從側面看，抓取點正好朝著視線動：任一方向都要能離開
    let s = scene(&[("a", None, IDENTITY)]);
    let n = node("a", Preset::Hinge);
    let base = node_base(&s, &setup(vec![n.clone()]), &Values::new(), &n).unwrap();
    let grab = Grab::new(&n, &base, &[0.0; AXES], [10.0, 0.0, 0.0]).unwrap();
    let ray = Ray { orig: [0.0, -500.0, 0.0], dir: [0.0, 1.0, 0.0] };
    let v = drag_to(&n, &base, &grab, &ray, [0.0; AXES]);
    assert!((v[5].abs() - 90.0).abs() < 0.5, "{v:?}");
}

#[test]
fn dragging_a_fixed_part_moves_what_it_sits_on() {
    let s = scene(&[("door", None, IDENTITY), ("knob", None, IDENTITY), ("wall", None, IDENTITY)]);
    let mut knob = InteractNode::new("n_knob", t("knob"));
    knob.attach = Some(t("door"));
    let n = setup(vec![node("door", Preset::Hinge), knob]);
    assert_eq!(draggable_node(&s, &n, &t("knob")).unwrap().id, "n_door");
    assert!(draggable_node(&s, &n, &t("wall")).is_none());
}

#[test]
fn attaching_in_a_circle_is_rejected() {
    let s = scene(&[("a", None, IDENTITY), ("b", None, IDENTITY), ("g", None, IDENTITY), ("c", Some("g"), IDENTITY)]);
    let mut a = node("a", Preset::Hinge);
    let mut b = node("b", Preset::Hinge);
    b.attach = Some(t("a"));
    assert!(setup(vec![a.clone(), b.clone()]).check_attach(&s).is_ok());
    a.attach = Some(t("b"));
    let looped = setup(vec![a, b]);
    assert!(looped.check_attach(&s).is_err());
    // 壞資料也不能當掉
    evaluate(&s, &looped, &values(&[("n_a", 5, 10.0)]));
    let mut g = node("g", Preset::Hinge);
    g.attach = Some(t("c"));
    assert!(setup(vec![g.clone()]).check_attach(&s).is_err());
    g.attach = Some(t("gone"));
    assert!(setup(vec![g]).check_attach(&s).is_err());
}

#[test]
fn ranges_are_validated() {
    let mut n = node("a", Preset::Hinge);
    assert!(n.validate().is_ok());
    n.dofs[5] = Dof::Range { min: 10.0, max: 5.0 };
    assert!(n.validate().is_err());
    n.dofs[5] = Dof::Range { min: 10.0, max: 50.0 };
    assert!(n.validate().is_err(), "範圍沒有包含目前位置");
    n.value[5] = 20.0;
    assert!(n.validate().is_ok());
    n.attach = Some(t("a"));
    assert!(n.validate().is_err());
    let twice = setup(vec![node("a", Preset::Hinge), node("a", Preset::Slider)]);
    assert!(twice.validate().is_err());
}

#[test]
fn json_leaves_out_defaults() {
    let n = node("a", Preset::Slider);
    let text = serde_json::to_string(&n).unwrap();
    assert!(!text.contains("value") && !text.contains("attach"), "{text}");
    assert_eq!(serde_json::from_str::<InteractNode>(&text).unwrap(), n);
}

#[test]
fn placing_a_node_in_world_space_round_trips() {
    let turn = math::quat_to_mat(math::quat_from_axis_angle([0.0, 0.0, 1.0], 0.7));
    let body = math::mul3(&math::translation([5.0, 6.0, 7.0]), &turn, &math::diag_scale([2.0, 3.0, 4.0]));
    let s = scene(&[("a", None, body)]);
    let mut n = node("a", Preset::Hinge);
    let mut want = math::quat_to_mat(math::quat_from_axis_angle([1.0, 1.0, 0.0], 1.1));
    want[12..15].copy_from_slice(&[-3.0, 2.0, 9.0]);
    assert!(place(&s, &mut n, &want));
    let got = node_frame(&s, &setup(vec![n.clone()]), &Values::new(), &n).unwrap();
    assert!(math::max_abs_diff(&got, &want) < 1e-9);
}
