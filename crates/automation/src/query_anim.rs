//! `query --anim`、`query --clip <id> --t <秒>`（0.32.0）：動畫段落、動作排程、
//! 診斷與某一秒的姿態。給自動驗收比對：桌面與網頁版播放同一份段落時，
//! 同一秒的姿態與這裡一致。

use crate::args::QueryArgs;
use crate::project;
use crate::topology::round6;
use crate::{Api, ApiError, ApiResult, Code};
use doc::quat_to_euler_deg;
use geom::anim::eval::Evaluator;
use geom::anim::math::{M4, decompose};
use geom::anim::timing::{clip_duration, export_length, schedule_list};
use geom::anim::{ActionKind, AnimAction, AnimClip, AnimDiag, AnimScene, AnimTarget};
use serde_json::{Value, json};

impl Api {
    pub(crate) fn query_anim(&mut self, a: &QueryArgs) -> ApiResult {
        let loaded = project::load(&self.paths, &a.file)?;
        let doc = &loaded.session.doc;
        let file = loaded.path.display().to_string();
        match (&a.clip, a.t) {
            (Some(clip_id), Some(t)) => {
                if !t.is_finite() {
                    return Err(
                        ApiError::new(Code::Schema, "時間 t 必須為有限數值").with_field("t")
                    );
                }
                let clip = doc.anim_clip(clip_id).ok_or_else(|| {
                    ApiError::new(Code::NotFound, format!("找不到動畫段落：{clip_id}"))
                        .with_hint("先用 query --anim 查目前的段落 id")
                })?;
                let scene = doc.anim_scene();
                let ev = Evaluator::new(&scene, clip);
                let poses = ev.eval(t);
                let mut targets: Vec<&AnimTarget> = poses.local.keys().collect();
                targets.sort();
                let list: Vec<Value> = targets
                    .into_iter()
                    .map(|tg| {
                        let local = poses.local[tg];
                        let world = poses.world(&scene, tg);
                        json!({
                            "target": tg,
                            "name": scene.nodes.get(tg).map(|n| n.name.clone()),
                            "local": pose_json(&local),
                            "world": world.as_ref().map(pose_json),
                        })
                    })
                    .collect();
                let mut diags = ev.diags.clone();
                diags.extend(ev.check_singular(t));
                Ok(json!({
                    "file": file,
                    "clip": { "id": clip.id, "name": clip.name },
                    "t": t,
                    "duration": round6(clip_duration(clip)),
                    "poses": list,
                    "diags": diags_json(&diags),
                }))
            }
            (Some(_), None) => {
                Err(ApiError::new(Code::Usage, "查姿態要同時給 clip 與 t（秒）").with_field("t"))
            }
            (None, Some(_)) => {
                Err(ApiError::new(Code::Usage, "查姿態要同時給 clip 與 t（秒）").with_field("clip"))
            }
            (None, None) => {
                let scene = doc.anim_scene();
                let clips: Vec<Value> = doc
                    .anim_clips
                    .iter()
                    .map(|c| clip_json(&scene, c))
                    .collect();
                Ok(json!({ "file": file, "clips": clips }))
            }
        }
    }
}

fn clip_json(scene: &AnimScene, clip: &AnimClip) -> Value {
    let total = clip_duration(clip);
    let ev = Evaluator::new(scene, clip);
    json!({
        "id": clip.id,
        "name": clip.name,
        "loop_mode": clip.play.loop_mode,
        "export_repeats": clip.play.export_repeats,
        "duration": round6(total),
        "export_length": round6(export_length(clip.play.loop_mode, total, clip.play.export_repeats)),
        "controlled": clip.controlled(),
        "actions": actions_json(scene, &clip.actions, 0.0),
        "diags": diags_json(&ev.diags),
    })
}

fn actions_json(scene: &AnimScene, list: &[AnimAction], origin: f64) -> Vec<Value> {
    let spans = schedule_list(list, origin);
    list.iter()
        .zip(spans)
        .map(|(a, span)| {
            let mut v = json!({
                "id": a.id,
                "name": a.name,
                "type": kind_name(&a.kind),
                "targets": a.all_targets(),
                "frame": a.frame,
                "start": a.start,
                "delay": a.delay,
                "duration": a.duration,
                "easing": a.easing,
                "reversed": a.reversed,
                "disabled": a.disabled,
                "span": span.map(|s| json!({ "start": round6(s.start), "end": round6(s.end) })),
                "motion": a.kind,
            });
            if let (ActionKind::Group { children }, Some(s)) = (&a.kind, span) {
                v["motion"] = json!({ "type": "group" });
                v["children"] = Value::Array(actions_json(scene, children, s.start));
            }
            if let ActionKind::Path(pm) = &a.kind {
                v["path"] = crate::ops::anim::path_info(scene, pm);
            }
            v
        })
        .collect()
}

fn kind_name(k: &ActionKind) -> &'static str {
    match k {
        ActionKind::Move { .. } => "move",
        ActionKind::Rotate { .. } => "rotate",
        ActionKind::Scale { .. } => "scale",
        ActionKind::Pose { .. } => "pose",
        ActionKind::Path(_) => "path",
        ActionKind::Sampled { .. } => "sampled",
        ActionKind::Dwell => "dwell",
        ActionKind::Group { .. } => "group",
    }
}

fn diags_json(diags: &[AnimDiag]) -> Value {
    serde_json::to_value(diags).unwrap_or(Value::Null)
}

/// 姿態：位置（mm）、繞 X/Y/Z 的角度（度）、縮放與原始矩陣（欄優先）。
fn pose_json(m: &M4) -> Value {
    let (p, q, s, exact) = decompose(m);
    let r = |v: [f64; 3]| v.map(round6);
    json!({
        "pos": r(p),
        "rot_deg": r(quat_to_euler_deg(q)),
        "scale": r(s),
        "shear": !exact,
        "matrix": m.map(round6),
    })
}
