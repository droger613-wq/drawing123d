//! 把演出排成關鍵影格：人物的位置、每根骨頭與手上的工具各一組軌道。

use super::Script;
use super::act_frame;
use super::stage::Stage;
use crate::Transform;
use crate::anim::bake::simplify;
use crate::anim::eval::{Evaluator, Poses};
use crate::anim::math::{self, M4, quat_angle_between, quat_slerp};
use crate::anim::timing::clip_time;
use crate::anim::{AnimClip, AnimTarget, LoopMode};
use crate::glb::{GlbChannel, GlbPath};

/// 每秒取樣幾格；精簡之後通常剩幾分之一。
const RATE: f64 = 30.0;
/// 精簡的容差：位置（mm）、角度（弧度）、倍率。
const FAR: f64 = 0.3;
const ANGLE: f64 = 0.0015;
const SIZE: f64 = 1e-3;

/// 一個人物在一步裡的軌道。
#[derive(Clone, Debug)]
pub struct Reel {
    pub channels: Vec<GlbChannel>,
    /// 播到後一個時間就回到前一個，一直重複；一樣時停在最後。
    pub again: (f64, f64),
}

/// 一步裡同時播的動畫。
pub(super) struct Playing<'a> {
    ev: Evaluator<'a>,
    mode: LoopMode,
    /// 播一次的長度。
    length: f64,
    /// 這一步自己的從頭播；前面步驟的停在播完的樣子。
    own: bool,
}

impl<'a> Playing<'a> {
    pub(super) fn new(script: &'a Script, clip: &'a AnimClip, own: bool) -> Self {
        let ev = Evaluator::new(&script.scene, clip);
        let mode = clip.play.loop_mode;
        let total = ev.duration.max(0.0);
        let length = if mode == LoopMode::PingPong { total * 2.0 } else { total };
        Self { ev, mode, length, own }
    }

    /// 開始播之後第 `t` 秒。
    fn at(&self, t: f64) -> Poses {
        let t = if self.own { t.clamp(0.0, self.length) } else { self.length };
        self.ev.eval(clip_time(self.mode, self.ev.duration.max(0.0), t))
    }
}

fn split(m: &M4) -> Transform {
    let (p, q, s, _) = math::decompose(m);
    Transform { p, q, s }
}

/// 每個人物一段。
pub(super) fn reels(script: &Script, stage: &Stage, clip: Option<&Playing<'_>>) -> Vec<Reel> {
    let cue = stage.cue();
    let busy = clip.filter(|c| c.own).map_or(0.0, |c| cue + c.length);
    let settled = stage.settled().max(busy);
    let still = |target: &AnimTarget| script.scene.nodes.get(target).map_or(math::IDENTITY, |n| n.rest_local);
    let one = |(k, member): (usize, &super::Member)| {
        let end = settled + stage.cycle(k);
        let count = (end * RATE).ceil().max(1.0) as usize;
        let times: Vec<f64> = (0..=count).map(|i| end * i as f64 / count as f64).collect();
        let tools: Vec<(&AnimTarget, usize)> =
            stage.carries(k).into_iter().filter_map(|t| Some((t, *script.nodes.get(t)?))).collect();
        let body = AnimTarget::node(&member.id);
        // 依序是人物、工具、骨頭
        let mut paths: Vec<Vec<Transform>> = vec![Vec::with_capacity(times.len()); 1 + tools.len() + member.rig.bones.len()];
        for t in &times {
            let base = clip.map(|c| c.at(t - cue)).unwrap_or_default();
            let frame = act_frame(stage, *t, &script.scene, &base);
            let local = |target: &AnimTarget| split(&frame.poses.local.get(target).copied().unwrap_or_else(|| still(target)));
            let props = std::iter::once(&body).chain(tools.iter().map(|(t, _)| *t)).map(local);
            for (path, now) in paths.iter_mut().zip(props.chain(frame.figures[k].1.iter().cloned())) {
                path.push(now);
            }
        }
        let bones = (0..member.rig.bones.len()).map(|i| (member.bones + i, member.rig.bones[i].rest.clone()));
        // 這一步的動畫也可能移動人物和工具，所以沒動也要寫
        let props = std::iter::once(member.node).chain(tools.iter().map(|(_, node)| *node)).map(|node| (node, None));
        let bones = bones.map(|(node, rest)| (node, Some(rest)));
        let tracks = props.chain(bones).zip(&paths).flat_map(|((node, rest), path)| channels(node, rest.as_ref(), &times, path));
        Reel { channels: tracks.collect(), again: (settled, end) }
    };
    script.cast.iter().enumerate().map(one).collect()
}

fn near3(a: [f64; 3], b: [f64; 3], by: f64) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= by)
}

/// 一個節點的軌道；一直和 `rest` 一樣的不寫，`rest` 是 `None` 時都寫。
fn channels(node: usize, rest: Option<&Transform>, times: &[f64], path: &[Transform]) -> Vec<GlbChannel> {
    let forced: Vec<bool> = (0..times.len()).map(|i| i == 0 || i + 1 == times.len()).collect();
    let mut out = Vec::new();
    let mut put = |path, times: Vec<f64>, values: Vec<f64>| out.push(GlbChannel { node, path, times, values });
    let mut vectors = |way, pick: fn(&Transform) -> [f64; 3], by: f64| {
        let list: Vec<[f64; 3]> = path.iter().map(pick).collect();
        if rest.is_some_and(|r| list.iter().all(|v| near3(*v, pick(r), by))) {
            return;
        }
        let track = simplify(times, &forced, &list, |a, b, u, v| near3(math::lerp3(*a, *b, u), *v, by));
        put(way, track.times, track.values.concat());
    };
    vectors(GlbPath::Translation, |t| t.p, FAR);
    vectors(GlbPath::Scale, |t| t.s, SIZE);
    if rest.is_none_or(|r| path.iter().any(|t| quat_angle_between(t.q, r.q) > ANGLE)) {
        let mut list: Vec<[f64; 4]> = Vec::with_capacity(path.len());
        for t in path {
            // 相鄰兩格同一側，內插才不會繞遠路
            let back = list.last().is_some_and(|last| math::quat_dot(*last, t.q) < 0.0);
            list.push(if back { t.q.map(|v| -v) } else { t.q });
        }
        let fits = |a: &[f64; 4], b: &[f64; 4], u, v: &[f64; 4]| {
            quat_angle_between(*a, *b) < 1.0 && quat_angle_between(quat_slerp(*a, *b, u), *v) <= ANGLE
        };
        let track = simplify(times, &forced, &list, fits);
        put(GlbPath::Rotation, track.times, track.values.concat());
    }
    out
}
