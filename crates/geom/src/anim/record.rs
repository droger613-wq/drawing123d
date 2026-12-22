//! 錄製：比較一步操作前後的局部矩陣，換算成動作。
//!
//! 預設參照系（規劃 5.2）：只動一個物件時用物件局部；同時動多個物件時，
//! 同一父層用父層，否則用世界。純位移錄成「移動」，純旋轉錄成「旋轉」，
//! 以中心等比或逐軸縮放錄成「縮放」，其餘（對齊、面貼附、屬性面板改值）
//! 錄成「姿態」。

use super::math::{self, IDENTITY, M4};
use super::{
    ActionKind, AnimAction, AnimScene, AnimTarget, Easing, Motion, RefFrame, StartRule,
    TargetMotion,
};
use crate::Vec3;
use std::collections::HashMap;

const TOL: f64 = 1e-7;

/// 錄製時已知的操作內容（目前只有旋轉：保留超過 180° 與多圈的角度）。
#[derive(Clone, Debug)]
pub enum StepHint {
    Rotate {
        axis_world: Vec3,
        angle_deg: f64,
        pivot_world: Vec3,
        targets: Vec<AnimTarget>,
    },
}

/// 一步操作的局部矩陣變化。
#[derive(Clone, Debug)]
struct Change {
    target: AnimTarget,
    before: M4,
    after: M4,
    parent: Option<AnimTarget>,
}

fn approx_eq(a: &M4, b: &M4) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (x - y).abs() <= TOL * (1.0 + x.abs().max(y.abs())))
}

fn is_identity_lin(m: &M4) -> bool {
    [0usize, 1, 2, 4, 5, 6, 8, 9, 10]
        .iter()
        .all(|&i| (m[i] - IDENTITY[i]).abs() < 1e-9)
}

/// 拆成左側剛體 `Dl` 與右側物件軸縮放 `S`：`after = Dl · before · S`。
fn split(before: &M4, after: &M4) -> Option<(M4, Vec3)> {
    let (_, _, s0, ok0) = math::decompose(before);
    let (_, _, s1, ok1) = math::decompose(after);
    let s = if ok0 && ok1 && s0.iter().all(|v| v.abs() > 1e-12) {
        [s1[0] / s0[0], s1[1] / s0[1], s1[2] / s0[2]]
    } else {
        [1.0; 3]
    };
    if !s.iter().all(|v| v.is_finite() && *v > 0.0) {
        return None;
    }
    let sinv = math::diag_scale([1.0 / s[0], 1.0 / s[1], 1.0 / s[2]]);
    let b_inv = math::inverse(before)?;
    let dl = math::mul3(after, &sinv, &b_inv);
    Some((dl, s))
}

fn is_unit3(s: &Vec3) -> bool {
    s.iter().all(|v| (v - 1.0).abs() < 1e-9)
}

/// 剛體 `d` 是否為純旋轉；是的話回傳（軸、角度°、離原點最近的樞軸）。
fn as_rotation(d: &M4) -> Option<(Vec3, f64, Vec3)> {
    let q = math::mat_to_quat(d);
    let (axis, ang) = math::quat_to_axis_angle(q);
    if ang.abs() < 1e-9 {
        return None;
    }
    let t = math::origin(d);
    if math::dot(t, axis).abs() > 1e-6 * (1.0 + math::len(t)) {
        return None; // 有沿軸平移（螺旋），不是純旋轉
    }
    // 解 (I − R) p = t，取垂直於軸的解：p = ½ (t + cot(θ/2) · axis × t)
    let half = ang * 0.5;
    let cot = half.cos() / half.sin();
    let p = math::scale3(math::add(t, math::scale3(math::cross(axis, t), cot)), 0.5);
    Some((axis, ang.to_degrees(), p))
}

fn motion_of(dl: &M4, s: Vec3) -> Motion {
    let t = math::origin(dl);
    let (axis, ang) = math::quat_to_axis_angle(math::mat_to_quat(dl));
    Motion {
        translate: t,
        axis,
        angle_deg: ang.to_degrees(),
        pivot: [0.0; 3],
        scale: s,
    }
}

fn base_action(
    id: String,
    targets: Vec<AnimTarget>,
    frame: RefFrame,
    kind: ActionKind,
    duration: f64,
) -> AnimAction {
    AnimAction {
        id,
        name: String::new(),
        targets,
        frame,
        kind,
        duration,
        start: StartRule::AfterPrevious,
        delay: 0.0,
        easing: Easing::EaseInOut,
        disabled: false,
        reversed: false,
        stop: None,
    }
}

