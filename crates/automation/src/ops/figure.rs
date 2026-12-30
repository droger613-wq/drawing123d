//! 人物：`info` 的 `figures` 與 `figure_motions_set`。

use crate::{ApiError, Code};
use doc::Doc;
use serde::Deserialize;
use serde_json::{Value, json};
use session::Command;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionSpec {
    pub id: String,
    /// 省略＝名稱不變。
    pub name: Option<String>,
}

/// 只留下列出的動作，依這個順序，可以順便改名。
pub fn motions_set(doc: &Doc, id: &str, motions: &[MotionSpec]) -> Result<Command, ApiError> {
    let figures = doc.figures();
    let figure = figures.iter().find(|f| f.node.id == id);
    let figure = figure.ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到人物：{id}")).with_field("id"))?;
    let mut rig = figure.rig.clone();
    let mut kept = Vec::new();
    for spec in motions {
        let found = figure.rig.motion(&spec.id);
        let mut motion = found.cloned().ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到動作：{}", spec.id)).with_field("motions"))?;
        if let Some(name) = spec.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            motion.name = name.to_owned();
        }
        kept.push(motion);
    }
    rig.motions = kept;
    Ok(Command::SetRig { rig })
}

pub fn figures_json(doc: &Doc) -> Value {
    let one = |f: doc::Figure| {
        let motions = f.rig.motions.iter().map(|m| json!({ "id": m.id, "name": m.name, "secs": m.secs }));
        let bones = f.rig.bones.iter().map(|b| json!({ "name": b.name, "parent": b.parent }));
        json!({
            "id": f.node.id,
            "name": f.node.name,
            "rig": f.rig.id,
            "bones": bones.collect::<Vec<_>>(),
            "motions": motions.collect::<Vec<_>>(),
        })
    };
    Value::Array(doc.figures().into_iter().map(one).collect())
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
