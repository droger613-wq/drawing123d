//! GLB 動畫的關鍵影格取樣（規劃 6.1）。
//!
//! 每個受控目標輸出三條軌道：局部位置、四元數旋轉、縮放（父層座標，mm、
//! Z 向上；換成 glTF 座標由寫出器處理）。同一目標的多筆動作先由求值器
//! 合成，所以一個目標每個屬性只有一條軌道。
//!
//! 取樣方式：
//! 1. 動作的開始、結束時間和段落首尾一定是關鍵影格。
//! 2. 每個區間先以固定頻率取樣；相鄰兩格轉角超過 30° 或線性內插誤差
//!    超過容差就再對半細分，避免多圈旋轉在首尾相同時被當成靜止。
//! 3. 每條軌道各自精簡：刪掉可由前後兩格內插（位置與縮放線性、旋轉球面
//!    內插）而誤差在容差內的影格。偏心旋轉、曲線路徑、緩動都靠這一步
//!    以誤差控制關鍵影格數。
//!
//! 往返模式輸出正向加倒播一個來回（長度 2T），循環與往返由檢視器重播。

use super::eval::Evaluator;
use super::math::{self, M4, quat_angle_between, quat_dot, quat_slerp};
use super::timing::clip_time;
use super::{AnimClip, AnimDiag, AnimScene, AnimTarget, DiagCode, LoopMode};
use crate::{Quat, Vec3};
use std::collections::HashMap;

/// 取樣容差。
#[derive(Clone, Copy, Debug)]
pub struct BakeOpts {
    /// 位置誤差（mm）。
    pub pos_tol: f64,
    /// 旋轉誤差（度）。
    pub ang_tol_deg: f64,
    /// 縮放倍率誤差。
    pub scale_tol: f64,
    /// 初始取樣頻率（每秒格數）。
    pub rate: f64,
}

impl Default for BakeOpts {
    fn default() -> Self {
        Self {
            pos_tol: 0.02,
            ang_tol_deg: 0.01,
            scale_tol: 1e-4,
            rate: 30.0,
        }
    }
}

/// 一條關鍵影格軌道。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track<V> {
    pub times: Vec<f64>,
    pub values: Vec<V>,
}

/// 一個目標的三條軌道。
#[derive(Clone, Debug, PartialEq)]
pub struct TargetTracks {
    pub target: AnimTarget,
    pub translation: Track<Vec3>,
    pub rotation: Track<Quat>,
    pub scale: Track<Vec3>,
}

/// 一段動畫的取樣結果。
#[derive(Clone, Debug)]
pub struct BakedClip {
    pub id: String,
    pub name: String,
    /// 段落本身的長度 T（秒）。
    pub source_length: f64,
    /// 輸出的長度：單次與循環為 T，往返為 2T。
    pub length: f64,
    pub loop_mode: LoopMode,
    pub export_repeats: u32,
    pub tracks: Vec<TargetTracks>,
    /// 求值器的診斷，加上無法以 TRS 表示的目標（`ShearNotRepresentable`）。
    pub diags: Vec<AnimDiag>,
}

impl BakedClip {
    /// 全部軌道的關鍵影格總數。
    pub fn key_count(&self) -> usize {
        self.tracks
            .iter()
            .map(|t| t.translation.times.len() + t.rotation.times.len() + t.scale.times.len())
            .sum()
    }
}

/// 單一取樣點：每個受控目標的分解結果。
#[derive(Clone, Copy)]
struct Trs {
    p: Vec3,
    q: Quat,
    s: Vec3,
    ok: bool,
}

/// 細分時判斷「轉太多」的門檻（弧度）。
const MAX_STEP_ANGLE: f64 = 30.0 * std::f64::consts::PI / 180.0;
const MAX_DEPTH: u32 = 12;