/// 套用旋轉提示：角度與軸向以實際操作為準（保留 180° 以上與多圈）。
fn apply_hint(axis: Vec3, angle: f64, hint_axis: Vec3, hint_angle: f64) -> (Vec3, f64) {
    let Some(h) = math::normalize(hint_axis) else {
        return (axis, angle);
    };
    let wrapped = |a: f64| {
        let r = a.rem_euclid(360.0);
        if r > 180.0 { r - 360.0 } else { r }
    };
    let d = math::dot(axis, h);
    let same = d > 0.999 && (wrapped(hint_angle) - wrapped(angle)).abs() < 1e-3;
    let flipped = d < -0.999 && (wrapped(hint_angle) + wrapped(angle)).abs() < 1e-3;
    if same || flipped {
        (h, hint_angle)
    } else {
        (axis, angle)
    }
}

/// 比較 `before` 與 `after` 兩份場景，把這一步換算成動作（多半是一筆）。
/// `next_id` 產生動作 ID；`duration` 是預設時長（秒）。
/// 換算流程：收集變化 → 整圈旋轉提示 → 拆剛體/縮放 → 單物件走
/// 局部參照系、多物件走父層/世界參照系。分類規則（移動/旋轉/
/// 縮放/姿態）見檔頭說明。
pub fn derive_step(
    before: &AnimScene,
    after: &AnimScene,
    hint: Option<&StepHint>,
    next_id: &mut dyn FnMut() -> String,
    duration: f64,
) -> Vec<AnimAction> {
    let changes = collect_changes(before, after);
    if changes.is_empty() {
        return full_turn_action(hint, next_id, duration);
    }
    let mut parts: Vec<(Change, M4, Vec3)> = Vec::new();
    for c in changes {
        if let Some((dl, s)) = split(&c.before, &c.after) {
            parts.push((c, dl, s));
        }
    }
    if parts.is_empty() {
        return vec![];
    }
    if parts.len() == 1 {
        derive_single(before, &parts[0], hint, next_id, duration)
    } else {
        derive_multi(before, &parts, hint, next_id, duration)
    }
}

/// 比較前後場景，收集局部矩陣有變的物件。
fn collect_changes(before: &AnimScene, after: &AnimScene) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    let mut keys: Vec<&AnimTarget> = after.nodes.keys().collect();
    keys.sort();
    for t in keys {
        let a = &after.nodes[t];
        let Some(b) = before.nodes.get(t) else {
            continue;
        };
        if !approx_eq(&a.rest_local, &b.rest_local) {
            changes.push(Change {
                target: t.clone(),
                before: b.rest_local,
                after: a.rest_local,
                parent: b.parent.clone(),
            });
        }
    }
    changes
}

/// 位置沒變但確實轉了整圈（數值輸入 360°、720°）時，照提示錄旋轉。
fn full_turn_action(
    hint: Option<&StepHint>,
    next_id: &mut dyn FnMut() -> String,
    duration: f64,
) -> Vec<AnimAction> {
    if let Some(StepHint::Rotate {
        axis_world,
        angle_deg,
        pivot_world,
        targets,
    }) = hint
        && angle_deg.abs() >= 359.999
        && !targets.is_empty()
        && math::normalize(*axis_world).is_some()
    {
        return vec![base_action(
            next_id(),
            targets.clone(),
            RefFrame::World,
            ActionKind::Rotate {
                axis: *axis_world,
                angle_deg: *angle_deg,
                pivot: *pivot_world,
            },
            duration,
        )];
    }
    vec![]
}

/// 旋轉提示換到參照系局部軸向後套用（保留 180° 以上與多圈）。
fn hint_rotation(
    hint: Option<&StepHint>,
    axis: Vec3,
    angle: f64,
    frame_to_world: &M4,
) -> (Vec3, f64) {
    match hint {
        Some(StepHint::Rotate {
            axis_world,
            angle_deg,
            ..
        }) => {
            let local_axis = math::inverse(frame_to_world)
                .map(|inv| math::transform_vector(&inv, *axis_world))
                .and_then(math::normalize)
                .unwrap_or(*axis_world);
            apply_hint(axis, angle, local_axis, *angle_deg)
        }
        None => (axis, angle),
    }
}

