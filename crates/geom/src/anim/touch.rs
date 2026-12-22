//! 逐動作「碰到就停」的段落操作：開關、清除時間、舊版整段停點轉換。
//! 停點時間本身由 `automation::collision::resolve_stops` 計算。

use super::timing::flatten_schedule;
use super::{ActionKind, AnimAction, AnimClip, TouchStop};

fn each_mut(list: &mut [AnimAction], f: &mut dyn FnMut(&mut AnimAction)) {
    for a in list {
        f(a);
        if let ActionKind::Group { children } = &mut a.kind {
            each_mut(children, f);
        }
    }
}

/// 段落裡是否有任何動作設了「碰到就停」（停用的動作不算）。
pub fn has_stops(clip: &AnimClip) -> bool {
    flatten_schedule(clip)
        .iter()
        .any(|e| e.action.stop.is_some())
}

/// 清掉全部停點時間（保留開關）：重算前與比對段落內容時使用。
pub fn clear_stop_times(clip: &mut AnimClip) {
    clear_list(&mut clip.actions);
}

pub(crate) fn clear_list(list: &mut [AnimAction]) {
    each_mut(list, &mut invalidate_time);
}

/// 移動內容或目標改了，舊停點時間作廢（仍保留「碰到就停」設定）。
pub fn invalidate_time(a: &mut AnimAction) {
    if let Some(s) = &mut a.stop {
        s.at = None;
    }
}

/// 時長改成原來的 `k` 倍時，停點跟著移動（同一軌跡，接觸姿態不變）。
pub fn rescale_time(a: &mut AnimAction, k: f64) {
    if k.is_finite()
        && k > 0.0
        && let Some(at) = a.stop.as_mut().and_then(|s| s.at.as_mut())
    {
        *at *= k;
    }
}

/// 開關一個動作的「碰到就停」。找不到動作回傳 false。
pub fn set_stop(clip: &mut AnimClip, action_id: &str, on: bool) -> bool {
    let mut found = false;
    each_mut(&mut clip.actions, &mut |a| {
        if a.id == action_id {
            found = true;
            a.stop = on.then(TouchStop::default);
        }
    });
    found
}

/// 這個動作在舊版整段停點下是否被凍結（畫面上要顯示成已勾選）。
pub fn legacy_stopped(clip: &AnimClip, action_id: &str) -> bool {
    let Some(stop) = clip.play.stop_at else {
        return false;
    };
    flatten_schedule(clip)
        .iter()
        .any(|e| e.action.id == action_id && e.span.start < stop && e.span.end > stop)
}

/// 把舊版整段停點（`play.stop_at`）換成逐動作設定，播放結果不變。
/// 使用者第一次改逐動作開關時呼叫；沒改過的舊檔維持原欄位。
pub fn adopt_legacy_stop(clip: &mut AnimClip) {
    let Some(stop) = clip.play.stop_at.take() else {
        return;
    };
    let spanning: Vec<(String, f64)> = flatten_schedule(clip)
        .iter()
        .filter(|e| e.span.start < stop && e.span.end > stop)
        .map(|e| (e.action.id.clone(), stop - e.span.start))
        .collect();
    each_mut(&mut clip.actions, &mut |a| {
        if let Some((_, at)) = spanning.iter().find(|(id, _)| *id == a.id) {
            a.stop = Some(TouchStop { at: Some(*at) });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::eval::Evaluator;
    use crate::anim::math::IDENTITY;
    use crate::anim::{AnimScene, AnimTarget, SceneNodeInfo};

    fn scene() -> AnimScene {
        let mut s = AnimScene::default();
        for id in ["a", "b"] {
            s.nodes.insert(
                AnimTarget::node(id),
                SceneNodeInfo {
                    name: id.into(),
                    parent: None,
                    rest_local: IDENTITY,
                },
            );
        }
        s
    }

    /// 舊檔的 JSON：兩個同時進行的 1 秒移動，沒有逐動作欄位。
    fn legacy_clip() -> AnimClip {
        serde_json::from_value(serde_json::json!({
            "id": "c", "name": "C",
            "actions": [
                {"id": "m1", "targets": [{"kind": "node", "id": "a"}],
                 "kind": {"type": "move", "delta": [10.0, 0.0, 0.0]}, "duration": 1.0},
                {"id": "m2", "targets": [{"kind": "node", "id": "b"}],
                 "kind": {"type": "move", "delta": [10.0, 0.0, 0.0]}, "duration": 1.0,
                 "start": "with_previous"}
            ],
            "play": {"stop_at": 0.5}
        }))
        .unwrap()
    }

    fn x(c: &AnimClip, id: &str, t: f64) -> f64 {
        let s = scene();
        Evaluator::new(&s, c).eval(t).local[&AnimTarget::node(id)][12]
    }

    #[test]
    fn per_action_stop_only_freezes_that_action() {
        let mut c = legacy_clip();
        c.play.stop_at = None;
        assert!(set_stop(&mut c, "m1", true));
        c.actions[0].stop = Some(TouchStop { at: Some(0.3) });
        assert!((x(&c, "a", 1.0) - 3.0).abs() < 1e-9);
        assert!((x(&c, "b", 1.0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn legacy_stop_round_trips_and_converts_without_changing_playback() {
        let old = legacy_clip();
        assert!(!has_stops(&old));
        assert!(legacy_stopped(&old, "m1"));
        let again: AnimClip =
            serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(again, old);
        let mut new = old.clone();
        adopt_legacy_stop(&mut new);
        assert_eq!(new.play.stop_at, None);
        assert!(has_stops(&new));
        for id in ["a", "b"] {
            assert!((x(&new, id, 1.0) - x(&old, id, 1.0)).abs() < 1e-9);
        }
    }
}
