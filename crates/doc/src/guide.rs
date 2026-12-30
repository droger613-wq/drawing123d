//! 解說步驟與場景的接合：步驟指到的場景、動畫與物件還在不在、要停多久。
//! 資料在 `geom::guide`。東西被刪掉時步驟留著，讓人看得到、改得掉，寫好的說明不會跟著不見。

use crate::scenes::SceneView;
use crate::{Doc, SceneNode};
use geom::anim::AnimTarget;
use geom::anim::timing::clip_duration;
use geom::guide::{Guide, GuideStep, auto_secs};

/// 一個步驟現在的狀況。
#[derive(Clone, Debug, PartialEq)]
pub struct StepLook {
    /// 照內容算的秒數。
    pub auto: f64,
    /// 實際停留的秒數。
    pub secs: f64,
    pub scene_lost: bool,
    pub clip_lost: bool,
    pub mark_lost: bool,
}

impl StepLook {
    pub fn lost(&self) -> bool {
        self.scene_lost || self.clip_lost || self.mark_lost
    }
}

/// 物件的名稱；不在清單裡是 `None`。
fn name_in(nodes: &[SceneNode], target: &AnimTarget) -> Option<String> {
    nodes.iter().find_map(|n| match (n, target) {
        (n, AnimTarget::Node { id }) if n.id() == id => Some(n.name().to_owned()),
        (SceneNode::Group(g), _) => name_in(&g.children, target),
        (SceneNode::Assembly(a), AnimTarget::Instance { assembly_id, instance_id }) if a.id == *assembly_id => {
            let found = a.instances.iter().find(|i| i.id == *instance_id)?;
            Some(found.name.clone().unwrap_or_else(|| found.id.clone()))
        }
        _ => None,
    })
}

impl SceneView<'_> {
    /// 物件在這個場景的名稱；不在這裡是 `None`。
    pub fn object_name(&self, target: &AnimTarget) -> Option<String> {
        name_in(self.nodes, target)
    }
}

impl Doc {
    pub fn scene_view(&self, id: &str) -> Option<SceneView<'_>> {
        self.scene_views().find(|v| v.id == id)
    }

    /// 取代整份解說步驟。不正確時文件不變；回傳有沒有改變。
    pub fn set_guide(&mut self, guide: Guide) -> Result<bool, String> {
        guide.validate()?;
        guide.steps.iter().try_for_each(|s| self.check_step(s))?;
        let changed = guide != self.guide;
        self.guide = guide;
        Ok(changed)
    }

    /// 新選的場景、動畫與物件要找得到；原來就選著、後來被刪掉的先留著。
    fn check_step(&self, step: &GuideStep) -> Result<(), String> {
        let was = self.guide.step(&step.id).filter(|w| w.scene == step.scene);
        let look = self.step_look(step);
        if look.scene_lost && was.is_none() {
            return Err("找不到這個場景".into());
        }
        if look.clip_lost && was.is_none_or(|w| w.clip != step.clip) {
            return Err("找不到解說步驟的動畫".into());
        }
        if look.mark_lost && was.is_none_or(|w| w.mark != step.mark) {
            return Err("找不到要標示的物件".into());
        }
        Ok(())
    }

    pub fn step_look(&self, step: &GuideStep) -> StepLook {
        let view = self.scene_view(&step.scene);
        let clip = step.clip.as_ref().map(|id| view.as_ref().and_then(|v| v.anim_clips.iter().find(|c| c.id == *id)));
        let mark = step.mark.as_ref().map(|t| view.as_ref().and_then(|v| v.object_name(t)));
        let path = step.view.as_ref().and_then(|v| v.path.as_ref()).map(|p| p.secs());
        let auto = auto_secs(&step.text, clip.flatten().map(clip_duration), path);
        StepLook {
            auto,
            secs: step.secs.unwrap_or(auto),
            scene_lost: view.is_none(),
            clip_lost: clip.is_some_and(|c| c.is_none()),
            mark_lost: mark.is_some_and(|m| m.is_none()),
        }
    }

    /// 全部步驟照順序播完要幾秒。
    pub fn guide_secs(&self) -> f64 {
        self.guide.steps.iter().map(|s| self.step_look(s).secs).sum()
    }
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
