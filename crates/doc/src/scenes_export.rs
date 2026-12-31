//! 全部場景一次匯出：每個場景各自規劃，再加上入口在哪裡、從哪個物件進來。

use crate::Doc;
use crate::anim_export::{AnimExportPlan, Interactive};
use geom::anim::bake::BakeOpts;
use geom::anim::timing::merge_clips_sequential;
use geom::interact::{Entry, object_id};
use serde_json::{Value, json};

/// 要放進哪些內容，每個場景都照同樣的選擇。
#[derive(Clone, Copy, Debug)]
pub struct ScenesChoice<'a> {
    /// 全部動畫段落。
    pub clips: bool,
    /// 有值時把每個場景的段落接成一段，用這個名稱。
    pub sequence: Option<&'a str>,
    pub content: Interactive,
    /// 還沒取名的場景叫什麼。
    pub unnamed: &'a str,
}

/// 一個場景的規劃。
#[derive(Clone)]
pub struct ScenePlan {
    pub id: String,
    pub name: String,
    pub plan: AnimExportPlan,
    /// 入口：`{ id, at, turn, node }`，`node` 是從這裡出現的物件在模型檔的節點編號。
    pub entries: Vec<Value>,
    /// 切到這個場景的文件，補物理資料時要用。
    pub doc: Doc,
}

#[derive(Clone)]
pub struct ScenesPlan {
    /// 依場景清單的順序。
    pub scenes: Vec<ScenePlan>,
    /// 開場場景是第幾個。
    pub start: usize,
    /// 沒有實體、沒放進檔案的場景名稱。
    pub empty: Vec<String>,
    /// 解說步驟；沒要求或沒有步驟時為 `None`。
    pub guide: Option<Value>,
    /// 要放進的內容。
    pub content: Interactive,
}

fn entry(e: &Entry, plan: &AnimExportPlan) -> Value {
    let node = e.object.as_ref().and_then(|t| {
        let id = object_id(t);
        plan.nodes.iter().position(|n| n.extras.as_ref().is_some_and(|x| x["d123"]["id"] == id.as_str()))
    });
    json!({ "id": e.id, "at": e.at, "turn": e.turn, "node": node })
}

impl Doc {
    /// 每個場景切過去的樣子，依清單順序。
    pub fn scene_docs(&self) -> impl Iterator<Item = Doc> + '_ {
        self.scenes().list().iter().map(|slot| {
            let mut doc = self.clone();
            // 編號來自自己的清單，一定找得到
            let _ = doc.switch_scene(&slot.id);
            doc
        })
    }

    /// 全部場景的匯出規劃；一個有實體的場景都沒有時回錯誤。
    pub fn scenes_export_plan(&self, choice: ScenesChoice<'_>, opts: &BakeOpts) -> Result<ScenesPlan, String> {
        let mut out = ScenesPlan { scenes: Vec::new(), start: 0, empty: Vec::new(), guide: None, content: choice.content };
        for (slot, doc) in self.scenes().list().iter().zip(self.scene_docs()) {
            if choice.content.guide && self.guide_skips(&slot.id, choice.clips, choice.content) {
                continue;
            }
            let name = if slot.name.is_empty() { choice.unnamed } else { &slot.name }.to_owned();
            let plan = match doc.scene_plan(choice, opts) {
                Ok(plan) => plan,
                // 空的，或只有作圖線
                Err(e) if e.starts_with("沒有可以輸出的實體") => {
                    out.empty.push(name);
                    continue;
                }
                Err(e) => return Err(e),
            };
            if slot.id == self.scenes().start() {
                out.start = out.scenes.len();
            }
            let entries = doc.interact.places.entries.iter().map(|e| entry(e, &plan)).collect();
            out.scenes.push(ScenePlan { id: slot.id.clone(), name, plan, entries, doc });
        }
        if out.scenes.is_empty() {
            return Err("沒有可以輸出的實體".into());
        }
        if choice.content.guide {
            let mut list: Vec<_> = out.scenes.iter_mut().map(|s| (s.id.as_str(), &mut s.plan)).collect();
            out.guide = self.guide_viewer(&mut list);
        }
        Ok(out)
    }

    /// 只有目前場景的規劃；`guide` 是 [`Doc::guide_viewer`] 的結果，`unnamed` 是場景還沒取名時叫什麼。
    pub fn one_scene_plan(&self, plan: AnimExportPlan, content: Interactive, guide: Option<Value>, unnamed: &str) -> ScenesPlan {
        let id = self.scenes().active();
        let name = self.scenes().list().iter().find(|s| s.id == id).map_or("", |s| &s.name);
        let scene = ScenePlan {
            id: id.to_owned(),
            name: if name.is_empty() { unnamed } else { name }.to_owned(),
            entries: self.interact.places.entries.iter().map(|e| entry(e, &plan)).collect(),
            plan,
            doc: self.clone(),
        };
        ScenesPlan { scenes: vec![scene], start: 0, empty: Vec::new(), guide, content }
    }

    /// 這個場景照選擇放進全部段落的規劃。
    fn scene_plan(&self, choice: ScenesChoice<'_>, opts: &BakeOpts) -> Result<AnimExportPlan, String> {
        let physics = choice.content.physics && self.physics_moves();
        let content = Interactive { physics, ..choice.content };
        if !choice.clips {
            return self.scene_export_plan(&[], &|_, _| true, opts, content);
        }
        let Some(name) = choice.sequence else {
            let ids: Vec<String> = self.anim_clips.iter().map(|c| c.id.clone()).collect();
            return self.scene_export_plan(&ids, &|_, _| true, opts, content);
        };
        let mut doc = self.clone();
        let merged = merge_clips_sequential(&self.anim_clips, "sequence", name);
        let ids: Vec<String> = merged.iter().map(|c| c.id.clone()).collect();
        doc.anim_clips.extend(merged);
        doc.scene_export_plan(&ids, &|_, _| true, opts, content)
    }
}

#[cfg(test)]
#[path = "scenes_export_tests.rs"]
mod tests;
