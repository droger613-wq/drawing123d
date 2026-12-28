//! 互動節點的操作：放置節點與自由度、刪除、把物件移到指定的自由度值。

use super::anim::TargetSpec;
use crate::{ApiError, Code, Kernel};
use doc::Doc;
use geom::anim::{AnimTarget, math};
use geom::interact::{AXES, Dof, InteractNode, Track, TrackShape, Values, node_frame, place, set_track};
use serde::Deserialize;
use serde_json::{Value, json};
use session::{Command, Session};
use std::collections::BTreeMap;
use viewport::axis::{edge_shape, face_shape};

const KEYS: [&str; AXES] = ["tx", "ty", "tz", "rx", "ry", "rz"];

/// `"fixed"`、`"free"` 或 `[最小, 最大]`。
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum DofSpec {
    Range([f64; 2]),
    Word(DofWord),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DofWord {
    Fixed,
    Free,
}

impl DofSpec {
    fn dof(&self) -> Dof {
        match self {
            Self::Range([min, max]) => Dof::Range { min: *min, max: *max },
            Self::Word(DofWord::Fixed) => Dof::Fixed,
            Self::Word(DofWord::Free) => Dof::Free,
        }
    }
}

pub struct NodeSet<'a> {
    pub target: &'a TargetSpec,
    pub pos: Option<[f64; 3]>,
    pub rot_deg: Option<[f64; 3]>,
    pub dofs: &'a BTreeMap<String, DofSpec>,
    pub attach: Option<&'a TargetSpec>,
}

fn axis(key: &str, field: &str) -> Result<usize, ApiError> {
    KEYS.iter().position(|k| *k == key).ok_or_else(|| {
        ApiError::new(Code::Schema, format!("不認得的自由度：{key}"))
            .with_field(field)
            .with_hint("可用 tx、ty、tz、rx、ry、rz")
    })
}

/// 建立或修改物件的節點。沒給位置時放在物件原點、方向同世界軸；沒列出的自由度為固定。
pub fn node_set(doc: &Doc, a: NodeSet<'_>) -> Result<Command, ApiError> {
    let target = a.target.target();
    let scene = doc.anim_scene_nodes();
    let Some(world) = scene.rest_world(&target) else {
        return Err(ApiError::new(Code::NotFound, "找不到要加節點的物件").with_field("target"));
    };
    let old = doc.interact.node_for(&target);
    let mut node = InteractNode::new(old.map_or_else(|| doc::new_id("node"), |n| n.id.clone()), target);
    node.attach = a.attach.map(TargetSpec::target);
    for (key, spec) in a.dofs {
        node.dofs[axis(key, "dofs")?] = spec.dof();
    }
    let mut frame = math::quat_to_mat(doc::euler_deg_to_quat(a.rot_deg.unwrap_or_default()));
    frame[12..15].copy_from_slice(&a.pos.unwrap_or_else(|| math::origin(&world)));
    if !place(&scene, &mut node, &frame) {
        return Err(ApiError::new(Code::Op, "節點的位置或方向不正確"));
    }
    Ok(Command::UpsertInteractNode { node })
}

pub struct TrackSet<'a> {
    pub target: &'a TargetSpec,
    pub source: &'a str,
    pub edge: Option<u32>,
    pub face: Option<u32>,
    pub entity: Option<&'a str>,
    pub contact: Option<[f64; 3]>,
    pub follow: bool,
    pub range: Option<[f64; 2]>,
}

/// 讓物件沿著線、邊或面移動；取代物件原來的節點。
pub fn track_set(session: &Session, kernel: &mut Kernel, a: &TrackSet<'_>) -> Result<Command, ApiError> {
    let doc = &session.doc;
    let target = a.target.target();
    let scene = doc.anim_scene_nodes();
    let Some(world) = scene.rest_world(&target) else {
        return Err(ApiError::new(Code::NotFound, "找不到要加節點的物件").with_field("target"));
    };
    let shape = track_shape(session, kernel, a)?;
    let id = doc.interact.node_for(&target).map_or_else(|| doc::new_id("node"), |n| n.id.clone());
    let mut node = InteractNode::new(id, target);
    let contact = a.contact.unwrap_or_else(|| math::origin(&world));
    set_track(&scene, &mut node, Some(AnimTarget::node(a.source)), &shape, contact, a.follow)
        .map_err(|e| ApiError::new(Code::Op, e))?;
    if let Some([min, max]) = a.range {
        let Some((length, closed)) = node.track.as_ref().and_then(Track::path_length) else {
            return Err(ApiError::new(Code::Schema, "range 只用於線與邊").with_field("range"));
        };
        if !closed && (min < 0.0 || max > length) {
            return Err(ApiError::new(Code::Schema, format!("range 要在 0 到 {length:.3} 之間")).with_field("range"));
        }
        node.dofs[0] = Dof::Range { min, max };
    }
    Ok(Command::UpsertInteractNode { node })
}

