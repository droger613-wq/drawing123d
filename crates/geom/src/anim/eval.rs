//! 姿態求值：輸入場景資料、段落與時間 `t`，輸出每個受控目標的局部
//! 與世界變換和診斷。預覽、時間軸、GLB 取樣、PNG 逐格共用這裡。
//!
//! - 求值順序：先父層後子件（依階層深度），同一物件依列表順序合成。
//! - 物件局部參照系在「動作開始時」的姿態上建立；這些框架在建立
//!   [`Evaluator`] 時就依序預先算好，所以結果只取決於 `t`。
//! - 反向動作（`reversed`）以 `D(p)·D(1)⁻¹` 求值，`p = ease(1−u)`。

use super::math::{self, IDENTITY, M4};
use super::path::{ResolvedPath, resolve_path};
use super::timing::{FlatEntry, Span, clip_duration, flatten_schedule};
use super::{
    ActionKind, AnimAction, AnimClip, AnimDiag, AnimScene, AnimTarget, DiagCode, PathMotion,
    PathOrient, RefFrame,
};
use crate::{Quat, Vec3};
use std::collections::{HashMap, HashSet};

/// 一次求值的結果。
#[derive(Clone, Debug, Default)]
pub struct Poses {
    /// 受控目標在父層座標中的局部矩陣。
    pub local: HashMap<AnimTarget, M4>,
}

impl Poses {
    /// 某目標（受控或不受控）在這組姿態下的世界矩陣。
    pub fn world(&self, scene: &AnimScene, target: &AnimTarget) -> Option<M4> {
        world_with(scene, &self.local, target)
    }
}

/// 以覆寫的局部矩陣計算世界矩陣（沒有覆寫的節點用靜止姿態）。
pub fn world_with(
    scene: &AnimScene,
    local: &HashMap<AnimTarget, M4>,
    target: &AnimTarget,
) -> Option<M4> {
    let info = scene.nodes.get(target)?;
    let mut m = *local.get(target).unwrap_or(&info.rest_local);
    let mut cur = info.parent.clone();
    let mut guard = 0;
    while let Some(p) = cur {
        guard += 1;
        if guard > 256 {
            return None;
        }
        let pi = scene.nodes.get(&p)?;
        let pl = local.get(&p).unwrap_or(&pi.rest_local);
        m = math::mul(pl, &m);
        cur = pi.parent.clone();
    }
    Some(m)
}

/// 每筆平攤動作、每個目標預先算好的資料。
#[derive(Clone, Debug, Default)]
struct TargetPre {
    /// 動作開始時的局部矩陣。
    start_local: M4,
    /// 動作開始時的世界矩陣。
    start_world: M4,
    /// 物件局部參照系框架（父層座標），已扣除反向時的終點偏移。
    frame: M4,
}

#[derive(Clone, Debug, Default)]
struct EntryPre {
    targets: Vec<AnimTarget>,
    per: HashMap<AnimTarget, TargetPre>,
    path: Option<ResolvedPath>,
    /// 路徑基準點在動作開始時的世界位置。
    base: Vec3,
    /// 沿切線轉向（非相對）時第一個目標的物件框架（世界）。
    obj_frame: Quat,
}

/// 針對一段動畫與一份場景建立的求值器。建立時預先算好每筆動作開始時的
/// 框架與路徑；之後任何時間 `t` 的求值互相獨立。
pub struct Evaluator<'a> {
    scene: &'a AnimScene,
    entries: Vec<FlatEntry<'a>>,
    pre: Vec<EntryPre>,
    /// 受控目標，依深度排序（父層在前）。
    order: Vec<AnimTarget>,
    start: HashMap<AnimTarget, M4>,
    pub duration: f64,
    /// 碰撞停點：當下進行中的片段凍結在此時刻，後續片段繼續（0.34.0）。
    stop_at: Option<f64>,
    pub diags: Vec<AnimDiag>,
}

