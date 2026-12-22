//! 動作與段落編輯：整段反向、合併與解除合併、複製（新 ID）、
//! 由爆炸距離建立姿態動作。全部是純資料轉換，由 session 指令包成一步復原。

use super::eval::Evaluator;
use super::math::{self, M4};
use super::timing::{Span, own_length, schedule_list};
use super::{
    ActionKind, AnimAction, AnimClip, AnimDiag, AnimScene, AnimTarget, DiagCode, Motion, RefFrame,
    StartPose, StartRule, TargetMotion,
};
use crate::Vec3;

const EPS: f64 = 1e-9;

/// 把一串動作倒過來：列表倒序、每筆的反向旗標翻轉、時間以整串長度鏡射。
/// 回傳的列表從 0 起排時，每筆的區間 = `[T − 原結束, T − 原開始]`。
pub fn reverse_list(list: &[AnimAction]) -> Vec<AnimAction> {
    let spans = schedule_list(list, 0.0);
    let total = spans.iter().flatten().map(|s| s.end).fold(0.0, f64::max);
    let mut items: Vec<(AnimAction, Option<Span>)> = list
        .iter()
        .zip(spans)
        .rev()
        .map(|(a, s)| {
            let mut b = a.clone();
            b.reversed = !b.reversed;
            let s = s.map(|s| Span {
                start: total - s.end,
                end: total - s.start,
            });
            (b, s)
        })
        .collect();
    if !assign_rules(&mut items) {
        // 無法以「接續／同時＋延遲」表達時，全部放在同一組，以延遲定位。
        let mut first = true;
        for (a, s) in &mut items {
            if let Some(s) = s {
                a.start = if first {
                    StartRule::AfterPrevious
                } else {
                    StartRule::WithPrevious
                };
                a.delay = s.start;
                first = false;
            }
        }
    }
    let mut out: Vec<AnimAction> = items.into_iter().map(|(a, _)| a).collect();
    // 停點時間是照原方向算的，反向後作廢（保留開關，播放前重算）。
    super::touch::clear_list(&mut out);
    out
}

/// 依目標區間設定起始規則與延遲；做不到時回傳 false。
fn assign_rules(items: &mut [(AnimAction, Option<Span>)]) -> bool {
    let mut origin = 0.0;
    let mut end = 0.0;
    let mut have = false;
    for (a, s) in items.iter_mut() {
        let Some(s) = s else { continue };
        if have && s.start < end - EPS {
            if s.start < origin - EPS {
                return false;
            }
            a.start = StartRule::WithPrevious;
            a.delay = (s.start - origin).max(0.0);
        } else {
            if have {
                origin = end;
            }
            a.start = StartRule::AfterPrevious;
            a.delay = (s.start - origin).max(0.0);
            have = true;
            end = origin;
        }
        end = f64::max(end, s.start.max(origin) + own_length(a));
    }
    true
}

/// 整段反向：動作倒序與鏡射時間，起始姿態改成原段落的結束姿態。
/// 同一物件上重疊、彼此不可交換的平行動作只能近似，回報 `ReverseApprox`。
pub fn reverse_clip(scene: &AnimScene, clip: &AnimClip) -> (AnimClip, Vec<AnimDiag>) {
    let ev = Evaluator::new(scene, clip);
    let end = ev.eval(ev.duration);
    let mut out = clip.clone();
    out.actions = reverse_list(&clip.actions);
    out.start_poses = ev
        .controlled()
        .iter()
        .filter_map(|t| {
            end.local.get(t).map(|m| StartPose {
                target: t.clone(),
                local: *m,
            })
        })
        .collect();
    let mut diags = Vec::new();
    let spans = ev.spans();
    for i in 0..spans.len() {
        for j in i + 1..spans.len() {
            let (a, sa) = spans[i];
            let (b, sb) = spans[j];
            let overlap = sa.end.min(sb.end) - sa.start.max(sb.start);
            if overlap <= EPS || commutes(a, b) {
                continue;
            }
            let ta = a.all_targets();
            if let Some(t) = b.all_targets().into_iter().find(|t| ta.contains(t)) {
                diags.push(AnimDiag {
                    action_id: Some(b.id.clone()),
                    target: Some(t),
                    code: DiagCode::ReverseApprox,
                    detail: a.id.clone(),
                });
            }
        }
    }
    (out, diags)
}