fn track_shape(session: &Session, kernel: &mut Kernel, a: &TrackSet<'_>) -> Result<TrackShape, ApiError> {
    if a.edge.is_none() && a.face.is_none() {
        if matches!(session.doc.find(a.source), Some(doc::SceneNode::Solid(_))) {
            return Err(ApiError::new(Code::Schema, "source_id 是實體時要指定 edge 或 face")
                .with_field("source_id")
                .with_hint("用 query --edges 或 --faces 查編號"));
        }
        return session.doc.sketch_track(a.source, a.entity).map_err(|e| ApiError::new(Code::NotFound, e));
    }
    let (mesh, world) = super::check::solid_mesh_world(session, kernel, a.source)?;
    let shape = match (a.edge, a.face) {
        (Some(edge), None) => edge_shape(&mesh, edge, world.as_mat4()),
        (None, Some(face)) => face_shape(&mesh, face, world.as_mat4()),
        _ => return Err(ApiError::new(Code::Schema, "edge 與 face 只能給一個")),
    };
    shape.ok_or_else(|| {
        ApiError::new(Code::NotFound, "實體沒有這個編號的邊或面").with_hint("用 query --edges 或 --faces 查編號")
    })
}

fn track_json(t: &Track) -> Value {
    match t.path_length() {
        Some((length, closed)) => json!({ "kind": "path", "length": length, "closed": closed, "follow": t.follow }),
        None => json!({ "kind": "surface", "follow": t.follow }),
    }
}

/// 把節點的自由度移到指定值（mm／度），沒列出的維持目前值。
pub fn pose_apply(doc: &Doc, id: &str, values: &BTreeMap<String, f64>) -> Result<Command, ApiError> {
    let Some(node) = doc.interact.node(id) else {
        return Err(ApiError::new(Code::NotFound, "找不到這個節點").with_hint("用 info 的 interact_nodes 查節點 id"));
    };
    let mut v = node.value;
    for (key, value) in values {
        let i = axis(key, "values")?;
        if !node.dofs[i].is_open() {
            return Err(ApiError::new(Code::Op, format!("自由度 {key} 是固定的，不能移動")).with_field("values"));
        }
        if node.dofs[i].clamp(*value) != *value {
            return Err(ApiError::new(Code::Op, format!("自由度 {key} 的值 {value} 超出範圍")).with_field("values"));
        }
        v[i] = *value;
    }
    Ok(Command::ApplyInteractPose { values: Values::from([(id.to_owned(), v)]) })
}

fn dof_json(d: &Dof) -> Value {
    match d {
        Dof::Fixed => json!("fixed"),
        Dof::Free => json!("free"),
        Dof::Range { min, max } => json!([min, max]),
    }
}

/// `info` 的 `interact_nodes`：位置是世界座標。
pub fn nodes_json(doc: &Doc) -> Value {
    let scene = doc.anim_scene_nodes();
    let target = |t: &AnimTarget| match t {
        AnimTarget::Node { id } => json!({ "id": id }),
        AnimTarget::Instance { assembly_id, instance_id } => {
            json!({ "assembly_id": assembly_id, "instance_id": instance_id })
        }
    };
    let nodes = doc.interact.nodes.iter().map(|n| {
        let pos = node_frame(&scene, &doc.interact, &Values::new(), n).map(|f| math::origin(&f));
        let pick = |f: &dyn Fn(usize) -> Value| -> serde_json::Map<String, Value> {
            KEYS.iter().enumerate().map(|(i, k)| ((*k).to_owned(), f(i))).collect()
        };
        json!({
            "id": n.id,
            "target": target(&n.target),
            "attach": n.attach.as_ref().map(target),
            "pos": pos,
            "dofs": pick(&|i| dof_json(&n.dofs[i])),
            "values": pick(&|i| json!(n.value[i])),
            "track": n.track.as_ref().map(track_json),
        })
    });
    Value::Array(nodes.collect())
}

#[cfg(test)]
mod tests {
    use crate::args::ExportArgs;
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::json;
    use session::Session;

    #[test]
    fn 節點可建立並移到指定的值() {
        let mut api = Api::new(Paths::unrestricted());
        let mut session = Session::default();
        let ops = [
            json!({ "op": "add_prim", "kind": "box", "pos": [10, 0, 0], "as": "door" }),
            json!({ "op": "interact_node_set", "target": { "id": "$door" }, "pos": [0, 0, 0],
                    "dofs": { "rz": [0, 90] }, "as": "n" }),
            json!({ "op": "interact_pose_apply", "id": "$n", "values": { "rz": 90 } }),
        ];
        api.run_batch(&mut session, &ops, &BatchOptions::default()).unwrap();
        let p = session.doc.nodes[0].transform().p;
        assert!(p[0].abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9, "{p:?}");
        let info = info_json(&session.doc, "in-memory");
        let node = &info["interact_nodes"][0];
        assert_eq!(node["dofs"]["rz"], json!([0.0, 90.0]));
        assert_eq!(node["dofs"]["tx"], "fixed");
        assert_eq!(node["values"]["rz"], 90.0);
        for bad in [json!({ "rz": 120 }), json!({ "tx": 5 }), json!({ "x": 5 })] {
            let op = json!({ "op": "interact_pose_apply", "id": node["id"], "values": bad });
            assert!(api.run_batch(&mut session, &[op], &BatchOptions::default()).is_err());
        }
    }