impl<'a> Evaluator<'a> {
    pub fn new(scene: &'a AnimScene, clip: &'a AnimClip) -> Self {
        let entries = flatten_schedule(clip);
        let mut diags: Vec<AnimDiag> = Vec::new();
        let mut seen_missing: HashSet<AnimTarget> = HashSet::new();
        // 每筆動作的有效目標：存在於場景、去掉被同一動作的祖先涵蓋者。
        let mut targets_per: Vec<Vec<AnimTarget>> = Vec::with_capacity(entries.len());
        for e in &entries {
            let raw = e.action.all_targets();
            let mut ok = Vec::new();
            for t in &raw {
                if !scene.nodes.contains_key(t) {
                    if seen_missing.insert(t.clone()) {
                        diags.push(AnimDiag {
                            action_id: Some(e.action.id.clone()),
                            target: Some(t.clone()),
                            code: DiagCode::MissingTarget,
                            detail: String::new(),
                        });
                    }
                    continue;
                }
                let covered = raw.iter().any(|o| o != t && scene.ancestors(t).contains(o));
                if !covered {
                    ok.push(t.clone());
                }
            }
            targets_per.push(ok);
        }
        let mut order: Vec<AnimTarget> = Vec::new();
        for ts in &targets_per {
            for t in ts {
                if !order.contains(t) {
                    order.push(t.clone());
                }
            }
        }
        order.sort_by_key(|t| scene.ancestors(t).len());
        let mut start = HashMap::new();
        for t in &order {
            let m = clip
                .start_pose(t)
                .copied()
                .filter(math::is_finite)
                .unwrap_or_else(|| scene.nodes[t].rest_local);
            start.insert(t.clone(), m);
        }
        let mut ev = Evaluator {
            scene,
            entries,
            pre: Vec::new(),
            order,
            start,
            duration: clip_duration(clip),
            stop_at: clip
                .play
                .stop_at
                .filter(|s| s.is_finite() && *s > 0.0),
            diags,
        };
        // 依序預先計算每筆動作開始時的框架。
        #[allow(clippy::needless_range_loop)]
        for i in 0..ev.entries.len() {
            let span = ev.entries[i].span;
            let state = ev.run(i, span.start);
            let action = ev.entries[i].action;
            let reversed = ev.entries[i].reversed;
            let mut pre = EntryPre {
                targets: targets_per[i].clone(),
                obj_frame: [0.0, 0.0, 0.0, 1.0],
                ..Default::default()
            };
            for t in &pre.targets {
                let start_local = state
                    .get(t)
                    .copied()
                    .unwrap_or(ev.scene.nodes[t].rest_local);
                let start_world = world_with(ev.scene, &state, t).unwrap_or(start_local);
                let mut frame = math::rigid_frame(&start_local);
                if reversed && action.frame == RefFrame::Local {
                    // 反向：原動作的局部框架 = 終點框架 · rigid(D(1))⁻¹
                    if let Some((d1, _)) = motion_mats(action, t, 1.0, &TargetPre::default())
                        && let Some(inv) = math::inverse(&math::rigid_frame(&d1))
                    {
                        frame = math::mul(&frame, &inv);
                    }
                }
                pre.per.insert(
                    t.clone(),
                    TargetPre {
                        start_local,
                        start_world,
                        frame,
                    },
                );
            }
            if let ActionKind::Path(pm) = &action.kind {
                let (path, d) = resolve_path(pm, ev.scene, &action.id);
                ev.diags.extend(d);
                // 循環參照：路徑草圖被目標本身帶動。
                for sk in path_sketches(pm) {
                    if let Some(owner) = ev.scene.sketches.get(&sk).and_then(|s| s.owner.clone())
                        && pre
                            .targets
                            .iter()
                            .any(|t| ev.scene.is_ancestor_or_self(t, &owner))
                    {
                        ev.diags.push(AnimDiag {
                            action_id: Some(action.id.clone()),
                            target: Some(owner.clone()),
                            code: DiagCode::PathCycle,
                            detail: sk.clone(),
                        });
                    }
                }
                if let Some(first) = pre.targets.first() {
                    let w = pre.per[first].start_world;
                    pre.base = math::transform_point(&w, pm.base_local);
                    if let PathOrient::Tangent { forward, up, .. } = &pm.orient {
                        let fw = math::transform_vector(&math::rigid_frame(&w), *forward);
                        pre.obj_frame =
                            super::path::tangent_frame(fw, *up).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    }
                }
                pre.path = path;
            }
            ev.pre.push(pre);
        }
        ev
    }

    /// 段落中受控的目標（父層在前）。
    pub fn controlled(&self) -> &[AnimTarget] {
        &self.order
    }

    /// 起始姿態（受控目標的局部矩陣）。
    pub fn start_locals(&self) -> &HashMap<AnimTarget, M4> {
        &self.start
    }

    /// 平攤後各動作的排程（給時間軸與 GLB 關鍵影格用）。
    pub fn spans(&self) -> Vec<(&AnimAction, Span)> {
        self.entries.iter().map(|e| (e.action, e.span)).collect()
    }

