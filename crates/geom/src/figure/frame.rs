//! 某一秒整個場景的位置：人物的演出疊在動畫上。

use super::Stage;
use crate::Transform;
use crate::anim::eval::Poses;
use crate::anim::{AnimScene, AnimTarget};
use glam::DMat4;

/// 某一秒：物件的位置，以及每個人物的 id 與骨頭姿勢。
#[derive(Clone, Debug, Default)]
pub struct ActFrame {
    pub poses: Poses,
    pub figures: Vec<(String, Vec<Transform>)>,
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