/// 把一段動畫取樣成關鍵影格。
pub fn bake_clip(scene: &AnimScene, clip: &AnimClip, opts: &BakeOpts) -> BakedClip {
    let ev = Evaluator::new(scene, clip);
    let total = ev.duration.max(0.0);
    let mode = clip.play.loop_mode;
    let length = if mode == LoopMode::PingPong {
        2.0 * total
    } else {
        total
    };
    let targets: Vec<AnimTarget> = ev.controlled().to_vec();
    let mut diags = ev.diags.clone();

    let sample = |t: f64| -> Vec<Trs> {
        let poses = ev.eval(clip_time(mode, total, t));
        targets
            .iter()
            .map(|tg| {
                let m: M4 = poses
                    .local
                    .get(tg)
                    .copied()
                    .or_else(|| ev.start_locals().get(tg).copied())
                    .or_else(|| scene.nodes.get(tg).map(|n| n.rest_local))
                    .unwrap_or(math::IDENTITY);
                let (p, q, s, ok) = math::decompose(&m);
                let ok = ok && reconstructs(&m, p, q, s);
                Trs { p, q, s, ok }
            })
            .collect()
    };

    // 1. 必要時間點：首尾與每筆動作的開始、結束（往返另含鏡射）。
    let mut breaks: Vec<f64> = vec![0.0, length];
    for (action, span) in ev.spans() {
        // 逐動作停點是速度轉折處，也要是關鍵影格。
        let stop = action.stop.and_then(|s| s.at).map(|at| span.start + at);
        for b in [span.start, span.end].into_iter().chain(stop) {
            if b.is_finite() && b > 0.0 && b < total {
                breaks.push(b);
                if mode == LoopMode::PingPong {
                    breaks.push(2.0 * total - b);
                }
            }
        }
    }
    if mode == LoopMode::PingPong {
        breaks.push(total);
    }
    breaks.retain(|b| b.is_finite());
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

    // 2. 區間取樣與細分。
    let mut times: Vec<f64> = Vec::new();
    let mut forced: Vec<bool> = Vec::new();
    let mut cache: HashMap<u64, Vec<Trs>> = HashMap::new();
    let mut get = |t: f64, cache: &mut HashMap<u64, Vec<Trs>>| -> Vec<Trs> {
        cache
            .entry(t.to_bits())
            .or_insert_with(|| sample(t))
            .clone()
    };
    if length <= 0.0 {
        times.push(0.0);
        forced.push(true);
    } else {
        for w in breaks.windows(2) {
            let (a, b) = (w[0], w[1]);
            if b - a < 1e-9 {
                continue;
            }
            let n = ((b - a) * opts.rate).ceil().max(1.0) as usize;
            let mut prev_t = a;
            let mut prev = get(a, &mut cache);
            if times.is_empty() {
                times.push(a);
                forced.push(true);
            }
            for k in 1..=n {
                let t = if k == n {
                    b
                } else {
                    a + (b - a) * k as f64 / n as f64
                };
                let cur = get(t, &mut cache);
                refine(
                    prev_t,
                    &prev,
                    t,
                    &cur,
                    0,
                    opts,
                    &mut get,
                    &mut cache,
                    &mut times,
                    &mut forced,
                );
                times.push(t);
                forced.push(k == n);
                prev_t = t;
                prev = cur;
            }
        }
    }
    let samples: Vec<Vec<Trs>> = times.iter().map(|&t| get(t, &mut cache)).collect();

    // 3. 每條軌道各自精簡。
    let mut tracks = Vec::with_capacity(targets.len());
    for (i, target) in targets.iter().enumerate() {
        let mut ps: Vec<Vec3> = Vec::with_capacity(times.len());
        let mut qs: Vec<Quat> = Vec::with_capacity(times.len());
        let mut ss: Vec<Vec3> = Vec::with_capacity(times.len());
        let mut sheared = false;
        for s in &samples {
            let v = s[i];
            sheared |= !v.ok;
            ps.push(v.p);
            let mut q = v.q;
            if let Some(last) = qs.last()
                && quat_dot(*last, q) < 0.0
            {
                q = [-q[0], -q[1], -q[2], -q[3]];
            }
            qs.push(q);
            ss.push(v.s);
        }
        if sheared {
            diags.push(AnimDiag {
                action_id: None,
                target: Some(target.clone()),
                code: DiagCode::ShearNotRepresentable,
                detail: clip.id.clone(),
            });
        }
        let pos_tol = opts.pos_tol;
        let ang_tol = opts.ang_tol_deg.to_radians();
        let scale_tol = opts.scale_tol;
        tracks.push(TargetTracks {
            target: target.clone(),
            translation: simplify(&times, &forced, &ps, |a, b, u, v| {
                math::dist(math::lerp3(*a, *b, u), *v) <= pos_tol
            }),
            rotation: simplify(&times, &forced, &qs, |a, b, u, v| {
                quat_angle_between(*a, *b) < 2.0 * MAX_STEP_ANGLE
                    && quat_angle_between(quat_slerp(*a, *b, u), *v) <= ang_tol
            }),
            scale: simplify(&times, &forced, &ss, |a, b, u, v| {
                let w = math::lerp3(*a, *b, u);
                (0..3).all(|c| (w[c] - v[c]).abs() <= scale_tol)
            }),
        });
    }

    BakedClip {
        id: clip.id.clone(),
        name: clip.name.clone(),
        source_length: total,
        length,
        loop_mode: mode,
        export_repeats: clip.play.export_repeats.max(1),
        tracks,
        diags,
    }
}