    /// 時間 `t`（秒，段落時間）的姿態。
    pub fn eval(&self, t: f64) -> Poses {
        Poses {
            local: self.run(self.entries.len(), t),
        }
    }

    /// 只套用前 `n` 筆平攤動作。
    fn run(&self, n: usize, t: f64) -> HashMap<AnimTarget, M4> {
        let mut st = self.start.clone();
        for target in &self.order {
            for i in 0..n.min(self.pre.len()) {
                if !self.pre[i].targets.contains(target) {
                    continue;
                }
                self.apply(i, target, t, &mut st);
            }
        }
        st
    }

    fn apply(&self, i: usize, target: &AnimTarget, t: f64, st: &mut HashMap<AnimTarget, M4>) {
        let e = &self.entries[i];
        let pre = &self.pre[i];
        let Some(tp) = pre.per.get(target) else {
            return;
        };
        // 碰到就停只停該片段：跨越停點的片段凍結在接觸時刻；
        // 停點之後才開始的後續片段照常播（0.34.0，多段動畫可共存）。
        let t = match self.stop_at {
            Some(stop) if e.span.start < stop && e.span.end > stop => t.min(stop),
            _ => t,
        };
        // 逐動作的停點：這個動作停在接觸姿態，後續動作照排程接續。
        let t = match e.action.stop.and_then(|s| s.at) {
            Some(at) => t.min(e.span.start + at),
            None => t,
        };
        let u = e.span.progress(t);
        // 對齊起點的路徑在開始那一刻就已經在路徑起點（第一格不會停在原位）
        let aligned_at_start =
            matches!(&e.action.kind, ActionKind::Path(pm) if pm.align_start) && t >= e.span.start;
        if !e.reversed && u <= 0.0 && !aligned_at_start {
            return;
        }
        let a = e.action;
        let p = if e.reversed {
            a.easing.apply(1.0 - u)
        } else {
            a.easing.apply(u)
        };
        let cur = *st.get(target).unwrap_or(&tp.start_local);
        let next = match &a.kind {
            ActionKind::Dwell | ActionKind::Group { .. } => return,
            ActionKind::Sampled { tracks, .. } => {
                // 取樣軌存世界矩陣：依進度換算軌內時間（反向時 p 已鏡射），
                // 插值後換回父層局部。父層若也被同一段帶動，用目前的父層姿態。
                let Some(track) = tracks.iter().find(|tr| &tr.target == target) else {
                    return;
                };
                let Some(world) = sampled_world(track, p * a.duration) else {
                    return;
                };
                let parent = self.scene.nodes.get(target).and_then(|n| n.parent.clone());
                let pw = match parent {
                    Some(par) => world_with(self.scene, st, &par),
                    None => Some(IDENTITY),
                };
                pw.and_then(|pw| math::inverse(&pw))
                    .map(|pinv| math::mul(&pinv, &world))
            }
            ActionKind::Path(pm) => {
                let Some(path) = &pre.path else { return };
                let d = path_delta(pm, path, pre, e.reversed, p);
                self.to_local_world(&d, target, cur, st)
            }
            _ => {
                let Some((mut dl, mut sr)) = motion_mats(a, target, p, tp) else {
                    return;
                };
                if e.reversed {
                    let Some((d1, s1)) = motion_mats(a, target, 1.0, tp) else {
                        return;
                    };
                    let (Some(d1i), Some(s1i)) = (math::inverse(&d1), math::inverse(&s1)) else {
                        return;
                    };
                    dl = math::mul(&dl, &d1i);
                    sr = math::mul(&sr, &s1i);
                }
                let left = match a.frame {
                    RefFrame::Parent => Some(math::mul(&dl, &cur)),
                    RefFrame::Local => math::inverse(&tp.frame)
                        .map(|fi| math::mul(&math::mul3(&tp.frame, &dl, &fi), &cur)),
                    RefFrame::World => self.to_local_world(&dl, target, cur, st),
                };
                left.map(|m| math::mul(&m, &sr))
            }
        };
        match next {
            Some(m) if math::is_finite(&m) => {
                st.insert(target.clone(), m);
            }
            _ => {}
        }
    }

