//! 入口換成程式直接用得到的樣子：哪個物件要搬、搬多少。

use crate::anim::math::{self, M4};
use crate::figure::{Bounds, node_bounds};
use crate::glb::{GlbSceneNode, to_gltf_matrix};
use crate::interact::arrive;
use serde_json::{Value, json};

fn world(nodes: &[GlbSceneNode], node: Option<usize>) -> M4 {
    let Some(n) = node.and_then(|i| nodes.get(i)) else { return math::IDENTITY };
    math::mul(&world(nodes, n.parent), &n.local)
}

/// `entry` 是 `{ id, at, turn, node }`（`Doc::scenes_export_plan`），`boxes` 是各網格自己座標的外框。
/// `by` 是整個模型座標裡的移動（mm），`place` 是搬過之後在上一層的位置（公尺、Y 朝上）。
pub fn landing(entry: &Value, nodes: &[GlbSceneNode], boxes: &[Option<Bounds>]) -> Value {
    let mut out = json!({ "id": entry["id"] });
    let found = entry["node"].as_u64().and_then(|i| {
        let node = nodes.get(i as usize)?;
        let at: [f64; 3] = serde_json::from_value(entry["at"].clone()).ok()?;
        let by = arrive(at, entry["turn"].as_f64().unwrap_or(0.0), node_bounds(nodes, boxes, i as usize)?);
        let up = world(nodes, node.parent);
        let place = math::mul(&math::mul3(&math::inverse(&up)?, &by, &up), &node.local);
        Some(json!({ "object": node.extras.as_ref()?["d123"]["id"], "by": by, "place": to_gltf_matrix(&place) }))
    });
    if let Some(found) = found {
        out["land"] = found;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_says_where_the_object_goes() {
        let node = |id: &str, parent, x: f64, mesh| {
            let extras = Some(json!({ "d123": { "id": id, "name": "" } }));
            GlbSceneNode { name: id.into(), extras, parent, local: math::translation([x, 0.0, 0.0]), mesh }
        };
        let nodes = [node("g_1", None, 100.0, None), node("s_1", Some(0), 50.0, Some(0))];
        let boxes = [Some(([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0]))];
        let out = landing(&json!({ "id": "e", "at": [0.0, 200.0, 30.0], "turn": 0.0, "node": 1 }), &nodes, &boxes);
        let by: M4 = serde_json::from_value(out["land"]["by"].clone()).unwrap();
        assert_eq!((math::origin(&by), &out["land"]["object"]), ([-150.0, 200.0, 30.0], &json!("s_1")));
        // 上一層在 100，所以在它裡面是 -100；換成公尺、Y 朝上
        let place: M4 = serde_json::from_value(out["land"]["place"].clone()).unwrap();
        assert!(math::dist(math::origin(&place), [-0.1, 0.03, -0.2]) < 1e-9, "{place:?}");
        assert!(landing(&json!({ "id": "e", "at": [0.0, 0.0, 0.0], "turn": 0.0, "node": null }), &nodes, &boxes).get("land").is_none());
    }
}