/// 只動一個物件：物件局部參照系，分類成移動／旋轉／縮放／姿態。
fn derive_single(
    before: &AnimScene,
    part: &(Change, M4, Vec3),
    hint: Option<&StepHint>,
    next_id: &mut dyn FnMut() -> String,
    duration: f64,
) -> Vec<AnimAction> {
    let (c, dl, s) = part;
    let f = math::rigid_frame(&c.before);
    let Some(finv) = math::inverse(&f) else {
        return vec![];
    };
    let d = math::mul3(&finv, dl, &f);
    let targets = vec![c.target.clone()];
    let parent_world = c
        .parent
        .as_ref()
        .and_then(|p| before.rest_world(p))
        .unwrap_or(IDENTITY);
    let frame_world = math::mul(&parent_world, &f);
    let kind = if is_unit3(s) && is_identity_lin(&d) {
        ActionKind::Move {
            delta: math::origin(&d),
        }
    } else if is_unit3(s)
        && let Some((axis, angle, pivot)) = as_rotation(&d)
    {
        let (axis, angle) = hint_rotation(hint, axis, angle, &frame_world);
        ActionKind::Rotate {
            axis,
            angle_deg: angle,
            pivot,
        }
    } else if !is_unit3(s) && is_identity_lin(&d) {
            scale_kind(&c.target, &d, *s)
    } else {
        ActionKind::Pose {
            explode_percent: None,
            items: vec![TargetMotion {
                target: c.target.clone(),
                motion: motion_of(&d, *s),
            }],
        }
    };
    let targets = if matches!(kind, ActionKind::Pose { .. }) {
        vec![]
    } else {
        targets
    };
    return vec![base_action(
        next_id(),
        targets,
        RefFrame::Local,
        kind,
        duration,
    )];
}

/// 以某點為中心的逐軸縮放；中心解不出來就退回姿態。
fn scale_kind(target: &AnimTarget, d: &M4, s: Vec3) -> ActionKind {
    // 以某點為中心的逐軸縮放：平移 = c − f∘c
    let t = math::origin(d);
    let mut pivot = [0.0; 3];
    let mut ok = true;
    for i in 0..3 {
        if (s[i] - 1.0).abs() > 1e-9 {
            pivot[i] = t[i] / (1.0 - s[i]);
        } else if t[i].abs() > 1e-7 {
            ok = false;
        }
    }
    if ok {
        ActionKind::Scale {
            factor: s,
            pivot: if math::len(pivot) < 1e-9 {
                None
            } else {
                Some(pivot)
            },
        }
    } else {
        ActionKind::Pose {
            explode_percent: None,
            items: vec![TargetMotion {
                target: target.clone(),
                motion: motion_of(d, s),
            }],
        }
    }
}

/// 多個物件：delta 全同且無縮放時錄一筆移動／旋轉，否則姿態。
fn derive_multi(
    before: &AnimScene,
    parts: &[(Change, M4, Vec3)],
    hint: Option<&StepHint>,
    next_id: &mut dyn FnMut() -> String,
    duration: f64,
) -> Vec<AnimAction> {
    let (frame, deltas, frame_world) = multi_frame(before, parts);
    let all_same = deltas.iter().all(|d| approx_eq(d, &deltas[0]));
    let all_unit = parts.iter().all(|(_, _, s)| is_unit3(s));
    let targets: Vec<AnimTarget> = parts.iter().map(|(c, ..)| c.target.clone()).collect();
    if all_same && all_unit {
        let d = deltas[0];
        if is_identity_lin(&d) {
            return vec![base_action(
                next_id(),
                targets,
                frame,
                ActionKind::Move {
                    delta: math::origin(&d),
                },
                duration,
            )];
        }
        if let Some((axis, angle, pivot)) = as_rotation(&d) {
            let (axis, angle) = hint_rotation(hint, axis, angle, &frame_world);
            return vec![base_action(
                next_id(),
                targets,
                frame,
                ActionKind::Rotate {
                    axis,
                    angle_deg: angle,
                    pivot,
                },
                duration,
            )];
        }
    }
    let items = parts
        .iter()
        .zip(&deltas)
        .map(|((c, _, s), d)| TargetMotion {
            target: c.target.clone(),
            motion: motion_of(d, *s),
        })
        .collect();
    vec![base_action(
        next_id(),
        vec![],
        frame,
        ActionKind::Pose { items, explode_percent: None },
        duration,
    )]
}