    /// 世界座標變化 `d` 作用在目標上，換算回父層局部：`P⁻¹·d·P·L`。
    fn to_local_world(
        &self,
        d: &M4,
        target: &AnimTarget,
        cur: M4,
        st: &HashMap<AnimTarget, M4>,
    ) -> Option<M4> {
        let parent = self.scene.nodes.get(target)?.parent.clone();
        let pw = match parent {
            Some(p) => world_with(self.scene, st, &p)?,
            None => IDENTITY,
        };
        let pinv = math::inverse(&pw)?;
        Some(math::mul(&math::mul3(&pinv, d, &pw), &cur))
    }

    /// 全部目標在時間 `t` 是否有無法換算的父層（給診斷用）。
    pub fn check_singular(&self, t: f64) -> Vec<AnimDiag> {
        let st = self.run(self.entries.len(), t);
        let mut out = Vec::new();
        for target in &self.order {
            if let Some(Some(p)) = self.scene.nodes.get(target).map(|n| n.parent.clone())
                && world_with(self.scene, &st, &p)
                    .and_then(|w| math::inverse(&w))
                    .is_none()
            {
                out.push(AnimDiag {
                    action_id: None,
                    target: Some(target.clone()),
                    code: DiagCode::SingularParent,
                    detail: String::new(),
                });
            }
        }
        out
    }
}

fn path_sketches(pm: &PathMotion) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in &pm.segments {
        if let super::PathSeg::Entity { sketch_id, .. } = s
            && !out.contains(sketch_id)
        {
            out.push(sketch_id.clone());
        }
    }
    out
}

fn pow3(f: Vec3, p: f64) -> Option<Vec3> {
    if f.iter().all(|v| v.is_finite() && *v > 0.0) {
        Some([f[0].powf(p), f[1].powf(p), f[2].powf(p)])
    } else {
        None
    }
}

/// 動作在進度 `p` 的變化：（參照系中左乘的矩陣, 物件軸向右乘的縮放）。
fn motion_mats(a: &AnimAction, target: &AnimTarget, p: f64, tp: &TargetPre) -> Option<(M4, M4)> {
    match &a.kind {
        ActionKind::Move { delta } => Some((math::translation(math::scale3(*delta, p)), IDENTITY)),
        ActionKind::Rotate {
            axis,
            angle_deg,
            pivot,
        } => {
            math::normalize(*axis)?;
            Some((
                math::rotation_about(*pivot, *axis, (angle_deg * p).to_radians()),
                IDENTITY,
            ))
        }
        ActionKind::Scale { factor, pivot } => {
            let f = pow3(*factor, p)?;
            match pivot {
                None => Some((IDENTITY, math::diag_scale(f))),
                Some(pv) => {
                    let rot = match a.frame {
                        RefFrame::Local => [0.0, 0.0, 0.0, 1.0],
                        RefFrame::Parent => math::decompose(&tp.start_local).1,
                        RefFrame::World => math::decompose(&tp.start_world).1,
                    };
                    Some((math::scale_about(*pv, rot, f), IDENTITY))
                }
            }
        }
        ActionKind::Pose { items, .. } => {
            let m = &items.iter().find(|it| &it.target == target)?.motion;
            let s = pow3(m.scale, p)?;
            let rot = if m.angle_deg.abs() > 0.0 {
                math::normalize(m.axis)?;
                math::rotation_about(m.pivot, m.axis, (m.angle_deg * p).to_radians())
            } else {
                IDENTITY
            };
            Some((
                math::mul(&math::translation(math::scale3(m.translate, p)), &rot),
                math::diag_scale(s),
            ))
        }
        ActionKind::Path(_)
        | ActionKind::Sampled { .. }
        | ActionKind::Dwell
        | ActionKind::Group { .. } => None,
    }
}

/// 取樣軌在軌內時間 `t` 的世界矩陣：鍵間平移線性、旋轉 slerp、縮放線性；
/// 超出首末鍵時夾住端點。
fn sampled_world(track: &super::SampledTrack, t: f64) -> Option<M4> {
    let keys = &track.keys;
    let first = keys.first()?;
    if t <= first.t || keys.len() == 1 {
        return Some(first.world);
    }
    let last = keys.last()?;
    if t >= last.t {
        return Some(last.world);
    }
    let i = keys.partition_point(|k| k.t <= t);
    let (a, b) = (&keys[i - 1], &keys[i]);
    let span = b.t - a.t;
    if span <= 0.0 {
        return Some(b.world);
    }
    let u = ((t - a.t) / span).clamp(0.0, 1.0);
    let (ta, qa, sa, _) = math::decompose(&a.world);
    let (tb, qb, sb, _) = math::decompose(&b.world);
    let pos = math::lerp3(ta, tb, u);
    let rot = math::quat_to_mat(math::quat_slerp(qa, qb, u));
    let scale = math::diag_scale(math::lerp3(sa, sb, u));
    Some(math::mul3(&math::translation(pos), &rot, &scale))
}

