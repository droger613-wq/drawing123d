//! 逐動作「碰到就停」：替每個開啟的動作找出它移動的零件首次碰到其他
//! 零件的時間，寫進 `AnimAction::stop`。依開始時間先後計算，前面停下的
//! 動作會影響後面的姿態。只回傳算好的段落，不改文件。

use super::{
    CollisionOptions, CollisionPose, Solid, collect_solids, ignored_pairs, is_ignored,
};
use crate::ApiError;
use crate::physics::flat_target;
use crate::topology::round6;
use doc::Doc;
use geom::anim::eval::Evaluator;
use geom::anim::timing::flatten_schedule;
use geom::anim::{ActionKind, AnimAction, AnimClip, AnimScene, AnimTarget};
use kernel_api::GeometryKernel;
use std::sync::atomic::Ordering;

/// 一個停點：哪個動作、誰碰到誰、段落時間與接觸點。
#[derive(Clone, Debug)]
pub struct StopHit {
    pub action_id: String,
    pub a_name: String,
    pub b_name: String,
    pub time: f64,
    pub point: [f64; 3],
    /// 停下的實體與被碰到的實體：（動畫目標, 第幾個實例）。
    pub mover: (AnimTarget, usize),
    pub other: (AnimTarget, usize),
}

#[derive(Clone, Debug)]
pub struct StopOutcome {
    /// 停點時間已填好的段落。
    pub clip: AnimClip,
    pub hits: Vec<StopHit>,
    pub undetermined: Vec<String>,
    pub cancelled: bool,
}

/// 開了「碰到就停」的動作：開始、結束、id、目標。
struct Pending {
    start: f64,
    end: f64,
    id: String,
    targets: Vec<AnimTarget>,
}