/// 多個物件的參照系：同一父層用父層，否則用世界；回傳各物件的 delta
/// 與參照系到世界的矩陣（旋轉提示換軸用）。
fn multi_frame(
    before: &AnimScene,
    parts: &[(Change, M4, Vec3)],
) -> (RefFrame, Vec<M4>, M4) {
    let same_parent = parts.iter().all(|(c, ..)| c.parent == parts[0].0.parent);
    let (frame, deltas): (RefFrame, Vec<M4>) = if same_parent {
        (
            RefFrame::Parent,
            parts.iter().map(|(_, dl, _)| *dl).collect(),
        )
    } else {
        let ds = parts
            .iter()
            .map(|(c, dl, _)| {
                let p = c
                    .parent
                    .as_ref()
                    .and_then(|p| before.rest_world(p))
                    .unwrap_or(IDENTITY);
                match math::inverse(&p) {
                    Some(pi) => math::mul3(&p, dl, &pi),
                    None => *dl,
                }
            })
            .collect();
        (RefFrame::World, ds)
    };
    let frame_world = if same_parent {
        parts[0]
            .0
            .parent
            .as_ref()
            .and_then(|p| before.rest_world(p))
            .unwrap_or(IDENTITY)
    } else {
        IDENTITY
    };
    (frame, deltas, frame_world)
}