/// 沿路徑的世界座標剛體變化。
fn path_delta(pm: &PathMotion, path: &ResolvedPath, pre: &EntryPre, reversed: bool, p: f64) -> M4 {
    let s = path.length * p.clamp(0.0, 1.0);
    let b = pre.base;
    let tangent = matches!(pm.orient, PathOrient::Tangent { .. });
    let relative = matches!(pm.orient, PathOrient::Tangent { relative: true, .. });
    let (anchor, q) = if reversed {
        // 從原終點出發：T(P(s) + B − P(L)) · O(s)O(L)ᵀ · T(−B)
        let anchor = math::sub(b, path.point_at(path.length));
        let q = if tangent {
            math::quat_mul(
                path.frame_at(s),
                math::quat_conj(path.frame_at(path.length)),
            )
        } else {
            [0.0, 0.0, 0.0, 1.0]
        };
        (anchor, q)
    } else {
        let anchor = if pm.align_start {
            [0.0; 3]
        } else {
            math::sub(b, path.point_at(0.0))
        };
        let q = if !tangent {
            [0.0, 0.0, 0.0, 1.0]
        } else if relative {
            math::quat_mul(path.frame_at(s), math::quat_conj(path.frame_at(0.0)))
        } else {
            math::quat_mul(path.frame_at(s), math::quat_conj(pre.obj_frame))
        };
        (anchor, q)
    };
    let pos = math::add(path.point_at(s), anchor);
    math::mul3(
        &math::translation(pos),
        &math::quat_to_mat(q),
        &math::translation(math::scale3(b, -1.0)),
    )
}