/// 分解回組的矩陣與原矩陣一致（排除剪切）。
fn reconstructs(m: &M4, p: Vec3, q: Quat, s: Vec3) -> bool {
    let back = math::trs(&crate::Transform { p, q, s });
    let scale = m.iter().fold(1.0f64, |a, v| a.max(v.abs()));
    math::max_abs_diff(&back, m) <= 1e-6 * scale
}

/// 相鄰兩格間若轉角過大或中點誤差超過容差，插入中點並遞迴。
#[allow(clippy::too_many_arguments)]
fn refine(
    t0: f64,
    a: &[Trs],
    t1: f64,
    b: &[Trs],
    depth: u32,
    opts: &BakeOpts,
    get: &mut impl FnMut(f64, &mut HashMap<u64, Vec<Trs>>) -> Vec<Trs>,
    cache: &mut HashMap<u64, Vec<Trs>>,
    times: &mut Vec<f64>,
    forced: &mut Vec<bool>,
) {
    if depth >= MAX_DEPTH || t1 - t0 < 1e-6 {
        return;
    }
    let tm = 0.5 * (t0 + t1);
    let m = get(tm, cache);
    let needs = a.iter().zip(b).zip(&m).any(|((x, y), z)| {
        quat_angle_between(x.q, y.q) > MAX_STEP_ANGLE
            || quat_angle_between(x.q, z.q) > MAX_STEP_ANGLE
            || math::dist(math::lerp3(x.p, y.p, 0.5), z.p) > opts.pos_tol
            || quat_angle_between(quat_slerp(x.q, y.q, 0.5), z.q) > opts.ang_tol_deg.to_radians()
    });
    if !needs {
        return;
    }
    refine(t0, a, tm, &m, depth + 1, opts, get, cache, times, forced);
    times.push(tm);
    forced.push(false);
    refine(tm, &m, t1, b, depth + 1, opts, get, cache, times, forced);
}

