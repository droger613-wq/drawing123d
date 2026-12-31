//! 匯出用的整套演出：從第一步走到每一步的各種路，各演一次，排成模型檔的動畫。
//!
//! 從哪裡走來、手上有什麼會讓同一步演得不同，所以依走過的路分開；樣子一樣的只留一份。

use super::reel::{Playing, Reel, reels};
use super::stage::{Bounds, Stage, World};
use super::{FigureAct, Rig};
use crate::Vec3;
use crate::anim::{AnimClip, AnimScene, AnimTarget};
use crate::glb::{GlbAnimation, GlbSceneNode, GlbSkin};
use glam::{DMat4, DVec3};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// 一個場景最多演幾種；更多的在檢視器用同一步的第一種。
const MAX_TAKES: usize = 96;
/// 演出的動畫名稱開頭；檢視器（`acts.js`）用它分辨，不列在段落選單。
const PREFIX: &str = "d123act:";

/// 一個會做事的人物。
#[derive(Clone, Debug)]
pub struct Member {
    pub id: String,
    pub rig: Arc<Rig>,
    /// 模型裡的位置（世界座標）。
    pub base: DMat4,
    /// 在模型檔是第幾個節點，以及第一根骨頭的節點；其他骨頭照順序接在後面。
    pub node: usize,
    pub bones: usize,
    /// 解說裡有安排；沒有的只帶著自己的動作。
    pub acts: bool,
}

/// 解說的一步。
#[derive(Clone, Debug, Default)]
pub struct ScriptStep {
    /// 在這個場景；不是的話只是路過。
    pub here: bool,
    pub acts: Vec<FigureAct>,
    /// 播放的動畫（[`Script::clips`] 的 id）。
    pub clip: Option<String>,
    /// 接下來可能去第幾步。
    pub next: Vec<usize>,
}

/// 一個場景的演出要用到的東西。
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub scene: AnimScene,
    pub cast: Vec<Member>,
    /// 定點的位置，以及從模型的方向繞 Z 轉幾度。
    pub spots: HashMap<String, (Vec3, f64)>,
    pub clips: Vec<AnimClip>,
    /// 物件在模型檔是第幾個節點。
    pub nodes: HashMap<AnimTarget, usize>,
    pub skins: Vec<GlbSkin>,
    /// 全部的步驟，照檔案裡的順序。
    pub steps: Vec<ScriptStep>,
}

/// 在這個場景的前一步是哪一種（[`Script::takes`] 的位置，`None` 是還沒有），以及中間有沒有去過別的場景。
/// 人物記得做過的事，動畫則是離開過就從頭來。
pub type Came = (Option<usize>, bool);

/// 一步的一種演法。
#[derive(Clone, Debug)]
pub struct Take {
    pub step: usize,
    /// 從哪裡走來會演這一種。
    pub from: Vec<Came>,
    /// 這一步的動畫從第幾秒開始。
    pub cue: f64,
    pub reels: Vec<Reel>,
}

/// 物件的外框（世界座標、模型沒有動時），由 `boxes`（各網格自己座標的外框）拼起來。
pub fn node_bounds(nodes: &[GlbSceneNode], boxes: &[Option<Bounds>], node: usize) -> Option<Bounds> {
    let mut worlds: Vec<Option<DMat4>> = Vec::with_capacity(nodes.len());
    let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
    let local = |i: usize| DMat4::from_cols_array(&nodes[i].local);
    let mut up = DMat4::IDENTITY;
    let mut at = nodes.get(node)?.parent;
    while let Some(i) = at {
        up = local(i) * up;
        at = nodes[i].parent;
    }
    for (i, n) in nodes.iter().enumerate() {
        // 上層一定排在前面
        let parent = if i == node { Some(up) } else { n.parent.and_then(|p| *worlds.get(p)?) };
        let world = parent.map(|p| p * local(i));
        worlds.push(world);
        let (Some(world), Some((a, b))) = (world, n.mesh.and_then(|m| *boxes.get(m)?)) else { continue };
        for c in 0..8 {
            let corner = DVec3::from_array(std::array::from_fn(|k| if c >> k & 1 == 0 { a[k] } else { b[k] }));
            let p = world.transform_point3(corner);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
    }
    (lo.x <= hi.x).then(|| (lo.to_array(), hi.to_array()))
}

struct Here<'a> {
    script: &'a Script,
    bounds: &'a dyn Fn(usize) -> Option<Bounds>,
}

