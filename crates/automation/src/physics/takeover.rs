//! 「碰到就停」之後由物理接手：段落最後一組動作裡有接觸停點時，模擬
//! 從碰到那一刻開始。停下的零件不再往前推；被碰到的動態零件帶著撞擊
//! 速度離開。停點在前面組別（後面還有動作）時仍接段落末姿態。

use super::handoff::{HandoffInfo, posed_map};
use super::{BodyMeta, PhysicsOptions};
use crate::ApiError;
use crate::collision::{CollisionOptions, StopHit, resolve_stops};
use doc::Doc;
use geom::anim::eval::Evaluator;
use geom::anim::timing::schedule_list;
use geom::anim::{AnimAction, AnimClip, AnimScene, StartRule};
use geom::physics::BodyKind;
use glam::{DMat4, DVec3};
use kernel_api::GeometryKernel;
use sim::physics::{PhysBody, PhysBodyKind};

/// 撞擊速度上限（mm/s），避免極短動作算出把零件彈飛的速度。
const MAX_SPEED: f64 = 3000.0;
/// 用接觸前這麼長（秒）的平均估計撞擊速度。
const VELOCITY_WINDOW: f64 = 0.1;

#[derive(Clone, Debug)]
pub struct Takeover {
    /// 段落時間（秒）：物理從這一刻開始。
    pub time: f64,
    /// 停點時間已填好的段落。
    pub clip: AnimClip,
    hits: Vec<StopHit>,
}

impl Takeover {
    /// 讓物理動作在接觸時刻開始：加入 `clip` 的最後一組，以延遲定位。
    /// `clip` 是要加入的段落（加入前）。
    pub fn place(&self, clip: &AnimClip, physics: &mut AnimAction) {
        physics.start = StartRule::WithPrevious;
        physics.delay = (self.time - last_group_origin(&clip.actions)).max(0.0);
    }
}

/// 最後一組（最後一個「接續開始」起的平行動作）的起始時間。
fn last_group_origin(actions: &[AnimAction]) -> f64 {
    let head = actions
        .iter()
        .rposition(|a| !a.disabled && a.start == StartRule::AfterPrevious)
        .unwrap_or(0);
    schedule_list(actions, 0.0)
        .into_iter()
        .take(head)
        .flatten()
        .map(|s| s.end)
        .fold(0.0, f64::max)
}

/// 有沒有要接手的接觸；沒有銜接段落、沒開「碰到就停」或沒撞到都回 `None`。
pub(super) fn plan<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &PhysicsOptions,
) -> Result<Option<Takeover>, ApiError> {
    let Some(clip) = opts.handoff_clip.as_ref().and_then(|r| {
        doc.anim_clips
            .iter()
            .find(|c| &c.id == r || &c.name == r)
    }) else {
        return Ok(None);
    };
    if !geom::anim::touch::has_stops(clip) {
        return Ok(None);
    }
    let options = CollisionOptions {
        control: opts.control.clone(),
        ..Default::default()
    };
    let out = resolve_stops(doc, kernel, clip, &options)?;
    if out.cancelled {
        return Ok(None);
    }
    let origin = last_group_origin(&out.clip.actions);
    let mut hits: Vec<StopHit> = out
        .hits
        .into_iter()
        .filter(|h| h.time >= origin)
        .collect();
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    let Some(time) = hits.first().map(|h| h.time) else {
        return Ok(None);
    };
    // 同一瞬間的其他接觸一起接手。
    hits.retain(|h| h.time - time < 1e-3);
    Ok(Some(Takeover {
        time,
        clip: out.clip,
        hits,
    }))
}

/// 把模擬起點設成接觸時刻的姿態，並給被撞的零件撞擊速度。
pub(super) fn apply(
    doc: &Doc,
    scene: &AnimScene,
    takeover: &Takeover,
    metas: &mut [BodyMeta],
    bodies: &mut [PhysBody],
) -> HandoffInfo {
    let ev = Evaluator::new(scene, &takeover.clip);
    let at = posed_map(doc, scene, &ev.eval(takeover.time));
    let window = takeover.time.min(VELOCITY_WINDOW);
    let before = posed_map(doc, scene, &ev.eval(takeover.time - window));
    for (meta, body) in metas.iter_mut().zip(bodies.iter_mut()) {
        let key = (meta.target.clone(), meta.occurrence);
        if let Some(world) = at.get(&key) {
            body.world = *world;
        }
        if meta.kind != BodyKind::Dynamic && meta.kind != BodyKind::WakeOnHit {
            continue;
        }
        let struck = takeover.hits.iter().find(|h| h.other == key);
        let stopped = takeover.hits.iter().any(|h| h.mover == key);
        if stopped {
            body.linvel = [0.0; 3];
        }
        if let Some(h) = struck
            && window > 1e-9
            && let (Some(now), Some(prev)) = (at.get(&h.mover), before.get(&h.mover))
        {
            body.linvel = impact_velocity(now, prev, h.point, window, body);
        }
        if struck.is_some() || stopped {
            // 已經撞到了：不用再等碰撞喚醒。
            meta.kind = BodyKind::Dynamic;
            body.kind = PhysBodyKind::Dynamic;
        }
    }
    HandoffInfo {
        clip_id: takeover.clip.id.clone(),
        clip_name: takeover.clip.name.clone(),
        pushers: Vec::new(),
    }
}

/// 停下的零件在接觸點上的速度（含旋轉，例如門扇掃到零件）。
/// 被撞零件設了反彈方向時，照原本「被喚醒」的規則沿該方向彈出。
fn impact_velocity(
    now: &[f64; 16],
    prev: &[f64; 16],
    point: [f64; 3],
    window: f64,
    body: &PhysBody,
) -> [f64; 3] {
    let point = DVec3::from_array(point);
    let local = DMat4::from_cols_array(now).inverse().transform_point3(point);
    let was = DMat4::from_cols_array(prev).transform_point3(local);
    let velocity = ((point - was) / window).clamp_length_max(MAX_SPEED);
    match body.bounce_dir.map(DVec3::from_array) {
        Some(dir) if dir.length() > 1e-9 => {
            let speed = if body.bounce_speed > 0.0 {
                body.bounce_speed
            } else {
                velocity.length()
            };
            (dir.normalize() * speed).to_array()
        }
        _ => velocity.to_array(),
    }
}