/// 貪婪精簡：從保留的一格往後延伸，直到中間有一格無法由兩端內插表示，
/// 或碰到必要時間點。
pub(crate) fn simplify<V: Copy>(
    times: &[f64],
    forced: &[bool],
    vals: &[V],
    fits: impl Fn(&V, &V, f64, &V) -> bool,
) -> Track<V> {
    let n = times.len();
    let mut out = Track {
        times: Vec::new(),
        values: Vec::new(),
    };
    if n == 0 {
        return out;
    }
    out.times.push(times[0]);
    out.values.push(vals[0]);
    let mut i = 0;
    while i + 1 < n {
        let mut j = i + 1;
        if !forced[j] {
            let mut k = j + 1;
            while k < n {
                let span = times[k] - times[i];
                let ok = span > 0.0
                    && (i + 1..k)
                        .all(|m| fits(&vals[i], &vals[k], (times[m] - times[i]) / span, &vals[m]));
                if !ok {
                    break;
                }
                j = k;
                if forced[k] {
                    break;
                }
                k += 1;
            }
        }
        out.times.push(times[j]);
        out.values.push(vals[j]);
        i = j;
    }
    out
}

/// 在時間 `t` 依軌道內插（位置與縮放線性、旋轉球面內插），與 glTF
/// LINEAR 取樣器相同。測試與檢查用。
pub fn sample_track_vec(track: &Track<Vec3>, t: f64) -> Option<Vec3> {
    let (i, u) = locate(&track.times, t)?;
    Some(if u <= 0.0 {
        track.values[i]
    } else {
        math::lerp3(track.values[i], track.values[i + 1], u)
    })
}

pub fn sample_track_quat(track: &Track<Quat>, t: f64) -> Option<Quat> {
    let (i, u) = locate(&track.times, t)?;
    Some(if u <= 0.0 {
        track.values[i]
    } else {
        quat_slerp(track.values[i], track.values[i + 1], u)
    })
}