/// 錄製前的局部矩陣快照（給起始姿態用）。
pub fn snapshot(scene: &AnimScene) -> HashMap<AnimTarget, M4> {
    scene
        .nodes
        .iter()
        .map(|(t, n)| (t.clone(), n.rest_local))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::eval::evaluate;
    use crate::anim::{AnimClip, SceneNodeInfo, StartPose};

    fn scene(entries: &[(&str, Option<&str>, M4)]) -> AnimScene {
        let mut s = AnimScene::default();
        for (id, parent, m) in entries {
            s.nodes.insert(
                AnimTarget::node(*id),
                SceneNodeInfo {
                    parent: parent.map(AnimTarget::node),
                    rest_local: *m,
                    name: id.to_string(),
                },
            );
        }
        s
    }

    fn replay(before: &AnimScene, actions: Vec<AnimAction>) -> HashMap<AnimTarget, M4> {
        let clip = AnimClip {
            id: "c".into(),
            name: "c".into(),
            start_poses: before
                .nodes
                .iter()
                .map(|(t, n)| StartPose {
                    target: t.clone(),
                    local: n.rest_local,
                })
                .collect(),
            actions,
            play: Default::default(),
        };
        let total = crate::anim::timing::clip_duration(&clip);
        evaluate(before, &clip, total).0.local
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("a{n}")
        }
    }

    #[test]
    fn single_move_is_local_move_and_replays() {
        let base = math::mul(
            &math::translation([10.0, 0.0, 0.0]),
            &math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], 0.5),
        );
        let b = scene(&[("x", None, base)]);
        let a = scene(&[(
            "x",
            None,
            math::mul(&math::translation([0.0, 30.0, 5.0]), &base),
        )]);
        let acts = derive_step(&b, &a, None, &mut ids(), 1.0);
        assert_eq!(acts.len(), 1);
        assert!(matches!(acts[0].kind, ActionKind::Move { .. }));
        assert_eq!(acts[0].frame, RefFrame::Local);
        let got = replay(&b, acts);
        assert!(
            math::max_abs_diff(
                &got[&AnimTarget::node("x")],
                &a.nodes[&AnimTarget::node("x")].rest_local
            ) < 1e-9
        );
    }

    #[test]
    fn rotation_keeps_hinted_angle() {
        let b = scene(&[("x", None, math::translation([10.0, 0.0, 0.0]))]);
        let r = math::rotation_about([20.0, 0.0, 0.0], [0.0, 0.0, 1.0], 270f64.to_radians());
        let a = scene(&[(
            "x",
            None,
            math::mul(&r, &math::translation([10.0, 0.0, 0.0])),
        )]);
        let hint = StepHint::Rotate {
            axis_world: [0.0, 0.0, 1.0],
            angle_deg: 270.0,
            pivot_world: [20.0, 0.0, 0.0],
            targets: vec![AnimTarget::node("x")],
        };
        let acts = derive_step(&b, &a, Some(&hint), &mut ids(), 1.0);
        let ActionKind::Rotate { angle_deg, .. } = acts[0].kind else {
            panic!("{:?}", acts[0].kind)
        };
        assert!((angle_deg - 270.0).abs() < 1e-6);
        let got = replay(&b, acts);
        assert!(
            math::max_abs_diff(
                &got[&AnimTarget::node("x")],
                &a.nodes[&AnimTarget::node("x")].rest_local
            ) < 1e-9
        );
    }

    #[test]
    fn full_turn_uses_hint() {
        let b = scene(&[("x", None, IDENTITY)]);
        let hint = StepHint::Rotate {
            axis_world: [0.0, 0.0, 1.0],
            angle_deg: 720.0,
            pivot_world: [0.0; 3],
            targets: vec![AnimTarget::node("x")],
        };
        let acts = derive_step(&b, &b.clone(), Some(&hint), &mut ids(), 2.0);
        assert!(matches!(acts[0].kind, ActionKind::Rotate { angle_deg, .. } if angle_deg == 720.0));
    }

    #[test]
    fn scale_about_center_and_general_pose_replay() {
        let base = math::mul(
            &math::translation([5.0, 5.0, 0.0]),
            &math::diag_scale([2.0, 1.0, 1.0]),
        );
        let b = scene(&[("x", None, base)]);
        // 以物件框架中的 (3,0,0) 為中心放大 1.5 倍（X 軸）
        let after = math::mul(
            &base,
            &math::mul3(
                &math::translation([1.5, 0.0, 0.0]),
                &math::diag_scale([1.5, 1.0, 1.0]),
                &math::translation([-1.5, 0.0, 0.0]),
            ),
        );
        let a = scene(&[("x", None, after)]);
        let acts = derive_step(&b, &a, None, &mut ids(), 1.0);
        let got = replay(&b, acts);
        assert!(math::max_abs_diff(&got[&AnimTarget::node("x")], &after) < 1e-9);
        // 移動＋旋轉＋縮放一起（屬性面板改值）
        let after2 = math::mul3(
            &math::translation([1.0, 2.0, 3.0]),
            &math::rotation_about([0.0; 3], [1.0, 0.0, 0.0], 0.3),
            &math::mul(&base, &math::diag_scale([1.0, 1.2, 1.0])),
        );
        let a2 = scene(&[("x", None, after2)]);
        let acts2 = derive_step(&b, &a2, None, &mut ids(), 1.0);
        let got2 = replay(&b, acts2);
        assert!(math::max_abs_diff(&got2[&AnimTarget::node("x")], &after2) < 1e-9);
    }

    #[test]
    fn multi_targets_same_parent_and_different_parents() {
        let g = math::mul(
            &math::translation([100.0, 0.0, 0.0]),
            &math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], 0.7),
        );
        let b = scene(&[
            ("g", None, g),
            ("a", Some("g"), math::translation([0.0, 10.0, 0.0])),
            ("c", Some("g"), math::translation([0.0, -10.0, 0.0])),
            ("d", None, math::translation([0.0, 0.0, 50.0])),
        ]);
        // 同一父層一起移動
        let mut a = b.clone();
        for id in ["a", "c"] {
            let n = a.nodes.get_mut(&AnimTarget::node(id)).unwrap();
            n.rest_local = math::mul(&math::translation([0.0, 0.0, 7.0]), &n.rest_local);
        }
        let acts = derive_step(&b, &a, None, &mut ids(), 1.0);
        assert_eq!(acts[0].frame, RefFrame::Parent);
        assert!(matches!(acts[0].kind, ActionKind::Move { .. }));
        // 不同父層：世界參照系，一起沿世界 +X 移動
        let mut a2 = b.clone();
        let gw = g;
        let world_move = math::translation([0.0, 0.0, 9.0]);
        let gi = math::inverse(&gw).unwrap();
        {
            let n = a2.nodes.get_mut(&AnimTarget::node("a")).unwrap();
            n.rest_local = math::mul(&math::mul3(&gi, &world_move, &gw), &n.rest_local);
        }
        {
            let n = a2.nodes.get_mut(&AnimTarget::node("d")).unwrap();
            n.rest_local = math::mul(&world_move, &n.rest_local);
        }
        let acts2 = derive_step(&b, &a2, None, &mut ids(), 1.0);
        assert_eq!(acts2[0].frame, RefFrame::World);
        assert!(
            matches!(acts2[0].kind, ActionKind::Move { .. }),
            "{:?}",
            acts2[0].kind
        );
        let got = replay(&b, acts2);
        for id in ["a", "d"] {
            let t = AnimTarget::node(id);
            assert!(math::max_abs_diff(&got[&t], &a2.nodes[&t].rest_local) < 1e-9);
        }
    }
}