fn commutes(a: &AnimAction, b: &AnimAction) -> bool {
    use ActionKind::*;
    let translation_only =
        |x: &AnimAction| matches!(x.kind, Move { .. }) && x.frame != RefFrame::Local;
    let axis_scale = |x: &AnimAction| matches!(x.kind, Scale { pivot: None, .. });
    matches!(a.kind, Dwell)
        || matches!(b.kind, Dwell)
        || (translation_only(a) && translation_only(b))
        || (axis_scale(a) && axis_scale(b))
}

/// 把同一串中連續的 `range` 動作合併成一個合併動作，盡量保持原本時間。
pub fn group(
    list: &mut Vec<AnimAction>,
    range: std::ops::Range<usize>,
    id: String,
    name: String,
) -> bool {
    if range.is_empty() || range.end > list.len() {
        return false;
    }
    let mut children: Vec<AnimAction> = list.drain(range.clone()).collect();
    let first_start = children[0].start;
    let first_delay = children[0].delay.max(0.0);
    // 第一組的子動作改以合併動作的開始為原點。
    let mut in_first = true;
    for (k, c) in children.iter_mut().enumerate() {
        if k > 0 && c.start == StartRule::AfterPrevious {
            in_first = false;
        }
        if in_first {
            c.delay = (c.delay - first_delay).max(0.0);
        }
    }
    children[0].start = StartRule::AfterPrevious;
    let g = AnimAction {
        id,
        name,
        targets: vec![],
        frame: RefFrame::Parent,
        kind: ActionKind::Group { children },
        duration: 0.0,
        start: first_start,
        delay: first_delay,
        easing: Default::default(),
        disabled: false,
        reversed: false,
        stop: None,
    };
    list.insert(range.start, g);
    true
}

/// 解除合併：子動作放回原位置；反向的合併動作會先把子動作倒過來。
pub fn ungroup(list: &mut Vec<AnimAction>, index: usize) -> bool {
    let Some(g) = list.get(index) else {
        return false;
    };
    let ActionKind::Group { children } = &g.kind else {
        return false;
    };
    let mut kids = if g.reversed {
        reverse_list(children)
    } else {
        children.clone()
    };
    if g.disabled {
        for k in &mut kids {
            k.disabled = true;
        }
    }
    if let Some(first) = kids.first_mut() {
        first.start = g.start;
        first.delay = g.delay.max(0.0) + first.delay.max(0.0);
    }
    // 第一組其餘子動作也要加上合併動作的延遲。
    let extra = g.delay.max(0.0);
    for k in kids.iter_mut().skip(1) {
        if k.start == StartRule::AfterPrevious {
            break;
        }
        k.delay += extra;
    }
    list.splice(index..=index, kids);
    true
}

/// 複製一串動作，每筆（含子動作）換新 ID。
pub fn copy_actions(list: &[AnimAction], new_id: &mut dyn FnMut() -> String) -> Vec<AnimAction> {
    list.iter()
        .map(|a| {
            let mut b = a.clone();
            b.id = new_id();
            if let ActionKind::Group { children } = &a.kind {
                b.kind = ActionKind::Group {
                    children: copy_actions(children, new_id),
                };
            }
            b
        })
        .collect()
}

/// 在巢狀動作清單中找出動作的路徑（每層索引）。
pub fn action_path(list: &[AnimAction], id: &str) -> Option<Vec<usize>> {
    for (i, a) in list.iter().enumerate() {
        if a.id == id {
            return Some(vec![i]);
        }
        if let ActionKind::Group { children } = &a.kind
            && let Some(mut p) = action_path(children, id)
        {
            p.insert(0, i);
            return Some(p);
        }
    }
    None
}

/// 依路徑前綴取得所在清單（空前綴為最上層）。路徑無效時回傳 None。
pub fn list_at_mut<'a>(
    list: &'a mut Vec<AnimAction>,
    prefix: &[usize],
) -> Option<&'a mut Vec<AnimAction>> {
    let Some((&first, rest)) = prefix.split_first() else {
        return Some(list);
    };
    match &mut list.get_mut(first)?.kind {
        ActionKind::Group { children } => list_at_mut(children, rest),
        _ => None,
    }
}

/// 依路徑取得動作。
pub fn action_at_mut<'a>(list: &'a mut Vec<AnimAction>, path: &[usize]) -> Option<&'a mut AnimAction> {
    let (&last, prefix) = path.split_last()?;
    list_at_mut(list, prefix)?.get_mut(last)
}

/// 複製段落（新段落 ID 與動作 ID）。
pub fn copy_clip(
    clip: &AnimClip,
    id: String,
    name: String,
    new_id: &mut dyn FnMut() -> String,
) -> AnimClip {
    AnimClip {
        id,
        name,
        actions: copy_actions(&clip.actions, new_id),
        start_poses: clip.start_poses.clone(),
        play: clip.play.clone(),
    }
}