/// 便利函式：一次求值（建立求值器再求 `t`）。
pub fn evaluate(scene: &AnimScene, clip: &AnimClip, t: f64) -> (Poses, Vec<AnimDiag>) {
    let ev = Evaluator::new(scene, clip);
    let poses = ev.eval(t);
    (poses, ev.diags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{Easing, SceneNodeInfo, StartRule};

    fn node(parent: Option<&str>, local: M4) -> SceneNodeInfo {
        SceneNodeInfo {
            parent: parent.map(AnimTarget::node),
            rest_local: local,
            name: String::new(),
        }
    }

    fn act(
        id: &str,
        targets: &[&str],
        frame: RefFrame,
        kind: ActionKind,
        dur: f64,
        start: StartRule,
    ) -> AnimAction {
        AnimAction {
            id: id.into(),
            name: String::new(),
            targets: targets.iter().map(|t| AnimTarget::node(*t)).collect(),
            frame,
            kind,
            duration: dur,
            start,
            delay: 0.0,
            easing: Easing::Linear,
            disabled: false,
            reversed: false,
            stop: None,
        }
    }

    fn clip(actions: Vec<AnimAction>) -> AnimClip {
        AnimClip {
            id: "c".into(),
            name: "c".into(),
            actions,
            start_poses: vec![],
            play: Default::default(),
        }
    }

    /// 櫃體（可旋轉、非等比縮放、鏡射）＋門（鉸鏈）＋抽屜。
    fn cabinet(cab: M4) -> AnimScene {
        let mut s = AnimScene::default();
        s.nodes.insert(AnimTarget::node("cab"), node(None, cab));
        s.nodes.insert(
            AnimTarget::node("door"),
            node(Some("cab"), math::translation([0.0, -200.0, 0.0])),
        );
        s.nodes.insert(
            AnimTarget::node("drawer"),
            node(Some("cab"), math::translation([0.0, 0.0, 300.0])),
        );
        s
    }

    #[test]
    fn door_follows_cabinet_moves() {
        // 父層參照系的鉸鏈旋轉：整櫃移位後門軸跟著走。
        let hinge = act(
            "open",
            &["door"],
            RefFrame::Parent,
            ActionKind::Rotate {
                axis: [0.0, 0.0, 1.0],
                angle_deg: 90.0,
                pivot: [300.0, -200.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let c = clip(vec![hinge]);
        let s0 = cabinet(IDENTITY);
        let s1 = cabinet(math::translation([1000.0, 500.0, 0.0]));
        let d = AnimTarget::node("door");
        let w0 = evaluate(&s0, &c, 1.0).0.world(&s0, &d).unwrap();
        let w1 = evaluate(&s1, &c, 1.0).0.world(&s1, &d).unwrap();
        let shifted = math::mul(&math::translation([1000.0, 500.0, 0.0]), &w0);
        assert!(math::max_abs_diff(&w1, &shifted) < 1e-9);
    }

    #[test]
    fn local_frame_move_follows_object_axes() {
        // 抽屜轉過 90°，沿自身 +X 移 100 → 世界沿 +Y。
        let mut s = cabinet(IDENTITY);
        s.nodes
            .get_mut(&AnimTarget::node("drawer"))
            .unwrap()
            .rest_local = math::mul(
            &math::translation([0.0, 0.0, 300.0]),
            &math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2),
        );
        let mv = act(
            "pull",
            &["drawer"],
            RefFrame::Local,
            ActionKind::Move {
                delta: [100.0, 0.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let (p, _) = evaluate(&s, &clip(vec![mv]), 1.0);
        let w = p.world(&s, &AnimTarget::node("drawer")).unwrap();
        assert!(math::dist(math::origin(&w), [0.0, 100.0, 300.0]) < 1e-9);
    }

    #[test]
    fn local_frame_ignores_parent_nonuniform_scale_and_mirror() {
        // 父層非等比縮放＋鏡射：局部移動仍以毫米計（以父層座標中的物件框架）。
        let cab = math::mul(
            &math::rotation_about([0.0; 3], [0.0, 0.0, 1.0], 0.3),
            &math::diag_scale([2.0, -1.0, 0.5]),
        );
        let s = cabinet(cab);
        let mv = act(
            "pull",
            &["drawer"],
            RefFrame::World,
            ActionKind::Move {
                delta: [0.0, 0.0, 50.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let (p, _) = evaluate(&s, &clip(vec![mv]), 0.5);
        let d = AnimTarget::node("drawer");
        let w0 = s.rest_world(&d).unwrap();
        let w = p.world(&s, &d).unwrap();
        assert!(
            math::dist(
                math::origin(&w),
                math::add(math::origin(&w0), [0.0, 0.0, 25.0])
            ) < 1e-9
        );
    }

    #[test]
    fn multi_turn_rotation_is_not_static() {
        let r = act(
            "spin",
            &["drawer"],
            RefFrame::Parent,
            ActionKind::Rotate {
                axis: [0.0, 0.0, 1.0],
                angle_deg: 720.0,
                pivot: [100.0, 0.0, 0.0],
            },
            2.0,
            StartRule::AfterPrevious,
        );
        let s = cabinet(IDENTITY);
        let c = clip(vec![r]);
        let d = AnimTarget::node("drawer");
        let a = evaluate(&s, &c, 0.0).0.world(&s, &d).unwrap();
        let mid = evaluate(&s, &c, 0.25).0.world(&s, &d).unwrap(); // 90°
        let end = evaluate(&s, &c, 2.0).0.world(&s, &d).unwrap();
        assert!(math::max_abs_diff(&a, &end) < 1e-9);
        assert!(math::max_abs_diff(&a, &mid) > 1.0);
    }

    #[test]
    fn out_and_back_plays_full_trip() {
        let a = act(
            "out",
            &["drawer"],
            RefFrame::Parent,
            ActionKind::Move {
                delta: [400.0, 0.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let b = act(
            "in",
            &["drawer"],
            RefFrame::Parent,
            ActionKind::Move {
                delta: [-400.0, 0.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let s = cabinet(IDENTITY);
        let c = clip(vec![a, b]);
        let d = AnimTarget::node("drawer");
        let x = |t| math::origin(&evaluate(&s, &c, t).0.world(&s, &d).unwrap())[0];
        assert!((x(1.0) - 400.0).abs() < 1e-9);
        assert!(x(2.0).abs() < 1e-9);
        assert!((x(1.5) - 200.0).abs() < 1e-9);
    }

    #[test]
    fn scale_is_geometric() {
        let sc = act(
            "s",
            &["drawer"],
            RefFrame::Parent,
            ActionKind::Scale {
                factor: [4.0, 4.0, 4.0],
                pivot: None,
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let mut s = cabinet(IDENTITY);
        s.nodes
            .get_mut(&AnimTarget::node("drawer"))
            .unwrap()
            .rest_local = math::diag_scale([0.5, 0.5, 0.5]);
        let (p, _) = evaluate(&s, &clip(vec![sc]), 0.5);
        let l = p.local[&AnimTarget::node("drawer")];
        assert!((math::len(math::column(&l, 0)) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn reversed_matches_mirror_time_for_local_rotation_and_pose() {
        use crate::anim::{Motion, TargetMotion};
        let rot = act(
            "r",
            &["drawer"],
            RefFrame::Local,
            ActionKind::Rotate {
                axis: [0.3, 0.2, 1.0],
                angle_deg: 130.0,
                pivot: [10.0, 5.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let pose = act(
            "p",
            &[],
            RefFrame::Local,
            ActionKind::Pose {
                explode_percent: None,
                items: vec![TargetMotion {
                    target: AnimTarget::node("drawer"),
                    motion: Motion {
                        translate: [20.0, 0.0, 5.0],
                        axis: [1.0, 0.0, 0.0],
                        angle_deg: 40.0,
                        pivot: [0.0, 3.0, 0.0],
                        scale: [1.5, 1.0, 0.8],
                    },
                }],
            },
            2.0,
            StartRule::AfterPrevious,
        );
        let s = cabinet(math::rotation_about([0.0; 3], [0.0, 1.0, 0.0], 0.4));
        let fwd = clip(vec![rot.clone(), pose.clone()]);
        let total = 3.0;
        let d = AnimTarget::node("drawer");
        // 反向段落：列表倒序、旗標翻轉、起點為原終點
        let end_local = evaluate(&s, &fwd, total).0.local[&d];
        let mut rr = rot.clone();
        rr.reversed = true;
        let mut pr = pose.clone();
        pr.reversed = true;
        let mut back = clip(vec![pr, rr]);
        back.start_poses = vec![crate::anim::StartPose {
            target: d.clone(),
            local: end_local,
        }];
        for k in 0..=12 {
            let t = total * k as f64 / 12.0;
            let a = evaluate(&s, &fwd, t).0.local[&d];
            let b = evaluate(&s, &back, total - t).0.local[&d];
            assert!(math::max_abs_diff(&a, &b) < 1e-9, "t={t}");
        }
    }

    #[test]
    fn jump_equals_sequential_playback() {
        let a = act(
            "a",
            &["door"],
            RefFrame::Local,
            ActionKind::Rotate {
                axis: [0.0, 0.0, 1.0],
                angle_deg: 60.0,
                pivot: [0.0; 3],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let b = act(
            "b",
            &["door"],
            RefFrame::Local,
            ActionKind::Move {
                delta: [0.0, 50.0, 0.0],
            },
            1.0,
            StartRule::WithPrevious,
        );
        let c = clip(vec![a, b]);
        let s = cabinet(IDENTITY);
        let ev = Evaluator::new(&s, &c);
        let direct = ev.eval(0.7).local;
        for k in 0..10 {
            let _ = ev.eval(k as f64 * 0.1);
        }
        assert_eq!(ev.eval(0.7).local, direct);
    }

    #[test]
    fn missing_target_is_reported() {
        let a = act(
            "a",
            &["ghost"],
            RefFrame::Parent,
            ActionKind::Move {
                delta: [1.0, 0.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        let (_, d) = evaluate(&cabinet(IDENTITY), &clip(vec![a]), 1.0);
        assert_eq!(d[0].code, DiagCode::MissingTarget);
    }

    #[test]
    fn two_parts_keep_spacing_on_path() {
        use crate::anim::{PathSeg, SketchSource};
        let mut s = AnimScene::default();
        s.nodes.insert(
            AnimTarget::node("a"),
            node(None, math::translation([0.0, 0.0, 0.0])),
        );
        s.nodes.insert(
            AnimTarget::node("b"),
            node(None, math::translation([-100.0, 0.0, 0.0])),
        );
        // 水平直線接垂直草圖上的圓弧
        let arc: Vec<Vec3> = (0..=64)
            .map(|i| {
                let a = std::f64::consts::FRAC_PI_2 * i as f64 / 64.0;
                [200.0 + 100.0 * a.sin(), 0.0, 100.0 - 100.0 * a.cos()]
            })
            .collect();
        s.sketches.insert(
            "h".into(),
            SketchSource {
                owner: None,
                entities: vec![("l".into(), vec![[0.0, 0.0, 0.0], [200.0, 0.0, 0.0]], false)],
            },
        );
        s.sketches.insert(
            "v".into(),
            SketchSource {
                owner: None,
                entities: vec![("arc".into(), arc, false)],
            },
        );
        let pm = PathMotion {
            segments: vec![
                PathSeg::Entity {
                    sketch_id: "h".into(),
                    entity_id: "l".into(),
                    reversed: false,
                },
                PathSeg::Entity {
                    sketch_id: "v".into(),
                    entity_id: "arc".into(),
                    reversed: false,
                },
            ],
            closed_start: 0.0,
            join_tol: 0.01,
            chord_tol: 0.01,
            base_local: [0.0; 3],
            align_start: false,
            orient: PathOrient::Tangent {
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                relative: true,
            },
        };
        let mut path_act = act(
            "p",
            &["a", "b"],
            RefFrame::World,
            ActionKind::Path(pm),
            3.0,
            StartRule::AfterPrevious,
        );
        path_act.easing = Easing::EaseInOut;
        let c = clip(vec![path_act]);
        let ev = Evaluator::new(&s, &c);
        assert!(ev.diags.is_empty(), "{:?}", ev.diags);
        for k in 0..=30 {
            let p = ev.eval(3.0 * k as f64 / 30.0);
            let wa = math::origin(&p.world(&s, &AnimTarget::node("a")).unwrap());
            let wb = math::origin(&p.world(&s, &AnimTarget::node("b")).unwrap());
            assert!((math::dist(wa, wb) - 100.0).abs() < 1e-6);
        }
        let end = ev.eval(3.0);
        let wa = math::origin(&end.world(&s, &AnimTarget::node("a")).unwrap());
        assert!(math::dist(wa, [300.0, 0.0, 100.0]) < 1e-6);
    }

    #[test]
    fn stop_at_freezes_only_containing_fragment() {
        // 第一段 0–1 秒移 +10（停點 0.5 凍結在 +5），第二段 1–2 秒再移 +10：
        // 整段長 2 秒不截斷，第二段照播、從凍結姿態接續。
        let mut s = AnimScene::default();
        s.nodes
            .insert(AnimTarget::node("a"), node(None, IDENTITY));
        let mut c = clip(vec![
            act(
                "m1",
                &["a"],
                RefFrame::Parent,
                ActionKind::Move {
                    delta: [10.0, 0.0, 0.0],
                },
                1.0,
                StartRule::AfterPrevious,
            ),
            act(
                "m2",
                &["a"],
                RefFrame::Parent,
                ActionKind::Move {
                    delta: [10.0, 0.0, 0.0],
                },
                1.0,
                StartRule::AfterPrevious,
            ),
        ]);
        c.play.stop_at = Some(0.5);
        let ev = Evaluator::new(&s, &c);
        assert_eq!(ev.duration, 2.0);
        let x = |t: f64| {
            ev.eval(t).local[&AnimTarget::node("a")][12]
        };
        assert!((x(0.5) - 5.0).abs() < 1e-9);
        assert!((x(1.0) - 5.0).abs() < 1e-9, "第一片段凍結、第二片段未開始");
        assert!((x(1.5) - 10.0).abs() < 1e-9, "第二片段繼續播");
        assert!((x(2.0) - 15.0).abs() < 1e-9);
    }
    #[test]
    fn sampled_track_interpolates_world_pose() {
        use crate::anim::{SampledKey, SampledTrack};
        // 物理烘焙軌：抽屜世界位置 0 秒在 z=300、1 秒滑到 x=400。
        let sampled = act(
            "phys",
            &[],
            RefFrame::World,
            ActionKind::Sampled {
                basis: None,
                tracks: vec![SampledTrack {
                    target: AnimTarget::node("drawer"),
                    keys: vec![
                        SampledKey {
                            t: 0.0,
                            world: math::translation([0.0, 0.0, 300.0]),
                        },
                        SampledKey {
                            t: 1.0,
                            world: math::translation([400.0, 0.0, 300.0]),
                        },
                    ],
                }],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        // 櫃體移位後，世界軌仍是烘焙當下的世界位置（不跟著櫃體走）。
        let s = cabinet(math::translation([1000.0, 0.0, 0.0]));
        let c = clip(vec![sampled]);
        let d = AnimTarget::node("drawer");
        let mid = evaluate(&s, &c, 0.5).0.world(&s, &d).unwrap();
        assert!(math::dist(math::origin(&mid), [200.0, 0.0, 300.0]) < 1e-9);
        let end = evaluate(&s, &c, 1.0).0.world(&s, &d).unwrap();
        assert!(math::dist(math::origin(&end), [400.0, 0.0, 300.0]) < 1e-9);
    }
}
