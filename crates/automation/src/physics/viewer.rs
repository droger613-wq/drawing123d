//! 匯出 HTML 的即時物理：用文件的物理設定建好場景，轉成檢視器要的資料。

use super::live::{LiveDoc, live_data, live_doc_of, may_move};
use crate::{ApiError, Code};
use doc::Doc;
use geom::anim::AnimTarget;
use geom::b64;
use geom::interact::{PlayData, object_id};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use sim::physics::PhysBodyKind;
use sim::physics::viewer::{ShapePart, ViewerBody, ViewerJoint};
use std::collections::HashMap;

/// 匯出檔裡看得到的物件與它的順序。
fn shown(interact: &Value) -> HashMap<String, usize> {
    let objects = interact["objects"].as_array().map(Vec::as_slice).unwrap_or_default();
    let shown = objects.iter().enumerate().filter(|(_, o)| !o["glb"].is_null());
    shown.filter_map(|(i, o)| Some((o["id"].as_str()?.to_owned(), i))).collect()
}

/// 只有 2D 面時，沒有東西可以掉落。
fn any_solid(doc: &Doc, keep: &dyn Fn(&AnimTarget) -> bool) -> bool {
    let scene = doc.anim_scene();
    doc.flatten(false).iter().any(|f| keep(&super::flat_target(&scene, f)))
}

/// Bevy 專案的物理，`interact` 是同一次匯出的 [`doc::anim_export::AnimExportPlan::interact`]。
pub fn attach_play<K: GeometryKernel>(doc: &Doc, kernel: &mut K, interact: &Value, play: &mut PlayData) -> Result<(), ApiError> {
    let index = shown(interact);
    let keep = |t: &AnimTarget| index.contains_key(&object_id(t));
    if !any_solid(doc, &keep) {
        return Ok(());
    }
    let asked = play.logic.as_ref().map_or(Value::Null, |l| l["physics"].clone());
    let data = live_data(doc, kernel, &asked, &keep)?;
    play.physics = Some(data.save().map_err(|e| ApiError::new(Code::Internal, e))?);
    Ok(())
}

/// 在 [`doc::anim_export::AnimExportPlan::interact`] 裡補上 `physics`。只算檔案裡看得到的物件。
/// 凹的物件要拆解，可能要幾秒。
pub fn attach_physics<K: GeometryKernel>(doc: &Doc, kernel: &mut K, interact: &mut Value) -> Result<(), ApiError> {
    let index = shown(interact);
    let keep = |t: &AnimTarget| index.contains_key(&object_id(t));
    let scene = doc.anim_scene();
    if !any_solid(doc, &keep) {
        return Ok(());
    }
    let asked = &interact["logic"]["physics"];
    let moves: Vec<String> = serde_json::from_value(asked["moves"].clone()).unwrap_or_default();
    // 有物理積木時由積木決定何時開始，沒有就一打開直接跑
    let auto = asked.is_null();
    let LiveDoc { mut live, targets } = live_doc_of(doc, kernel, &keep)?;
    let out = live.viewer_scene(&may_move(doc, &scene, &targets, &moves));
    let bodies: Vec<Value> = out.bodies.iter().zip(&targets).map(|(b, t)| body_json(b, index[&object_id(t)])).collect();
    let setup = &doc.physics;
    interact["physics"] = json!({
        "auto": auto,
        "gravity": setup.gravity,
        "dt": setup.dt,
        "ground": setup.ground_enabled.then_some(setup.ground_height),
        "shapes": out.shapes.iter().map(|s| s.iter().map(part_json).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "bodies": bodies,
        "joints": out.joints.iter().map(joint_json).collect::<Vec<_>>(),
    });
    Ok(())
}

fn body_json(b: &ViewerBody, object: usize) -> Value {
    json!({
        "object": object,
        "kind": match b.kind {
            PhysBodyKind::Fixed => "fixed",
            PhysBodyKind::Kinematic => "kinematic",
            PhysBodyKind::Dynamic => "dynamic",
            PhysBodyKind::WakeOnHit => "wake_on_hit",
        },
        "start": b.start,
        "density": b.density,
        "friction": b.friction,
        "restitution": b.restitution,
        "bounce": b.bounce,
        "bounceSpeed": b.bounce_speed,
        "linvel": b.linvel,
        "angvel": b.angvel,
        "still": b.still,
        "solid": b.solid,
    })
}

fn joint_json(j: &ViewerJoint) -> Value {
    json!({
        "hinge": j.hinge,
        "a": j.a,
        "b": j.b,
        "frame1": j.frames[0],
        "frame2": j.frames[1],
        "limits": j.limits,
        "motor": j.motor.map(|m| json!({
            "position": m.position,
            "velocity": m.velocity,
            "stiffness": m.stiffness,
            "damping": m.damping,
            "maxForce": m.max_force,
        })),
        "contacts": j.contacts,
    })
}

/// 點與三角形是 little-endian 的 f32／u32，和瀏覽器的陣列相同。
fn part_json(p: &ShapePart) -> Value {
    let floats = |points: &[[f64; 3]]| {
        let raw: Vec<u8> = points.iter().flatten().flat_map(|v| (*v as f32).to_le_bytes()).collect();
        b64::encode(&raw)
    };
    match p {
        ShapePart::Ball { at, radius } => json!({ "at": at, "radius": radius }),
        ShapePart::Cylinder { at, turn, radius, half, border } => {
            json!({ "at": at, "turn": turn, "radius": radius, "half": half, "border": border })
        }
        ShapePart::Solid { points } => json!({ "points": floats(points) }),
        ShapePart::Surface { points, triangles } => {
            let raw: Vec<u8> = triangles.iter().flatten().flat_map(|i| i.to_le_bytes()).collect();
            json!({ "points": floats(points), "tris": b64::encode(&raw) })
        }
    }
}

#[cfg(test)]
#[path = "viewer_tests.rs"]
mod tests;
