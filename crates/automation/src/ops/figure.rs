//! 人物：`info` 的 `figures`、`figure_build`、`figure_motion_add` 與 `figure_motions_set`。

use super::check::{not_found_pub, require_top};
use crate::{ApiError, Code, topology};
use doc::{Doc, FigurePlan, SceneNode};
use kernel_api::GeometryKernel;
use geom::figure::{Body, Key, NAMES, Preset, Role};
use glam::DVec3;
use serde::Deserialize;
use serde_json::{Value, json};
use session::{Command, Session};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionSpec {
    pub id: String,
    /// 省略＝名稱不變。
    pub name: Option<String>,
}

pub struct BuildSpec<'a> {
    pub ids: &'a [String],
    pub name: Option<&'a str>,
    pub joints: &'a BTreeMap<String, [f64; 3]>,
    pub parts: &'a BTreeMap<String, String>,
}

fn unknown_name(field: &str, name: &str, all: &[&str]) -> ApiError {
    ApiError::new(Code::Schema, format!("沒有這個骨頭或關節：{name}")).with_field(field).with_hint(format!("可用的名稱：{}", all.join("、")))
}

/// 裝上人形骨架；關節照外形自動擺，再套上指定的位置。
pub fn build<K: GeometryKernel>(session: &Session, kernel: &mut K, spec: &BuildSpec<'_>) -> Result<Command, ApiError> {
    let doc = &session.doc;
    require_top(doc, spec.ids)?;
    let group = match spec.ids {
        [id] => doc.get(id).filter(|n| matches!(n, SceneNode::Group(_))),
        _ => None,
    };
    let back = group.and_then(|g| doc.world_of(g.id())).unwrap_or_default().inverse();
    let mut points = Vec::new();
    let mut centers = HashMap::new();
    for f in doc.flatten(true).iter().filter(|f| spec.ids.iter().any(|id| id == f.top_id)) {
        let mesh = kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?.mesh;
        let b = topology::world_bbox(&mesh, &(back * f.world));
        let (min, max) = (DVec3::from(b.min), DVec3::from(b.max));
        let to = back * f.world;
        points.extend(mesh.positions.chunks_exact(3).map(|p| to.transform_point3(DVec3::new(p[0].into(), p[1].into(), p[2].into()))));
        centers.insert(f.id.to_owned(), ((min + max) * 0.5).to_array());
    }
    if centers.is_empty() {
        return Err(ApiError::new(Code::Op, "人物要有至少一個物件"));
    }
    let known = doc.figures().iter().find(|f| spec.ids.contains(&f.node.id)).and_then(|f| Body::of(f.rig));
    let mut body = known.unwrap_or_else(|| Body::fit(&points));
    for (name, at) in spec.joints {
        let i = NAMES.iter().position(|n| n == name).ok_or_else(|| unknown_name("joints", name, &NAMES))?;
        body.points[i] = *at;
    }
    let mut fixed = HashMap::new();
    for (id, bone) in spec.parts {
        if !centers.contains_key(id) {
            return Err(not_found_pub(id).with_field("parts"));
        }
        let role = Role::from_name(bone).ok_or_else(|| unknown_name("parts", bone, &NAMES[..Role::ALL.len()]))?;
        fixed.insert(id.clone(), role);
    }
    let name = spec.name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("人物").to_owned();
    Ok(Command::BuildFigure { plan: Box::new(FigurePlan { ids: spec.ids.to_vec(), name, body, centers, fixed }) })
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeySpec {
    pub secs: f64,
    /// 骨頭名稱 → 繞 X、Y、Z 軸的度數，從立正算起。
    #[serde(default)]
    pub turns: BTreeMap<String, [f64; 3]>,
    /// 腳留在原地（蹲、坐）。
    #[serde(default)]
    pub still: bool,
}

/// 目前場景裡的人物。
fn figure_of<'a>(doc: &'a Doc, id: &str) -> Result<doc::Figure<'a>, ApiError> {
    let found = doc.figures().into_iter().find(|f| f.node.id == id);
    found.ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到人物：{id}")).with_field("id"))
}

pub fn motion_add(doc: &Doc, id: &str, name: Option<&str>, preset: Option<&str>, keys: Option<&[KeySpec]>) -> Result<Command, ApiError> {
    let mut rig = figure_of(doc, id)?.rig.clone();
    let (keys, known) = match (preset, keys) {
        (Some(p), None) => {
            let names = Preset::ALL.map(Preset::name).join("、");
            let found = Preset::from_name(p);
            let found = found.ok_or_else(|| ApiError::new(Code::Schema, format!("沒有這個內建動作：{p}")).with_field("preset").with_hint(names))?;
            (found.keys(), found.name())
        }
        (None, Some(keys)) => (keys.iter().map(key_of).collect::<Result<Vec<_>, _>>()?, "動作"),
        _ => return Err(ApiError::new(Code::Schema, "preset 和 keys 要剛好給一個")),
    };
    let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or(known);
    let motion = rig.motion_from_keys(name.to_owned(), &keys).map_err(|e| ApiError::new(Code::Op, e))?;
    rig.motions.push(motion);
    Ok(Command::SetRig { rig })
}

fn key_of(k: &KeySpec) -> Result<Key, ApiError> {
    let one = |(name, deg): (&String, &[f64; 3])| {
        let role = Role::from_name(name).ok_or_else(|| unknown_name("keys", name, &NAMES[..Role::ALL.len()]))?;
        Ok((role, *deg))
    };
    Ok(Key { secs: k.secs, turns: k.turns.iter().map(one).collect::<Result<_, ApiError>>()?, still: k.still })
}

/// 只留下列出的動作，依這個順序，可以順便改名。
pub fn motions_set(doc: &Doc, id: &str, motions: &[MotionSpec]) -> Result<Command, ApiError> {
    let figure = figure_of(doc, id)?;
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
        let joints = Body::of(f.rig).map(|b| NAMES.iter().zip(b.points).map(|(n, p)| ((*n).to_owned(), json!(p))).collect::<serde_json::Map<_, _>>());
        json!({
            "id": f.node.id,
            "name": f.node.name,
            "rig": f.rig.id,
            "bones": bones.collect::<Vec<_>>(),
            "joints": joints,
            "motions": motions.collect::<Vec<_>>(),
        })
    };
    Value::Array(doc.figures().into_iter().map(one).collect())
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
