//! 段落銜接：模擬接前段末姿態起跑，前段移動中的固定物件延續推擠。
//! 從 `physics.rs` 拆出，避免該檔超過非測試 800 行目標；介面只給
//! 父模組（`pub(super)`），公開行為不變。

use super::{BodyMeta, PhysicsOptions, flat_target};
use crate::{ApiError, Code};
use doc::Doc;
use geom::anim::eval::Evaluator;
use geom::anim::{AnimScene, AnimTarget};
use geom::physics::{BodyKind, PhysicsSetup};
use glam::{DMat4, DQuat, DVec3};
use sim::physics::{PhysBody, PhysBodyKind};
use std::collections::HashMap;

/// 段落銜接資訊（報告用）：接哪一段、哪些物件延續推擠。
pub(super) struct HandoffInfo {
    pub(super) clip_id: String,
    pub(super) clip_name: String,
    pub(super) pushers: Vec<String>,
}

/// 某時刻各實體的世界矩陣，以（目標, 第幾個實例）為鍵。
pub(super) fn posed_map(
    doc: &Doc,
    scene: &AnimScene,
    poses: &geom::anim::eval::Poses,
) -> HashMap<(AnimTarget, usize), [f64; 16]> {
    let posed = doc.flatten_posed(false, scene, poses);
    let mut occ: HashMap<AnimTarget, usize> = HashMap::new();
    let mut map = HashMap::new();
    for flat in &posed {
        let target = flat_target(scene, flat);
        let e = occ.entry(target.clone()).or_insert(0);
        map.insert((target, *e), flat.world.to_cols_array());
        *e += 1;
    }
    map
}

/// 段落銜接：模擬起點改為銜接段落的末姿態；前段最後 0.5 秒正在
/// 移動的固定物件轉運動學推擠者，延續其接近速度衰減跟隨
/// （`follow_through_track`）。只用末速度會被 ease 結尾的零速度
/// 騙掉（前段 ease_in_out 撞到時末速度≈0，推不動），故用最後
/// 0.5 秒平均速度估計接近速度。動態／碰撞後動態只換起點姿態；
/// 運動學物件照自己的軌跡。沒給 `handoff_clip` 回 `None`（舊行為）。
pub(super) fn apply_handoff(
    doc: &Doc,
    scene: &AnimScene,
    setup: &PhysicsSetup,
    metas: &mut [BodyMeta],
    bodies: &mut [PhysBody],
    opts: &PhysicsOptions,
) -> Result<Option<HandoffInfo>, ApiError> {
    let Some(clip_ref) = &opts.handoff_clip else {
        return Ok(None);
    };
    let clip = doc
        .anim_clips
        .iter()
        .find(|c| &c.id == clip_ref || &c.name == clip_ref)
        .ok_or_else(|| {
            ApiError::new(Code::NotFound, format!("找不到銜接段落：{clip_ref}"))
                .with_field("handoff_clip")
        })?;
    let ev = Evaluator::new(scene, clip);
    let end = ev.duration;
    let end_map = posed_map(doc, scene, &ev.eval(end));
    let window = end.min(0.5);
    let prev_map = if window > 1e-9 {
        posed_map(doc, scene, &ev.eval(end - window))
    } else {
        HashMap::new()
    };
    let mut pushers = Vec::new();
    for (i, meta) in metas.iter_mut().enumerate() {
        let key = (meta.target.clone(), meta.occurrence);
        let Some(world) = end_map.get(&key) else {
            continue;
        };
        bodies[i].world = *world;
        if meta.kind != BodyKind::Fixed || window <= 1e-9 {
            continue;
        }
        let Some(prev) = prev_map.get(&key) else {
            continue;
        };
        if let Some(track) = follow_through_track(world, prev, window, setup.duration) {
            bodies[i].kind = PhysBodyKind::Kinematic;
            bodies[i].kinematic_track = track;
            meta.pusher = true;
            pushers.push(meta.name.clone());
        }
    }
    Ok(Some(HandoffInfo {
        clip_id: clip.id.clone(),
        clip_name: clip.name.clone(),
        pushers,
    }))
}

/// 推擠跟隨軌跡：由末姿態沿接近速度（最後 `window` 秒平均）衰減
/// 前進，時間常數 0.2 秒，總位移＝速度×0.2（上限平移 100 mm、
/// 旋轉 0.5 rad），之後停住。幾乎沒在動回 `None`（維持固定）。
fn follow_through_track(
    end: &[f64; 16],
    prev: &[f64; 16],
    window: f64,
    duration: f64,
) -> Option<Vec<(f64, [f64; 16])>> {
    const TAU: f64 = 0.2;
    let (scale, q_end, t_end) = DMat4::from_cols_array(end).to_scale_rotation_translation();
    let (_, q_prev, t_prev) = DMat4::from_cols_array(prev).to_scale_rotation_translation();
    let mut vel = (t_end - t_prev) / window;
    let speed = vel.length();
    if speed * TAU > 100.0 {
        vel *= 100.0 / (speed * TAU);
    }
    let mut q_delta = (q_end * q_prev.inverse()).normalize();
    if q_delta.w < 0.0 {
        q_delta = DQuat::from_xyzw(-q_delta.x, -q_delta.y, -q_delta.z, -q_delta.w);
    }
    let angle = 2.0 * q_delta.w.clamp(-1.0, 1.0).acos();
    let sin_half = (angle / 2.0).sin();
    let (axis, omega) = if angle > 1e-9 && sin_half > 1e-9 {
        let axis = DVec3::new(q_delta.x, q_delta.y, q_delta.z) / sin_half;
        (axis.normalize(), (angle / window).min(0.5 / TAU))
    } else {
        (DVec3::Z, 0.0)
    };
    if speed < 1.0 && omega < 0.01 {
        return None;
    }
    let mut times = vec![0.0];
    let mut t = 0.05;
    while t < duration.min(1.0) {
        times.push(t);
        t += 0.05;
    }
    if duration > 0.0 {
        times.push(duration.min(1.0));
        if duration > 1.0 {
            times.push(duration);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    Some(
        times
            .into_iter()
            .map(|s| {
                let k = TAU * (1.0 - (-s / TAU).exp());
                let rot = if omega > 0.0 {
                    (DQuat::from_axis_angle(axis, omega * k) * q_end).normalize()
                } else {
                    q_end
                };
                (
                    s,
                    DMat4::from_scale_rotation_translation(scale, rot, t_end + vel * k)
                        .to_cols_array(),
                )
            })
            .collect(),
    )
}

