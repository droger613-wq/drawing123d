//! 解說步驟裡人物要做的事：把名稱或 id 換成文件裡的編號。

use super::anim::TargetSpec;
use crate::{ApiError, Code};
use doc::{Doc, SceneNode, SceneView};
use geom::figure::{FigureAct, Grip, Hold, Rig};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActSpec {
    /// 人物的 id。
    pub figure: String,
    /// 走到哪個入口：id 或名稱。
    pub go: Option<String>,
    /// 拿起哪個物件。
    pub take: Option<TargetSpec>,
    /// 握法；省略＝握長的方向的一端。
    pub grip: Option<GripSpec>,
    /// 把手上的東西放回原來的位置。
    #[serde(default)]
    pub put_back: bool,
    /// 伸手碰哪個物件。
    pub reach: Option<TargetSpec>,
    /// 做哪段動作：id 或名稱。
    pub motion: Option<String>,
    /// 用左手。
    #[serde(default)]
    pub left: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GripSpec {
    pub along: Option<f64>,
    #[serde(default)]
    pub turn: [f64; 3],
}

fn rig_of<'a>(doc: &'a Doc, nodes: &[SceneNode], id: &str) -> Option<&'a Rig> {
    nodes.iter().find_map(|n| match n {
        SceneNode::Group(g) if g.id == id => doc.rig(g.rig.as_ref()?),
        SceneNode::Group(g) => rig_of(doc, &g.children, id),
        _ => None,
    })
}

fn missing(what: &str, key: &str, field: &str) -> ApiError {
    ApiError::new(Code::NotFound, format!("找不到{what}：{key}")).with_field(field)
}

pub fn act_of(doc: &Doc, view: &SceneView<'_>, spec: &ActSpec) -> Result<FigureAct, ApiError> {
    let rig = rig_of(doc, view.nodes, &spec.figure).ok_or_else(|| missing("人物", &spec.figure, "figure"))?;
    let entries = &view.interact.places.entries;
    let go = |key: &String| {
        let found = entries.iter().find(|e| e.id == *key).or_else(|| entries.iter().find(|e| e.name == *key));
        found.map(|e| e.id.clone()).ok_or_else(|| missing("入口", key, "go"))
    };
    let motion = |key: &String| {
        let found = rig.motion(key).or_else(|| rig.motions.iter().find(|m| m.name == *key));
        found.map(|m| m.id.clone()).ok_or_else(|| missing("動作", key, "motion"))
    };
    let hold = match &spec.take {
        Some(_) if spec.put_back => return Err(ApiError::new(Code::Usage, "take 和 put_back 只能給一個").with_field("put_back")),
        Some(tool) => {
            let mut grip = Grip::new(tool.target());
            if let Some(g) = &spec.grip {
                (grip.along, grip.turn) = (g.along.unwrap_or(grip.along), g.turn);
            }
            Hold::Take(grip)
        }
        None if spec.put_back => Hold::Back,
        None => Hold::Keep,
    };
    Ok(FigureAct {
        figure: spec.figure.clone(),
        go: spec.go.as_ref().map(go).transpose()?,
        hold,
        reach: spec.reach.as_ref().map(TargetSpec::target),
        motion: spec.motion.as_ref().map(motion).transpose()?,
        left: spec.left,
    })
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn 人物照名稱找定點和動作() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box", "as": "身體" }),
            json!({ "op": "figure_build", "ids": ["$身體"], "name": "工人" }),
        ])
        .unwrap();
        let figure = s.doc.figures()[0].node.id.clone();
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box" }),
            json!({ "op": "figure_motion_add", "id": figure, "preset": "wave", "name": "打招呼" }),
            json!({ "op": "interact_places_set", "entries": [{ "name": "門口", "at": [300, 0, 0] }] }),
        ])
        .unwrap();
        let tool = s.doc.nodes[1].id().to_owned();
        let step = |act: Value| json!({ "op": "guide_set", "steps": [{ "acts": [act] }] });
        run(&mut s, &[step(json!({ "figure": figure, "go": "門口", "take": { "id": tool }, "motion": "打招呼", "left": true }))]).unwrap();
        let info = info_json(&s.doc, "in-memory");
        let act = &info["guide"]["steps"][0]["acts"][0];
        assert_eq!((&act["go"], &act["left"]), (&json!(s.doc.interact.places.entries[0].id), &json!(true)));
        assert_eq!(act["hold"]["take"]["tool"]["id"], json!(tool));
        assert_eq!(info["guide"]["steps"][0]["missing"], json!([]));
        for bad in [
            json!({ "figure": "沒有" }),
            json!({ "figure": figure, "go": "沒有" }),
            json!({ "figure": figure, "motion": "沒有" }),
            json!({ "figure": figure, "reach": { "id": "沒有" } }),
            json!({ "figure": figure, "take": { "id": tool }, "put_back": true }),
            json!({ "figure": figure, "take": { "id": figure } }),
        ] {
            assert!(run(&mut s, &[step(bad.clone())]).is_err(), "{bad}");
        }
    }
}
