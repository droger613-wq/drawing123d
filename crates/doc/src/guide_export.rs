//! 解說放進匯出檔：每一步換成檢視器直接用得到的編號（第幾個場景、第幾段動畫、模型檔的哪個節點）。

use crate::Doc;
use crate::anim_export::{AnimExportPlan, Interactive};
use geom::anim::AnimClip;
use geom::figure::ScriptStep;
use geom::guide::{Guide, GuideStep, LEAD, Leave};
use geom::interact::object_id;
use serde_json::{Value, json};

/// 物件在模型檔的節點編號。
fn node_of(plan: &AnimExportPlan, id: &str) -> Option<usize> {
    plan.nodes.iter().position(|n| n.extras.as_ref().is_some_and(|x| x["d123"]["id"] == id))
}

fn sound_at(guide: &Guide, id: &str) -> Option<usize> {
    guide.sounds.iter().position(|s| s.id == id)
}

/// 這一步怎麼往下走；選項改成去第幾步，`null` 是結束。回傳接下來可能去第幾步。
fn leave_viewer(shown: &Guide, index: usize, out: &mut Value) -> Vec<usize> {
    let leave = shown.leave(index, out.get("mark").is_some());
    out["leave"] = json!(match &leave {
        Leave::Button => return vec![index + 1],
        Leave::Auto => "auto",
        Leave::Mark => "mark",
        Leave::Choices(_) => "choice",
        Leave::End => "end",
    });
    let at = |id: &String| shown.steps.iter().position(|s| s.id == *id);
    let next = match &leave {
        Leave::Choices(list) => list.iter().filter_map(|c| at(c.to.as_ref()?)).collect(),
        Leave::End => Vec::new(),
        _ => vec![index + 1],
    };
    if let Leave::Choices(list) = leave {
        let one = |c: &geom::guide::Choice| json!({ "text": c.text, "text_en": c.text_en, "to": c.to.as_ref().and_then(at) });
        out["choices"] = list.into_iter().map(one).collect();
    }
    next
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
    /// 有人物做事的場景，步驟同時寫進它的 [`AnimExportPlan::acts`]。
    pub fn guide_viewer(&self, scenes: &mut [(&str, &mut AnimExportPlan)]) -> Option<Value> {
        let place = |s: &GuideStep| scenes.iter().position(|(id, _)| *id == s.scene);
        let mut shown = self.guide.clone();
        shown.steps.retain(|s| place(s).is_some());
        shown.drop_unused_sounds();
        let mut next: Vec<Vec<usize>> = Vec::new();
        let step = |(index, s): (usize, &GuideStep)| {
            let at = place(s)?;
            let mut out = self.step_viewer(s, at, &*scenes[at].1);
            next.push(leave_viewer(&shown, index, &mut out));
            for (key, id) in [("voice", &s.voice), ("voice_en", &s.voice_en)] {
                if let Some(at) = id.as_ref().and_then(|id| sound_at(&shown, id)) {
                    out[key] = at.into();
                }
            }
            Some(out)
        };
        let steps: Vec<Value> = shown.steps.iter().enumerate().filter_map(step).collect();
        if steps.is_empty() {
            return None;
        }
        for (id, plan) in scenes.iter_mut() {
            let Some(script) = &mut plan.acts else { continue };
            let one = |(s, next): (&GuideStep, &Vec<usize>)| ScriptStep {
                here: s.scene == *id,
                acts: s.acts.clone(),
                clip: s.clip.clone().filter(|c| script.clips.iter().any(|k| k.id == *c)),
                next: next.clone(),
            };
            script.steps = shown.steps.iter().zip(&next).map(one).collect();
        }
        let mut out = json!({ "lead": LEAD, "steps": steps });
        if !shown.sounds.is_empty() {
            out["sounds"] = shown.sounds.iter().map(|s| &*s.data).collect();
        }
        if let Some(music) = &shown.music {
            // 內建的音樂寫名稱，自選的是第幾個聲音
            let sound = sound_at(&shown, &music.sound).map_or_else(|| json!(music.sound), Value::from);
            out["music"] = json!({ "sound": sound, "volume": music.volume / 100.0 });
        }
        Some(out)
    }

    fn step_viewer(&self, step: &GuideStep, scene: usize, plan: &AnimExportPlan) -> Value {
        let mut out = json!({ "scene": scene, "text": step.text, "secs": self.step_look(step).secs });
        if !step.text_en.is_empty() {
            out["text_en"] = json!(step.text_en);
        }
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
            let object = object_id(t);
            Some(json!({ "node": node_of(plan, &object)?, "object": object, "name": name }))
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
