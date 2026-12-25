//! 給離線 HTML 檢視器的互動資料：物件階層、節點與自由度。
//! 檢視器（`tools/glb-viewer/src/interact.js`）用同一套算法重算姿態與拖拉。

use super::model::{InteractSetup, Values};
use super::pose::{draggable_node, node_frame};
use crate::anim::{AnimScene, AnimTarget};
use serde_json::{Value, json};
use std::collections::HashMap;

/// 資料格式版本；之後加入的互動功能另加欄位，不改現有欄位的意義。
const VERSION: u32 = 1;

/// 物件在積木與檢視器裡的寫法：組裝裡的零件是「組裝編號/零件編號」。
pub fn object_id(target: &AnimTarget) -> String {
    match target {
        AnimTarget::Node { id } => id.clone(),
        AnimTarget::Instance { assembly_id, instance_id } => format!("{assembly_id}/{instance_id}"),
    }
}

/// `glb` 是輸出檔裡各物件的 glTF 節點編號。輸出的物件都不能拖時回 `None`，
/// 除非 `always`（有積木時，不能拖的物件也能點）。
pub fn viewer_setup(
    scene: &AnimScene,
    setup: &InteractSetup,
    glb: &HashMap<AnimTarget, usize>,
    always: bool,
) -> Option<Value> {
    if !always && !glb.keys().any(|t| draggable_node(scene, setup, t).is_some()) {
        return None;
    }
    let order = object_order(scene, setup, glb);
    let index: HashMap<&AnimTarget, usize> = order.iter().enumerate().map(|(i, t)| (t, i)).collect();
    let objects: Option<Vec<Value>> = order
        .iter()
        .map(|t| {
            let info = scene.nodes.get(t)?;
            Some(json!({
                "id": object_id(t),
                "name": info.name,
                "parent": info.parent.as_ref().and_then(|p| index.get(p)),
                "rest": scene.rest_world(t)?,
                "glb": glb.get(t),
            }))
        })
        .collect();
    let nodes: Vec<Value> = setup
        .nodes
        .iter()
        .filter_map(|n| {
            let mut out = json!({
                "id": n.id,
                "object": index.get(&n.target)?,
                "attach": n.attach.as_ref().and_then(|a| index.get(a)),
                "frame": node_frame(scene, setup, &Values::new(), n)?,
                "dofs": n.dofs,
                "value": n.value,
            });
            if let Some(t) = &n.track {
                out["track"] = json!(t.geometry());
                out["track"]["follow"] = json!(t.follow);
            }
            Some(out)
        })
        .collect();
    Some(json!({ "version": VERSION, "objects": objects?, "nodes": nodes }))
}

