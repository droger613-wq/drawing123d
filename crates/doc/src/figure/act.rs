//! 解說裡的人物：指到的東西還在不在、要做多久，以及某一秒整個場景的位置。

use crate::scenes::SceneView;
use crate::{Doc, GroupNode, SceneNode, t_to_mat};
use geom::anim::eval::Poses;
use geom::anim::{AnimScene, AnimTarget};
use geom::figure::{Beats, Bounds, FigureAct, Hold, Rig, Stage, World, walk_secs};
use geom::guide::GuideStep;
use geom::{Transform, Vec3};
use glam::DMat4;
use std::sync::Arc;

/// 某一秒：物件的位置，以及每個人物的 id 與骨頭姿勢。
#[derive(Clone, Debug, Default)]
pub struct ActFrame {
    pub poses: Poses,
    pub figures: Vec<(String, Vec<Transform>)>,
}

fn group_in<'a>(nodes: &'a [SceneNode], up: DMat4, id: &str) -> Option<(&'a GroupNode, DMat4)> {
    nodes.iter().find_map(|n| {
        let SceneNode::Group(g) = n else { return None };
        let world = up * t_to_mat(&g.t);
        if g.id == id { Some((g, world)) } else { group_in(&g.children, world, id) }
    })
}

/// 其中一個在另一個裡面，或就是同一個。
fn nested(nodes: &[SceneNode], a: &str, b: &str) -> bool {
    fn holds(nodes: &[SceneNode], id: &str) -> bool {
        nodes.iter().any(|n| n.id() == id || matches!(n, SceneNode::Group(g) if holds(&g.children, id)))
    }
    let inside = |outer: &str, inner: &str| group_in(nodes, DMat4::IDENTITY, outer).is_some_and(|(g, _)| holds(&g.children, inner));
    a == b || inside(a, b) || inside(b, a)
}

/// 建立一步的畫面時，從正在編輯的場景查東西。
struct Here<'a> {
    doc: &'a Doc,
    scene: AnimScene,
    bounds: &'a dyn Fn(&AnimTarget) -> Option<Bounds>,
}

impl World for Here<'_> {
    fn figure(&self, id: &str) -> Option<(Arc<Rig>, DMat4)> {
        let (group, world) = group_in(&self.doc.nodes, DMat4::IDENTITY, id)?;
        Some((self.doc.shared_rig(group.rig.as_ref()?)?.clone(), world))
    }

    fn spot(&self, id: &str) -> Option<(Vec3, f64)> {
        self.doc.interact.places.entry(id).map(|e| (e.at, e.turn))
    }

    fn object(&self, target: &AnimTarget) -> Option<(DMat4, Bounds)> {
        let world = self.scene.rest_world(target)?;
        Some((DMat4::from_cols_array(&world), (self.bounds)(target)?))
    }
}

impl Doc {
    fn shared_rig(&self, id: &str) -> Option<&Arc<Rig>> {
        self.rigs.iter().find(|r| r.id == id)
    }

    /// 安排的人物、定點、物件或動作已經不在。
    pub fn act_lost(&self, view: &SceneView<'_>, act: &FigureAct) -> bool {
        let rig = group_in(view.nodes, DMat4::IDENTITY, &act.figure).and_then(|(g, _)| self.rig(g.rig.as_ref()?));
        let gone = |t: &AnimTarget| view.object_name(t).is_none();
        let tool = matches!(&act.hold, Hold::Take(g) if gone(&g.tool));
        tool || rig.is_none_or(|r| act.motion.as_ref().is_some_and(|m| r.motion(m).is_none()))
            || act.go.as_ref().is_some_and(|id| view.interact.places.entry(id).is_none())
            || act.reach.as_ref().is_some_and(gone)
    }

    /// 新安排的要找得到；原來就安排著、後來被刪掉的先留著。
    pub(crate) fn check_acts(&self, step: &GuideStep, was: Option<&GuideStep>) -> Result<(), String> {
        let Some(view) = self.scene_view(&step.scene) else { return Ok(()) };
        for act in step.acts.iter().filter(|a| was.is_none_or(|w| !w.acts.contains(a))) {
            if self.act_lost(&view, act) {
                return Err("找不到解說步驟的人物，或要去的定點、要碰的物件、要做的動作".into());
            }
            if matches!(&act.hold, Hold::Take(g) if nested(view.nodes, &act.figure, g.tool.leaf_id())) {
                return Err("人物不能拿自己身上的物件".into());
            }
        }
        Ok(())
    }