fn pending(clip: &AnimClip) -> Vec<Pending> {
    let mut out: Vec<Pending> = flatten_schedule(clip)
        .iter()
        .filter(|e| e.action.stop.is_some())
        // 物理烘焙與停留不適用：前者已含碰撞反應，後者不移動。
        .filter(|e| {
            !matches!(
                e.action.kind,
                ActionKind::Sampled { .. } | ActionKind::Dwell
            )
        })
        .map(|e| Pending {
            start: e.span.start,
            end: e.span.end,
            id: e.action.id.clone(),
            targets: e.action.all_targets(),
        })
        .collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

fn set_time(list: &mut [AnimAction], id: &str, at: f64) {
    for a in list {
        if a.id == id
            && let Some(s) = &mut a.stop
        {
            s.at = Some(at);
        }
        if let ActionKind::Group { children } = &mut a.kind {
            set_time(children, id, at);
        }
    }
}

/// 同一目標有多個實體時依序編號（與物理模擬的物件鍵同一套）。
fn occurrences(owners: &[AnimTarget]) -> Vec<(AnimTarget, usize)> {
    owners
        .iter()
        .enumerate()
        .map(|(i, o)| (o.clone(), owners[..i].iter().filter(|p| *p == o).count()))
        .collect()
}

/// 比這個動作晚開始的物理烘焙是碰撞的後果，找停點時不算進去：
/// 否則被撞的零件先跑掉，停下的零件就追不到它、直接穿過停點。
fn without_later_physics(clip: &AnimClip, start: f64) -> AnimClip {
    let later: Vec<String> = flatten_schedule(clip)
        .iter()
        .filter(|e| {
            matches!(e.action.kind, ActionKind::Sampled { .. }) && e.span.start > start + 1e-9
        })
        .map(|e| e.action.id.clone())
        .collect();
    let mut out = clip.clone();
    for a in &mut out.actions {
        if later.contains(&a.id) {
            a.disabled = true;
        }
    }
    out
}

/// 算出段落裡每個「碰到就停」動作的停點時間。
pub fn resolve_stops<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    clip: &AnimClip,
    opts: &CollisionOptions,
) -> Result<StopOutcome, ApiError> {
    let mut out = StopOutcome {
        clip: clip.clone(),
        hits: Vec::new(),
        undetermined: Vec::new(),
        cancelled: false,
    };
    geom::anim::touch::clear_stop_times(&mut out.clip);
    let scene = doc.anim_scene();
    let solids = collect_solids(doc, kernel, opts);
    // 與 collect_solids 同一份攤平順序，對出每個實體的動畫目標。
    let owners: Vec<AnimTarget> = doc
        .flatten(false)
        .iter()
        .map(|f| flat_target(&scene, f))
        .collect();
    let keys = occurrences(&owners);
    let todo = pending(&out.clip);
    if let Some(ctl) = &opts.control {
        ctl.total.store(todo.len(), Ordering::Relaxed);
        ctl.done.store(0, Ordering::Relaxed);
    }
    for p in todo {
        let moved: Vec<bool> = owners
            .iter()
            .map(|o| p.targets.iter().any(|t| scene.is_ancestor_or_self(t, o)))
            .collect();
        let search = without_later_physics(&out.clip, p.start);
        let hit = first_hit(
            doc,
            &scene,
            &search,
            &solids,
            &keys,
            &moved,
            &p,
            opts,
            &mut out.undetermined,
        );
        if opts.control.as_ref().is_some_and(|c| c.cancelled()) {
            out.cancelled = true;
            break;
        }
        if let Some(hit) = hit {
            set_time(&mut out.clip.actions, &p.id, round6(hit.time - p.start));
            out.hits.push(hit);
        }
        if let Some(ctl) = &opts.control {
            ctl.done.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(out)
}

/// 動作期間內，被它移動的實體與其他實體最早的接觸。
/// 一開始就貼合或重疊不算（那是配合面或原本的干涉，不能當場凍住）。
#[allow(clippy::too_many_arguments)]
fn first_hit(
    doc: &Doc,
    scene: &AnimScene,
    clip: &AnimClip,
    solids: &[Solid],
    keys: &[(AnimTarget, usize)],
    moved: &[bool],
    p: &Pending,
    opts: &CollisionOptions,
    undetermined: &mut Vec<String>,
) -> Option<StopHit> {
    if p.end <= p.start {
        return None;
    }
    let evaluator = Evaluator::new(scene, clip);
    let pose = CollisionPose {
        doc,
        evaluator: Some(&evaluator),
        scene: Some(scene),
    };
    let ignored = ignored_pairs(opts);
    let mut best: Option<StopHit> = None;
    for (i, a) in solids.iter().enumerate() {
        if !moved.get(i).copied().unwrap_or(false) {
            continue;
        }
        for (j, b) in solids.iter().enumerate() {
            if moved.get(j).copied().unwrap_or(false) || is_ignored(&ignored, a, b) {
                continue;
            }
            let (Some(sa), Some(sb)) = (&a.shape, &b.shape) else {
                undetermined.push(format!("'{}' / '{}': mesh unavailable", a.name, b.name));
                continue;
            };
            let until = best.as_ref().map_or(p.end, |h| h.time);
            let pose_at = |t: f64| {
                let w = pose.worlds_at(t);
                (
                    w.get(&a.key).copied().unwrap_or(a.rest_world),
                    w.get(&b.key).copied().unwrap_or(b.rest_world),
                )
            };
            match sim::first_contact_ctl(
                sa,
                sb,
                &pose_at,
                p.start,
                until,
                opts.tolerance_mm,
                opts.control.as_deref(),
            ) {
                Ok(Some(c))
                    if !c.initial_touch && !c.initial_overlap && c.time > p.start + 1e-9 =>
                {
                    best = Some(StopHit {
                        action_id: p.id.clone(),
                        a_name: a.name.clone(),
                        b_name: b.name.clone(),
                        time: c.time,
                        point: c.point,
                        mover: keys[i].clone(),
                        other: keys[j].clone(),
                    });
                }
                Ok(_) => {}
                Err(e) if e == "cancelled" => return None,
                Err(e) => undetermined.push(format!("'{}' / '{}': {e}", a.name, b.name)),
            }
        }
    }
    best
}