/// 由爆炸距離（世界座標位移）建立一筆姿態動作。
pub fn pose_from_offsets(
    id: String,
    name: String,
    offsets: &[(AnimTarget, Vec3)],
    duration: f64,
    explode_percent: Option<f64>,
) -> AnimAction {
    let items = offsets
        .iter()
        .filter(|(_, v)| math::len(*v) > EPS)
        .map(|(t, v)| TargetMotion {
            target: t.clone(),
            motion: Motion {
                translate: *v,
                ..Default::default()
            },
        })
        .collect();
    AnimAction {
        id,
        name,
        targets: vec![],
        frame: RefFrame::World,
        kind: ActionKind::Pose {
            items,
            explode_percent,
        },
        duration,
        start: StartRule::AfterPrevious,
        delay: 0.0,
        easing: super::Easing::EaseInOut,
        disabled: false,
        reversed: false,
        stop: None,
    }
}

/// 某時間的局部矩陣，作為「設為起始姿態」用。
pub fn start_poses_at(scene: &AnimScene, clip: &AnimClip, t: f64) -> Vec<StartPose> {
    let ev = Evaluator::new(scene, clip);
    let p = ev.eval(t);
    ev.controlled()
        .iter()
        .filter_map(|t| {
            p.local.get(t).map(|m: &M4| StartPose {
                target: t.clone(),
                local: *m,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::eval::evaluate;
    use crate::anim::timing::clip_duration;
    use crate::anim::{Easing, SceneNodeInfo};

    fn act(
        id: &str,
        t: &str,
        kind: ActionKind,
        dur: f64,
        start: StartRule,
        delay: f64,
    ) -> AnimAction {
        AnimAction {
            id: id.into(),
            name: String::new(),
            targets: vec![AnimTarget::node(t)],
            frame: RefFrame::Parent,
            kind,
            duration: dur,
            start,
            delay,
            easing: Easing::EaseInOut,
            disabled: false,
            reversed: false,
            stop: None,
        }
    }

    fn scene() -> AnimScene {
        let mut s = AnimScene::default();
        for (id, x) in [("door", 0.0), ("drawer", 500.0)] {
            s.nodes.insert(
                AnimTarget::node(id),
                SceneNodeInfo {
                    parent: None,
                    rest_local: math::translation([x, 0.0, 0.0]),
                    name: id.into(),
                },
            );
        }
        s
    }

    fn sample_clip() -> AnimClip {
        AnimClip {
            id: "c".into(),
            name: "開門".into(),
            actions: vec![
                act(
                    "a",
                    "door",
                    ActionKind::Rotate {
                        axis: [0.0, 0.0, 1.0],
                        angle_deg: 90.0,
                        pivot: [0.0; 3],
                    },
                    1.5,
                    StartRule::AfterPrevious,
                    0.0,
                ),
                act(
                    "b",
                    "drawer",
                    ActionKind::Move {
                        delta: [0.0, 300.0, 0.0],
                    },
                    1.0,
                    StartRule::WithPrevious,
                    0.5,
                ),
                AnimAction {
                    kind: ActionKind::Dwell,
                    targets: vec![],
                    ..act(
                        "w",
                        "door",
                        ActionKind::Dwell,
                        0.5,
                        StartRule::AfterPrevious,
                        0.0,
                    )
                },
                act(
                    "c",
                    "drawer",
                    ActionKind::Scale {
                        factor: [1.0, 1.0, 2.0],
                        pivot: None,
                    },
                    1.0,
                    StartRule::AfterPrevious,
                    0.25,
                ),
            ],
            start_poses: vec![],
            play: Default::default(),
        }
    }

    #[test]
    fn reversed_clip_plays_backwards() {
        let s = scene();
        let c = sample_clip();
        let total = clip_duration(&c);
        let (r, diags) = reverse_clip(&s, &c);
        assert!(diags.is_empty());
        assert!((clip_duration(&r) - total).abs() < 1e-12);
        for k in 0..=20 {
            let t = total * k as f64 / 20.0;
            let a = evaluate(&s, &c, t).0;
            let b = evaluate(&s, &r, total - t).0;
            for id in ["door", "drawer"] {
                let tgt = AnimTarget::node(id);
                assert!(
                    math::max_abs_diff(&a.local[&tgt], &b.local[&tgt]) < 1e-9,
                    "{id} t={t}"
                );
            }
        }
        // 再反向一次回到原段落的播放
        let (rr, _) = reverse_clip(&s, &r);
        for k in 0..=10 {
            let t = total * k as f64 / 10.0;
            let a = evaluate(&s, &c, t).0;
            let b = evaluate(&s, &rr, t).0;
            assert!(
                math::max_abs_diff(
                    &a.local[&AnimTarget::node("door")],
                    &b.local[&AnimTarget::node("door")]
                ) < 1e-9
            );
        }
    }

    #[test]
    fn overlapping_rotation_and_move_on_same_target_is_flagged() {
        let s = scene();
        let c = AnimClip {
            id: "c".into(),
            name: String::new(),
            actions: vec![
                act(
                    "a",
                    "door",
                    ActionKind::Rotate {
                        axis: [0.0, 0.0, 1.0],
                        angle_deg: 90.0,
                        pivot: [0.0; 3],
                    },
                    1.0,
                    StartRule::AfterPrevious,
                    0.0,
                ),
                act(
                    "b",
                    "door",
                    ActionKind::Move {
                        delta: [100.0, 0.0, 0.0],
                    },
                    1.0,
                    StartRule::WithPrevious,
                    0.0,
                ),
            ],
            start_poses: vec![],
            play: Default::default(),
        };
        let (_, d) = reverse_clip(&s, &c);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, DiagCode::ReverseApprox);
    }

    #[test]
    fn group_and_ungroup_keep_timing() {
        let s = scene();
        let c = sample_clip();
        let mut g = c.clone();
        assert!(group(&mut g.actions, 0..2, "g".into(), "合併".into()));
        assert_eq!(g.actions.len(), 3);
        let total = clip_duration(&c);
        assert!((clip_duration(&g) - total).abs() < 1e-12);
        for k in 0..=12 {
            let t = total * k as f64 / 12.0;
            let a = evaluate(&s, &c, t).0;
            let b = evaluate(&s, &g, t).0;
            assert_eq!(a.local, b.local, "t={t}");
        }
        // 反向的合併動作解除後，播放結果相同
        let mut rg = g.clone();
        rg.actions[0].reversed = true;
        let before: Vec<_> = (0..=12)
            .map(|k| evaluate(&s, &rg, total * k as f64 / 12.0).0.local)
            .collect();
        assert!(ungroup(&mut rg.actions, 0));
        assert_eq!(rg.actions.len(), 4);
        for (k, b) in before.iter().enumerate() {
            let a = evaluate(&s, &rg, total * k as f64 / 12.0).0.local;
            for (t, m) in b {
                assert!(math::max_abs_diff(m, &a[t]) < 1e-9);
            }
        }
    }

    #[test]
    fn copy_gives_new_ids() {
        let c = sample_clip();
        let mut n = 0;
        let mut gen_id = || {
            n += 1;
            format!("n{n}")
        };
        let cp = copy_clip(&c, "c2".into(), "副本".into(), &mut gen_id);
        assert_eq!(cp.actions.len(), 4);
        assert!(cp.actions.iter().all(|a| a.id.starts_with('n')));
    }

    #[test]
    fn explode_pose_moves_in_world() {
        let s = scene();
        let a = pose_from_offsets(
            "e".into(),
            "爆炸".into(),
            &[(AnimTarget::node("drawer"), [0.0, 0.0, 200.0])],
            1.0,
            Some(100.0),
        );
        let c = AnimClip {
            id: "c".into(),
            name: String::new(),
            actions: vec![a],
            start_poses: vec![],
            play: Default::default(),
        };
        let p = evaluate(&s, &c, 1.0).0;
        assert!(
            math::dist(
                math::origin(&p.local[&AnimTarget::node("drawer")]),
                [500.0, 0.0, 200.0]
            ) < 1e-9
        );
    }

    #[test]
    fn nested_paths_find_and_edit() {
        let mut list = vec![
            act("a", "drawer", ActionKind::Dwell, 1.0, StartRule::AfterPrevious, 0.0),
            act("b", "drawer", ActionKind::Dwell, 1.0, StartRule::AfterPrevious, 0.0),
        ];
        assert!(group(&mut list, 0..2, "g".into(), "組".into()));
        assert_eq!(action_path(&list, "g"), Some(vec![0]));
        assert_eq!(action_path(&list, "b"), Some(vec![0, 1]));
        assert_eq!(action_path(&list, "x"), None);
        action_at_mut(&mut list, &[0, 1]).unwrap().duration = 3.0;
        let inner = list_at_mut(&mut list, &[0]).unwrap();
        assert_eq!(inner[1].duration, 3.0);
        assert!(list_at_mut(&mut list, &[0, 0]).is_none());
    }
}