    /// 這一步的人物安排：動畫等幾秒才開始、全部做完要幾秒。沒有人物時是 `None`。
    pub(crate) fn act_secs(&self, step: &GuideStep) -> Option<(f64, f64)> {
        let view = self.scene_view(&step.scene)?;
        let spot = |act: &FigureAct| Some(view.interact.places.entry(act.go.as_ref()?)?.at);
        let one = |act: &FigureAct| {
            let (group, world) = group_in(view.nodes, DMat4::IDENTITY, &act.figure)?;
            let rig = self.rig(group.rig.as_ref()?)?;
            let motion = act.motion.as_ref().and_then(|id| rig.motion(id)).map(|m| m.secs);
            let Some(to) = spot(act) else {
                return Some(Beats::new(&FigureAct { go: None, ..act.clone() }, 0.0, motion));
            };
            let before = self.guide.steps.iter().take_while(|s| s.id != step.id).filter(|s| s.scene == step.scene);
            let went = before.flat_map(|s| &s.acts).filter(|a| a.figure == act.figure).filter_map(spot).last();
            let from = went.unwrap_or_else(|| world.transform_point3(rig.foot().into()).to_array());
            let tall = rig.tall() * world.transform_vector3(glam::DVec3::Z).length();
            Some(Beats::new(act, walk_secs(from, to, tall), motion))
        };
        let beats: Vec<Beats> = step.acts.iter().filter_map(one).collect();
        let end = beats.iter().map(|b| b.end).reduce(f64::max)?;
        Some((Beats::cue(&beats), end))
    }

    /// 正在編輯的場景裡，這一步的人物怎麼演。`before` 是這一步之前走過的步驟（由前到後），
    /// `bounds` 是物件在模型裡的外框（世界座標）。這個場景的解說沒有安排人物時是 `None`。
    pub fn act_stage(&self, step: &GuideStep, before: &[&GuideStep], bounds: &dyn Fn(&AnimTarget) -> Option<Bounds>) -> Option<Stage> {
        let mut cast: Vec<String> = Vec::new();
        for act in self.guide.steps.iter().filter(|s| s.scene == step.scene).flat_map(|s| &s.acts) {
            if !act.is_idle() && !cast.contains(&act.figure) {
                cast.push(act.figure.clone());
            }
        }
        let before: Vec<&[FigureAct]> = before.iter().filter(|s| s.scene == step.scene).map(|s| &*s.acts).collect();
        let world = Here { doc: self, scene: self.anim_scene_nodes(), bounds };
        Some(Stage::new(&world, &cast, &before, &step.acts)).filter(|s| !s.is_empty())
    }
}

/// 第 `t` 秒的樣子，疊在動畫的姿態 `base` 上。
pub fn act_frame(stage: &Stage, t: f64, scene: &AnimScene, base: &Poses) -> ActFrame {
    let mat = |m: [f64; 16]| DMat4::from_cols_array(&m);
    let moved = |target: &AnimTarget| {
        let now = base.world(scene, target).zip(scene.rest_world(target));
        now.map_or(DMat4::IDENTITY, |(now, rest)| mat(now) * mat(rest).inverse())
    };
    let shown = stage.at(t, &moved);
    let mut poses = base.clone();
    let mut put = |target: AnimTarget, world: DMat4| {
        let up = scene.nodes.get(&target).and_then(|n| n.parent.as_ref()).and_then(|p| poses.world(scene, p));
        let up = up.map_or(DMat4::IDENTITY, mat);
        poses.local.insert(target, (up.inverse() * world).to_cols_array());
    };
    let mut figures = Vec::new();
    for f in shown.figures {
        put(AnimTarget::node(&f.id), f.world);
        figures.push((f.id, f.pose));
    }
    shown.tools.into_iter().for_each(|(tool, world)| put(tool, world));
    ActFrame { poses, figures }
}

#[cfg(test)]
#[path = "act_tests.rs"]
mod tests;