impl World for Here<'_> {
    fn figure(&self, id: &str) -> Option<(Arc<Rig>, DMat4)> {
        self.script.cast.iter().find(|m| m.id == id).map(|m| (m.rig.clone(), m.base))
    }

    fn spot(&self, id: &str) -> Option<(Vec3, f64)> {
        self.script.spots.get(id).copied()
    }

    fn object(&self, target: &AnimTarget) -> Option<(DMat4, Bounds)> {
        let world = self.script.scene.rest_world(target)?;
        Some((DMat4::from_cols_array(&world), (self.bounds)(*self.script.nodes.get(target)?)?))
    }
}

/// 走到某一種演法的路：在這個場景走過的步驟，以及最後播動畫的那一步。
#[derive(Clone, Default)]
struct Way {
    steps: Vec<usize>,
    clip: Option<usize>,
}

impl Script {
    /// 每一步的每一種演法。`bounds` 是節點在模型裡的外框（世界座標）。
    pub fn takes(&self, bounds: &dyn Fn(usize) -> Option<Bounds>) -> Vec<Take> {
        let world = Here { script: self, bounds };
        let cast: Vec<String> = self.acting().map(|m| m.id.clone()).collect();
        if cast.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Take> = Vec::new();
        let mut ways: Vec<Way> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        let mut seen: HashSet<(usize, Came)> = HashSet::new();
        let mut todo = VecDeque::from([(0, (None, false))]);
        while let Some((at, from)) = todo.pop_front() {
            let Some(step) = self.steps.get(at).filter(|_| seen.insert((at, from))) else { continue };
            let mut now = (from.0, from.0.is_some());
            if step.here {
                let mut way = from.0.map(|i| ways[i].clone()).unwrap_or_default();
                let before: Vec<&[FigureAct]> = way.steps.iter().map(|i| &*self.steps[*i].acts).collect();
                let stage = Stage::new(&world, &cast, &before, &step.acts);
                way.clip = step.clip.as_ref().map(|_| at).or(way.clip.filter(|_| !from.1));
                let key = format!("{at} {:?} {}", way.clip, stage.start_key());
                let take = match known.get(&key) {
                    Some(i) => *i,
                    None if out.len() >= MAX_TAKES => continue,
                    None => {
                        let clip = way.clip.and_then(|i| self.clip(i)).map(|c| Playing::new(self, c, way.clip == Some(at)));
                        let reels = reels(self, &stage, clip.as_ref());
                        out.push(Take { step: at, from: Vec::new(), cue: stage.cue(), reels });
                        way.steps.push(at);
                        ways.push(way);
                        known.insert(key, out.len() - 1);
                        out.len() - 1
                    }
                };
                out[take].from.push(from);
                now = (Some(take), false);
            }
            todo.extend(step.next.iter().map(|n| (*n, now)));
        }
        out
    }

    /// 解說裡會做事的人物，順序和 [`Stage`] 的一樣。
    pub(super) fn acting(&self) -> impl Iterator<Item = &Member> {
        self.cast.iter().filter(|m| m.acts)
    }

    fn clip(&self, step: usize) -> Option<&AnimClip> {
        let id = self.steps[step].clip.as_ref()?;
        self.clips.iter().find(|c| c.id == *id)
    }

    /// 要加進模型檔的動畫，以及檢視器挑演法用的清單。`boxes` 同 [`node_bounds`]。
    pub fn bake(&self, nodes: &[GlbSceneNode], boxes: &[Option<Bounds>]) -> (Vec<GlbAnimation>, Value) {
        let mut animations: Vec<GlbAnimation> = Vec::new();
        let mut list: Vec<Value> = Vec::new();
        for take in self.takes(&|node| node_bounds(nodes, boxes, node)) {
            let mut reels: Vec<Value> = Vec::new();
            for reel in take.reels.into_iter().filter(|r| !r.channels.is_empty()) {
                let name = format!("{PREFIX}{}", animations.len());
                reels.push(json!({ "anim": name, "again": [reel.again.0, reel.again.1] }));
                animations.push(GlbAnimation { name, channels: reel.channels, extras: Value::Null, compact: true });
            }
            list.push(json!({ "step": take.step, "from": take.from, "cue": take.cue, "reels": reels }));
        }
        (animations, list.into())
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