fn locate(times: &[f64], t: f64) -> Option<(usize, f64)> {
    let n = times.len();
    if n == 0 {
        return None;
    }
    if t <= times[0] || n == 1 {
        return Some((0, 0.0));
    }
    if t >= times[n - 1] {
        return Some((n - 1, 0.0));
    }
    let i = times
        .partition_point(|x| *x <= t)
        .saturating_sub(1)
        .min(n - 2);
    let span = times[i + 1] - times[i];
    Some((
        i,
        if span > 0.0 {
            (t - times[i]) / span
        } else {
            0.0
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{
        ActionKind, AnimAction, Easing, PlaySettings, RefFrame, SceneNodeInfo, StartRule,
    };

    fn scene() -> AnimScene {
        let mut s = AnimScene::default();
        let mut door = math::IDENTITY;
        door[12] = 100.0;
        s.nodes.insert(
            AnimTarget::node("door"),
            SceneNodeInfo {
                parent: None,
                rest_local: door,
                name: "Door".into(),
            },
        );
        s
    }

    fn action(id: &str, kind: ActionKind, dur: f64, start: StartRule) -> AnimAction {
        AnimAction {
            id: id.into(),
            name: String::new(),
            targets: vec![AnimTarget::node("door")],
            frame: RefFrame::World,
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

    fn clip(actions: Vec<AnimAction>, mode: LoopMode) -> AnimClip {
        AnimClip {
            id: "c".into(),
            name: "C".into(),
            actions,
            start_poses: Vec::new(),
            play: PlaySettings {
                loop_mode: mode,
                export_repeats: 1,
                stop_at: None,
            },
        }
    }

    /// 以軌道重建某時刻的局部矩陣。
    fn rebuilt(t: &TargetTracks, time: f64) -> M4 {
        math::trs(&crate::Transform {
            p: sample_track_vec(&t.translation, time).unwrap(),
            q: sample_track_quat(&t.rotation, time).unwrap(),
            s: sample_track_vec(&t.scale, time).unwrap(),
        })
    }

    fn check_against_eval(sc: &AnimScene, c: &AnimClip, baked: &BakedClip, opts: &BakeOpts) {
        let ev = Evaluator::new(sc, c);
        let tr = &baked.tracks[0];
        let steps = 997;
        for k in 0..=steps {
            let t = baked.length * k as f64 / steps as f64;
            let truth = ev
                .eval(clip_time(c.play.loop_mode, baked.source_length, t))
                .local[&tr.target];
            let got = rebuilt(tr, t);
            // 物件上離原點 100 mm 的點，誤差在容差的數倍內
            for p in [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 50.0]] {
                let a = math::transform_point(&truth, p);
                let b = math::transform_point(&got, p);
                let lim = opts.pos_tol * 2.0 + 100.0 * opts.ang_tol_deg.to_radians() * 4.0 + 0.01;
                assert!(
                    math::dist(a, b) <= lim,
                    "t={t} 誤差 {} > {lim}",
                    math::dist(a, b)
                );
            }
        }
    }

    #[test]
    fn 偏心門軸_關鍵影格內插誤差在容差內() {
        let sc = scene();
        let c = clip(
            vec![action(
                "a",
                ActionKind::Rotate {
                    axis: [0.0, 0.0, 1.0],
                    angle_deg: 90.0,
                    pivot: [0.0, 0.0, 0.0],
                },
                2.0,
                StartRule::AfterPrevious,
            )],
            LoopMode::Once,
        );
        let opts = BakeOpts::default();
        let b = bake_clip(&sc, &c, &opts);
        assert_eq!(b.length, 2.0);
        let tr = &b.tracks[0];
        assert_eq!(*tr.translation.times.last().unwrap(), 2.0);
        // 偏心旋轉的位置走圓弧：不只首尾兩格
        assert!(tr.translation.times.len() > 2);
        // 終點：門板從 (100,0,0) 轉到 (0,100,0)
        let end = sample_track_vec(&tr.translation, 2.0).unwrap();
        assert!(math::dist(end, [0.0, 100.0, 0.0]) < 1e-9);
        // 縮放不變：只有首尾
        assert_eq!(tr.scale.times.len(), 2);
        check_against_eval(&sc, &c, &b, &opts);
        assert!(b.diags.is_empty());
    }

    #[test]
    fn 多圈旋轉_首尾相同也保留中間影格() {
        let sc = scene();
        for deg in [360.0, 720.0, -720.0] {
            let c = clip(
                vec![action(
                    "a",
                    ActionKind::Rotate {
                        axis: [0.0, 0.0, 1.0],
                        angle_deg: deg,
                        pivot: [100.0, 0.0, 0.0],
                    },
                    1.0,
                    StartRule::AfterPrevious,
                )],
                LoopMode::Once,
            );
            let opts = BakeOpts::default();
            let b = bake_clip(&sc, &c, &opts);
            let tr = &b.tracks[0];
            // 每格之間轉角不超過 60°，720° 至少 13 格
            let need = (deg.abs() / 60.0) as usize + 1;
            assert!(
                tr.rotation.times.len() >= need,
                "{deg}: {}",
                tr.rotation.times.len()
            );
            for w in tr.rotation.values.windows(2) {
                assert!(quat_angle_between(w[0], w[1]) < 2.0 * MAX_STEP_ANGLE + 1e-9);
            }
            // 中途四分之一：轉了 deg/4
            let q = sample_track_quat(&tr.rotation, 0.25).unwrap();
            let want = math::quat_from_axis_angle([0.0, 0.0, 1.0], (deg / 4.0f64).to_radians());
            assert!(quat_angle_between(q, want) < 1e-3, "{deg}");
            check_against_eval(&sc, &c, &b, &opts);
        }
    }

    #[test]
    fn 緩動與動作交界_交界一定有影格() {
        let sc = scene();
        let mut a = action(
            "a",
            ActionKind::Move {
                delta: [200.0, 0.0, 0.0],
            },
            1.0,
            StartRule::AfterPrevious,
        );
        a.easing = Easing::EaseInOut;
        let b2 = action(
            "b",
            ActionKind::Move {
                delta: [0.0, 0.0, 50.0],
            },
            0.5,
            StartRule::AfterPrevious,
        );
        let c = clip(vec![a, b2], LoopMode::Once);
        let opts = BakeOpts::default();
        let b = bake_clip(&sc, &c, &opts);
        assert!((b.length - 1.5).abs() < 1e-12);
        let tr = &b.tracks[0];
        assert!(
            tr.translation
                .times
                .iter()
                .any(|t| (*t - 1.0).abs() < 1e-12)
        );
        // 緩動要多格，等速段只要兩端
        let after: Vec<_> = tr.translation.times.iter().filter(|t| **t > 1.0).collect();
        assert_eq!(after.len(), 1);
        assert!(tr.translation.times.len() > 4);
        // 旋轉不動：首尾、交界
        assert_eq!(tr.rotation.times.len(), 3);
        check_against_eval(&sc, &c, &b, &opts);
    }

    #[test]
    fn 往返輸出來回_鏡射縮放可表示() {
        let sc = scene();
        let c = clip(
            vec![action(
                "a",
                ActionKind::Scale {
                    factor: [0.5, 2.0, 1.0],
                    pivot: None,
                },
                1.0,
                StartRule::AfterPrevious,
            )],
            LoopMode::PingPong,
        );
        let opts = BakeOpts::default();
        let b = bake_clip(&sc, &c, &opts);
        assert!((b.length - 2.0).abs() < 1e-12);
        let tr = &b.tracks[0];
        let mid = sample_track_vec(&tr.scale, 1.0).unwrap();
        let end = sample_track_vec(&tr.scale, 2.0).unwrap();
        assert!(math::dist(mid, [0.5, 2.0, 1.0]) < 1e-9, "{mid:?}");
        assert!(math::dist(end, [1.0, 1.0, 1.0]) < 1e-9, "{end:?}");
        check_against_eval(&sc, &c, &b, &opts);
    }

    #[test]
    fn 鏡射物件旋轉_縮放保留負號不報剪切() {
        let mut sc = scene();
        let n = sc.nodes.get_mut(&AnimTarget::node("door")).unwrap();
        n.rest_local[0] = -1.0;
        let c = clip(
            vec![action(
                "a",
                ActionKind::Rotate {
                    axis: [0.0, 0.0, 1.0],
                    angle_deg: 180.0,
                    pivot: [0.0, 0.0, 0.0],
                },
                1.0,
                StartRule::AfterPrevious,
            )],
            LoopMode::Once,
        );
        let opts = BakeOpts::default();
        let b = bake_clip(&sc, &c, &opts);
        assert!(b.diags.is_empty(), "{:?}", b.diags);
        let tr = &b.tracks[0];
        assert_eq!(tr.scale.times.len(), 2);
        assert!(tr.scale.values.iter().all(|s| (s[0] + 1.0).abs() < 1e-9));
        check_against_eval(&sc, &c, &b, &opts);
    }

    #[test]
    fn 剪切姿態列出受影響目標() {
        let mut sc = scene();
        // 父層非等比縮放＋子層旋轉在父座標中看不出剪切；直接給帶剪切的起始姿態
        let mut c = clip(
            vec![action(
                "a",
                ActionKind::Move {
                    delta: [10.0, 0.0, 0.0],
                },
                1.0,
                StartRule::AfterPrevious,
            )],
            LoopMode::Once,
        );
        let mut sheared = math::IDENTITY;
        sheared[4] = 0.5;
        c.start_poses.push(crate::anim::StartPose {
            target: AnimTarget::node("door"),
            local: sheared,
        });
        sc.nodes.get_mut(&AnimTarget::node("door")).unwrap().name = "Door".into();
        let b = bake_clip(&sc, &c, &BakeOpts::default());
        assert!(
            b.diags
                .iter()
                .any(|d| d.code == DiagCode::ShearNotRepresentable
                    && d.target == Some(AnimTarget::node("door")))
        );
    }
}
