//! 在別的程式裡執行互動要的全部資料：物件階層、節點、動畫段落與積木。
//! 用專案裡原來的型別，匯出的 Bevy 專案讀回來就能照同一份程式計算。

use super::model::InteractSetup;
use super::pose::Locals;
use crate::anim::eval::Evaluator;
use crate::anim::timing::{clip_duration, clip_time};
use crate::anim::{AnimClip, AnimScene, AnimTarget, SceneNodeInfo, SketchSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 場景階層裡的一個物件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayObject {
    pub target: AnimTarget,
    #[serde(flatten)]
    pub info: SceneNodeInfo,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayData {
    pub objects: Vec<PlayObject>,
    /// 段落沿著走的草圖。
    #[serde(default)]
    pub sketches: Vec<(String, SketchSource)>,
    /// 節點與鏡頭；積木的原稿不在這裡。
    pub setup: InteractSetup,
    /// 積木會播的段落。
    #[serde(default)]
    pub clips: Vec<AnimClip>,
    /// `Doc::logic_setup` 的結果；沒有積木時只能用手拖。
    #[serde(default)]
    pub logic: Option<Value>,
    /// 有「被點擊」事件的物件。
    #[serde(default)]
    pub clickable: Vec<String>,
    /// 物理，內容由 `play::physics_data` 讀寫；`None` 是沒用到。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<Value>,
}

impl PlayData {
    /// 順序固定，同一份專案每次匯出的內容才會相同。
    pub fn set_scene(&mut self, scene: AnimScene) {
        self.objects = scene.nodes.into_iter().map(|(target, info)| PlayObject { target, info }).collect();
        self.objects.sort_by(|a, b| a.target.cmp(&b.target));
        let used = |id: &str| self.clips.iter().any(|c| serde_json::to_string(c).is_ok_and(|t| t.contains(&format!("\"sketch_id\":\"{id}\""))));
        self.sketches = scene.sketches.into_iter().filter(|(id, _)| used(id)).collect();
        self.sketches.sort_by(|a, b| a.0.cmp(&b.0));
    }

    pub fn scene(&self) -> AnimScene {
        AnimScene {
            nodes: self.objects.iter().map(|o| (o.target.clone(), o.info.clone())).collect(),
            sketches: self.sketches.iter().cloned().collect(),
        }
    }
}

/// 段落播到 `time` 時各物件的姿態；`released` 的節點已改由積木或手移動，不列入。
pub fn clip_pose(scene: &AnimScene, setup: &InteractSetup, clip: &AnimClip, time: f64, released: &[String]) -> Locals {
    let at = clip_time(clip.play.loop_mode, clip_duration(clip), time);
    let mut out = Evaluator::new(scene, clip).eval(at).local;
    for n in released.iter().filter_map(|id| setup.node(id)) {
        out.remove(&n.target);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::math::translation;

    #[test]
    fn the_scene_comes_back_the_same() {
        let (group, part) = (AnimTarget::node("g_1"), AnimTarget::instance("a_1", "i_2"));
        let info = |parent, x| SceneNodeInfo { parent, rest_local: translation([x, 0.1, -3.0]), name: "門".into() };
        let mut scene = AnimScene::default();
        scene.nodes.insert(part.clone(), info(Some(group.clone()), 1.0 / 3.0));
        scene.nodes.insert(group, info(None, 2.0));
        scene.sketches.insert("sk_1".into(), SketchSource { owner: None, entities: vec![("e".into(), vec![[0.0; 3]], false)] });
        let mut data = PlayData::default();
        data.set_scene(scene.clone());
        assert!(data.sketches.is_empty(), "沒有段落用到的草圖不放");
        let back: PlayData = serde_json::from_str(&serde_json::to_string(&data).unwrap()).unwrap();
        assert_eq!(back, data);
        assert_eq!(back.scene().rest_world(&part), scene.rest_world(&part));
    }
}
