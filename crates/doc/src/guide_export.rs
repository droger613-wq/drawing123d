//! 解說放進匯出檔：每一步換成檢視器直接用得到的編號（第幾個場景、第幾段動畫、模型檔的哪個節點）。

use crate::Doc;
use crate::anim_export::{AnimExportPlan, Interactive};
use geom::anim::AnimClip;
use geom::guide::{GuideStep, LEAD};
use geom::interact::object_id;
use serde_json::{Value, json};

/// 物件在模型檔的節點編號。
fn node_of(plan: &AnimExportPlan, id: &str) -> Option<usize> {
    plan.nodes.iter().position(|n| n.extras.as_ref().is_some_and(|x| x["d123"]["id"] == id))
}

impl Doc {
    /// 解說在這個場景播放的動畫；匯出時要一起帶上。
    pub(crate) fn guide_clips(&self) -> impl Iterator<Item = &AnimClip> {
        let here = self.guide.steps.iter().filter(|s| s.scene == self.scenes().active());
        here.filter_map(|s| self.anim_clip(s.clip.as_ref()?))
    }

    /// 只要匯出解說，而它沒用到這個場景。
    pub(crate) fn guide_skips(&self, scene: &str, clips: bool, content: Interactive) -> bool {
        let only = !clips && content == Interactive { guide: true, ..Default::default() };
        only && !self.guide.steps.iter().any(|s| s.scene == scene)
    }

    /// 給離線 HTML 檢視器的解說；`scenes` 是放進檔案的場景 id 與規劃，照檔案裡的順序。
    /// 場景沒放進檔案的步驟略過，一步都不剩時是 `None`。
    pub fn guide_viewer(&self, scenes: &[(&str, &AnimExportPlan)]) -> Option<Value> {
        let steps: Vec<Value> = (self.guide.steps.iter())
            .filter_map(|s| {
                let at = scenes.iter().position(|(id, _)| *id == s.scene)?;
                Some(self.step_viewer(s, at, scenes[at].1))
            })
            .collect();
        (!steps.is_empty()).then(|| json!({ "lead": LEAD, "steps": steps }))
    }

    fn step_viewer(&self, step: &GuideStep, scene: usize, plan: &AnimExportPlan) -> Value {
        let mut out = json!({ "scene": scene, "text": step.text, "secs": self.step_look(step).secs });
        if let Some(view) = &step.view {
            let mut shot = view.viewer(true);
            if let Some(about) = view.path.as_ref().and_then(|p| p.about.as_ref()) {
                shot["about"]["node"] = json!(node_of(plan, &about.object));
            }
            out["view"] = shot;
        }
        let clip = step.clip.as_ref().and_then(|id| plan.clips.iter().position(|c| c.id == *id));
        if let Some(clip) = clip {
            out["clip"] = clip.into();
        }
        // 沒有放進檔案的物件不標示
        let mark = step.mark.as_ref().and_then(|t| {
            let name = self.scene_view(&step.scene)?.object_name(t)?;
            Some(json!({ "node": node_of(plan, &object_id(t))?, "name": name }))
        });
        if let Some(mark) = mark {
            out["mark"] = mark;
        }
        out
    }
}

#[cfg(test)]
#[path = "guide_export_tests.rs"]
mod tests;