    #[test]
    fn html_帶著可拖動的節點與_2d_面() {
        let dir = crate::test_dir("interact-html");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let ops = json!([
            { "op": "add_prim", "kind": "box", "pos": [10, 0, 0], "as": "arm" },
            { "op": "add_face", "kind": "rect", "params": { "w": 20, "d": 20 }, "as": "card" },
            { "op": "interact_node_set", "target": { "id": "$arm" }, "pos": [0, 0, 0], "dofs": { "rz": [0, 90] } },
            { "op": "interact_node_set", "target": { "id": "$card" }, "attach": { "id": "$arm" }, "dofs": { "tx": "free" } },
        ]);
        api.create(&crate::args::NewArgs { file: "a.d123".into(), force: false }).unwrap();
        api.run(&crate::args::RunArgs {
            file: "a.d123".into(),
            ops: ops.as_array().unwrap().clone(),
            in_place: true,
            ..Default::default()
        })
        .unwrap();
        let mut export = |out: &str, include: Option<&str>| {
            let args = ExportArgs {
                file: "a.d123".into(),
                out: out.into(),
                include: include.map(str::to_owned),
                force: true,
                ..Default::default()
            };
            api.export(&args).map(|v| (v["interact_nodes"].clone(), v["meshes"].clone()))
        };
        assert_eq!(export("a.html", None).unwrap(), (json!(2), json!(2)));
        assert_eq!(export("a.html", Some("interact")).unwrap(), (json!(2), json!(2)));
        // 只放動畫時維持原樣：沒有節點，也不輸出 2D 面
        assert_eq!(export("a.html", Some("animation")).unwrap(), (json!(0), json!(1)));
        assert!(export("a.html", Some("x")).is_err());
        // Bevy 專案用同樣的寫法選內容
        assert_eq!(export("a.zip", None).unwrap(), (json!(2), json!(2)));
        assert_eq!(export("a.zip", Some("animation")).unwrap(), (json!(0), json!(1)));
    }

    #[test]
    fn 物件可沿草圖與圓柱面移動() {
        let mut api = Api::new(Paths::unrestricted());
        let mut session = Session::default();
        let ops = json!([
            { "op": "add_prim", "kind": "box", "params": { "w": 4, "d": 4, "h": 4 }, "pos": [15, 0, 0], "as": "a" },
            { "op": "add_prim", "kind": "box", "params": { "w": 4, "d": 4, "h": 4 }, "pos": [0, 30, 0], "as": "b" },
            { "op": "add_prim", "kind": "cylinder", "params": { "r": 10, "h": 20 }, "as": "post" },
            { "op": "add_sketch", "entities": [{ "type": "circle", "c": [0, 0], "r": 30 }], "as": "ring" },
            { "op": "interact_track_set", "target": { "id": "$b" }, "source_id": "$ring", "as": "n" },
            { "op": "interact_pose_apply", "id": "$n", "values": { "tx": 0 } },
        ]);
        api.run_batch(&mut session, ops.as_array().unwrap(), &BatchOptions::default()).unwrap();
        let ids: Vec<String> = session.doc.nodes.iter().map(|n| n.id().to_owned()).collect();
        let origin = session.doc.world_of(&ids[1]).unwrap().w_axis;
        // 圓以短直線取樣，誤差約 0.01 mm
        assert!((origin.x - 30.0).abs() < 0.02 && origin.y.abs() < 0.02, "{origin}");
        let (mesh, _) = crate::ops::check::solid_mesh_world(&session, &mut api.kernel, &ids[2]).unwrap();
        let side = (0..mesh.faces.len() as u32)
            .find(|f| viewport::axis::round_face(&mesh, *f, glam::Mat4::IDENTITY).is_some())
            .unwrap();
        let ops = json!([{ "op": "interact_track_set", "target": { "id": ids[0] }, "source_id": ids[2], "face": side }]);
        api.run_batch(&mut session, ops.as_array().unwrap(), &BatchOptions::default()).unwrap();
        let info = info_json(&session.doc, "in-memory");
        let node = info["interact_nodes"].as_array().unwrap().iter().find(|n| n["target"]["id"] == ids[0].as_str()).unwrap();
        assert_eq!((&node["dofs"]["rz"], &node["track"]), (&json!("free"), &json!(null)));
        assert_eq!(node["attach"]["id"], ids[2].as_str());
    }
}