/// 輸出的物件照 glTF 順序，後面接沒有輸出但會影響姿態的承載物件。
fn object_order(scene: &AnimScene, setup: &InteractSetup, glb: &HashMap<AnimTarget, usize>) -> Vec<AnimTarget> {
    let mut out: Vec<AnimTarget> = glb.keys().filter(|t| scene.nodes.contains_key(t)).cloned().collect();
    out.sort_by_key(|t| glb[t]);
    let used = setup.nodes.iter().flat_map(|n| std::iter::once(&n.target).chain(&n.attach));
    for t in used.filter(|t| scene.nodes.contains_key(t)) {
        for a in scene.ancestors(t).into_iter().chain([t.clone()]) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Dof, Grab, Track, InteractNode, Preset, Ray, Values, drag_to, evaluate, evaluate_with, node_base, place};
    use super::*;
    use crate::anim::SceneNodeInfo;
    use crate::anim::math::{self, IDENTITY, M4};
    use serde::Deserialize;

    /// 和 JS 版共用的案例，由 `tools/glb-viewer/test/interact.mjs --write` 產生。
    const CASES: &str = include_str!("../../../../tools/glb-viewer/test/interact-cases.json");

    #[derive(Deserialize)]
    struct Cases {
        setup: Setup,
        draggable: Vec<i64>,
        driven: DrivenCase,
        poses: Vec<PoseCase>,
        drags: Vec<DragCase>,
    }
    #[derive(Deserialize)]
    struct Setup {
        objects: Vec<Object>,
        nodes: Vec<Node>,
    }
    #[derive(Deserialize)]
    struct Object {
        parent: Option<usize>,
        rest: M4,
    }
    #[derive(Deserialize)]
    struct Node {
        object: usize,
        attach: Option<usize>,
        frame: M4,
        dofs: [Dof; 6],
        value: [f64; 6],
        track: Option<Value>,
    }
    #[derive(Deserialize)]
    struct PoseCase {
        values: Vec<[f64; 6]>,
        worlds: Vec<M4>,
    }
    #[derive(Deserialize)]
    struct DrivenCase {
        values: Vec<[f64; 6]>,
        fixed: Vec<(usize, M4)>,
        worlds: Vec<M4>,
    }
    #[derive(Deserialize)]
    struct DragCase {
        values: Vec<[f64; 6]>,
        node: usize,
        at: [f64; 3],
        ray: CaseRay,
        result: [f64; 6],
    }
    #[derive(Deserialize)]
    struct CaseRay {
        orig: [f64; 3],
        dir: [f64; 3],
    }

    fn object(i: usize) -> AnimTarget {
        AnimTarget::node(format!("o{i}"))
    }

    fn build(cases: &Cases) -> (AnimScene, InteractSetup) {
        let mut scene = AnimScene::default();
        for (i, o) in cases.setup.objects.iter().enumerate() {
            let up = o.parent.map_or(IDENTITY, |p| cases.setup.objects[p].rest);
            let info = SceneNodeInfo {
                parent: o.parent.map(object),
                rest_local: math::mul(&math::inverse(&up).unwrap(), &o.rest),
                name: format!("o{i}"),
            };
            scene.nodes.insert(object(i), info);
        }
        let mut setup = InteractSetup::default();
        for (i, n) in cases.setup.nodes.iter().enumerate() {
            let mut node = InteractNode::new(format!("n{i}"), object(n.object));
            assert!(place(&scene, &mut node, &n.frame));
            node.attach = n.attach.map(object);
            node.dofs = n.dofs;
            node.value = n.value;
            node.track = n.track.as_ref().map(|t| {
                let follow = t["follow"].as_bool().unwrap();
                Track::new(serde_json::from_value(t.clone()).unwrap(), follow).unwrap()
            });
            setup.nodes.push(node);
        }
        (scene, setup)
    }

    fn by_id(values: &[[f64; 6]]) -> Values {
        values.iter().enumerate().map(|(i, v)| (format!("n{i}"), *v)).collect()
    }

    #[test]
    fn viewer_and_app_agree_when_a_clip_drives_some_objects() {
        let cases: Cases = serde_json::from_str(CASES).unwrap();
        let (scene, setup) = build(&cases);
        let fixed = cases.driven.fixed.iter().map(|(i, m)| (object(*i), *m)).collect();
        let poses = evaluate_with(&scene, &setup, &by_id(&cases.driven.values), &fixed);
        for (i, want) in cases.driven.worlds.iter().enumerate() {
            let got = crate::anim::eval::world_with(&scene, &poses.local, &object(i)).unwrap();
            assert!(math::max_abs_diff(&got, want) < 1e-6, "物件 {i}：{got:?} {want:?}");
        }
    }

    #[test]
    fn viewer_and_app_agree_on_poses_and_drags() {
        let cases: Cases = serde_json::from_str(CASES).unwrap();
        let (scene, setup) = build(&cases);
        for (i, want) in cases.draggable.iter().enumerate() {
            let got = draggable_node(&scene, &setup, &object(i)).map(|n| n.id.clone());
            assert_eq!(got, (*want >= 0).then(|| format!("n{want}")), "物件 {i}");
        }
        for case in &cases.poses {
            let poses = evaluate(&scene, &setup, &by_id(&case.values));
            for (n, want) in setup.nodes.iter().zip(&case.worlds) {
                let got = poses.world(&scene, &n.target).unwrap();
                assert!(math::max_abs_diff(&got, want) < 1e-6, "{}: {got:?} {want:?}", n.id);
            }
        }
        for case in &cases.drags {
            let values = by_id(&case.values);
            let node = &setup.nodes[case.node];
            let base = node_base(&scene, &setup, &values, node).unwrap();
            let start = case.values[case.node];
            let grab = Grab::new(node, &base, &start, case.at).unwrap();
            let ray = Ray { orig: case.ray.orig, dir: case.ray.dir };
            let got = drag_to(node, &base, &grab, &ray, start);
            for (a, b) in got.iter().zip(case.result) {
                assert!((a - b).abs() < 1e-3, "{}: {got:?} {:?}", node.id, case.result);
            }
        }
    }

    #[test]
    fn exported_setup_matches_what_the_viewer_reads() {
        let cases: Cases = serde_json::from_str(CASES).unwrap();
        let (scene, setup) = build(&cases);
        // 上臂（1）沒有輸出，仍要列出才算得出下臂（2）的位置
        let glb: HashMap<_, _> = [(object(2), 0), (object(5), 1)].into();
        let v = viewer_setup(&scene, &setup, &glb, false).unwrap();
        let objects = v["objects"].as_array().unwrap();
        assert_eq!((&objects[0]["name"], &objects[0]["glb"]), (&json!("o2"), &json!(0)));
        let arm = objects.iter().position(|o| o["name"] == "o1").unwrap();
        assert!(objects[arm]["glb"].is_null());
        assert_eq!(v["nodes"][1]["object"], 0);
        assert_eq!(v["nodes"][1]["attach"], arm);
        let frame: M4 = serde_json::from_value(v["nodes"][1]["frame"].clone()).unwrap();
        assert!(math::max_abs_diff(&frame, &cases.setup.nodes[1].frame) < 1e-9);
        assert_eq!(v["nodes"][1]["dofs"][0], json!({ "kind": "range", "min": -5.0, "max": 25.0 }));
        assert_eq!(v["nodes"][1]["dofs"][1], json!({ "kind": "fixed" }));
        let path = v["nodes"].as_array().unwrap().iter().find(|n| n["track"]["kind"] == "path").unwrap();
        assert_eq!((&path["track"]["closed"], &path["track"]["follow"]), (&json!(true), &json!(true)));
        // 只輸出不能動的物件時不帶互動資料
        assert!(viewer_setup(&scene, &setup, &[(object(6), 0)].into(), false).is_none());
        let still = viewer_setup(&scene, &setup, &[(object(6), 0)].into(), true).unwrap();
        assert_eq!((&still["objects"][0]["id"], &still["objects"][0]["glb"]), (&json!("o6"), &json!(0)));
        let mut fixed = InteractNode::new("x", object(6));
        fixed.dofs = Preset::Hinge.dofs();
        fixed.dofs[5] = Dof::Fixed;
        let only = InteractSetup { nodes: vec![fixed], ..Default::default() };
        assert!(viewer_setup(&scene, &only, &[(object(6), 0)].into(), false).is_none());
    }
}
