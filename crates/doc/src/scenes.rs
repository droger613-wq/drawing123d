//! 一個檔案放多個場景。
//!
//! 正在編輯的場景仍是 `Doc` 本身的欄位（物件、標註、動畫、物理、互動），
//! 其他場景收在這裡；切換時兩邊對調。零件庫、孔規格、自訂材質與顯示單位
//! 整份檔案共用，所以引用計數與「一改全變」的操作要連收起來的場景一起處理。

use crate::annot::Annotation;
use crate::{DocData, Doc, ExplodeOverride, HoleFeature, SceneNode, is_zero, new_id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

mod links;
pub use links::ModelFrames;
pub(crate) use links::Links;

/// 還沒加過第二個場景時，唯一那個場景的 id。
pub const MAIN_SCENE: &str = "main";
/// 沒取過名字的場景顯示的名稱。
pub const DEFAULT_SCENE_NAME: &str = "場景 1";

/// 一個場景自己的內容。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneContent {
    pub nodes: Vec<SceneNode>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "is_zero")]
    pub explode_percent: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub explode_ids: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub explode_overrides: BTreeMap<String, ExplodeOverride>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub anim_clips: Vec<geom::anim::AnimClip>,
    #[serde(skip_serializing_if = "geom::physics::PhysicsSetup::is_empty")]
    pub physics: geom::physics::PhysicsSetup,
    #[serde(skip_serializing_if = "geom::interact::InteractSetup::is_empty")]
    pub interact: geom::interact::InteractSetup,
    /// 和其他場景共用模型的物件（物件 id → 共用編號），見 links.rs。
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub links: Links,
    /// 這個場景的樓層（見 storey.rs）。
    #[serde(skip_serializing_if = "crate::Storeys::is_empty")]
    pub storeys: crate::Storeys,
    /// 這個場景存檔的剖面（見 section_view.rs）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<crate::SectionView>,
    /// 這個場景的圖紙（見 sheet.rs）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<crate::Sheet>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneSlot {
    pub id: String,
    /// 空白表示還沒取名，見 `label`。
    #[serde(default)]
    pub name: String,
    /// 正在編輯的場景是 `None`：它的內容在文件本身。
    /// 用 `Arc` 是為了讓每一步復原紀錄共用沒動過的場景，不會隨場景數變大。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<Arc<SceneContent>>,
}

impl SceneSlot {
    pub fn label(&self) -> &str {
        if self.name.is_empty() { DEFAULT_SCENE_NAME } else { &self.name }
    }
}

/// 全部場景的清單。預設（一個沒取名的場景）不寫進檔案，舊版照樣能開。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneSet {
    active: String,
    /// 開場場景；省略時是清單的第一個。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    list: Vec<SceneSlot>,
}

impl Default for SceneSet {
    fn default() -> Self {
        let main = SceneSlot { id: MAIN_SCENE.into(), name: String::new(), content: None };
        Self { active: MAIN_SCENE.into(), start: None, list: vec![main] }
    }
}

impl SceneSet {
    pub fn list(&self) -> &[SceneSlot] {
        &self.list
    }

    /// 正在編輯的場景。
    pub fn active(&self) -> &str {
        &self.active
    }

    /// 開場場景。
    pub fn start(&self) -> &str {
        self.start.as_deref().unwrap_or(&self.list[0].id)
    }

    pub fn get(&self, id: &str) -> Option<&SceneSlot> {
        self.list.iter().find(|s| s.id == id)
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.list.iter().position(|s| s.id == id).ok_or_else(|| "找不到這個場景".into())
    }

    /// 只有一個沒取名的場景，和加入多場景之前的檔案一樣。
    pub(crate) fn is_plain(&self) -> bool {
        self.list.len() == 1 && self.list[0].name.is_empty()
    }

    /// 沒在編輯的場景。
    pub(crate) fn parked(&self) -> impl Iterator<Item = &SceneContent> {
        self.list.iter().filter_map(|s| s.content.as_deref())
    }

    /// 沒在編輯的場景，要改內容時用。
    pub(crate) fn parked_mut(&mut self) -> impl Iterator<Item = &mut Arc<SceneContent>> {
        self.list.iter_mut().filter_map(|s| s.content.as_mut())
    }

    /// 檔案裡的清單合不合理：id 不重複、只有正在編輯的場景沒有自己的內容。
    pub(crate) fn check(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        let slots = self.list.iter().all(|s| {
            !s.id.is_empty() && seen.insert(s.id.as_str()) && s.content.is_none() == (s.id == self.active)
        });
        if !slots || !seen.contains(self.active.as_str()) {
            return Err("檔案裡的場景清單不正確".into());
        }
        self.parked().try_for_each(|c| {
            check_interact(&c.interact)
                .and_then(|()| c.storeys.check())
                .and_then(|()| crate::section_view::check_sections(&c.sections))
                .and_then(|()| crate::sheet::check_sheets(&c.sheets, &c.sections, &c.storeys))
        })
    }

    /// 開場場景不在了就回到預設。
    pub(crate) fn repaired(mut self) -> Self {
        self.start = self.start.take().filter(|id| self.get(id).is_some());
        self
    }

    fn check_name(&self, name: &str, except: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("場景名稱不可空白".into());
        }
        if self.list.iter().any(|s| Some(s.id.as_str()) != except && s.label() == name) {
            return Err("已經有同名的場景".into());
        }
        Ok(name.to_owned())
    }
}

/// 唯讀看一個場景的內容，不管它是不是正在編輯。
#[derive(Clone, Copy)]
pub struct SceneView<'a> {
    pub id: &'a str,
    pub nodes: &'a [SceneNode],
    pub annotations: &'a [Annotation],
    pub anim_clips: &'a [geom::anim::AnimClip],
    pub interact: &'a geom::interact::InteractSetup,
}

/// 讀檔時的互動資料檢查，正在編輯與收起來的場景共用。
pub(crate) fn check_interact(setup: &geom::interact::InteractSetup) -> Result<(), String> {
    setup.nodes.iter().filter_map(|n| n.track.as_ref()).try_for_each(geom::interact::Track::validate)?;
    setup.places.validate()?;
    setup.camera.validate()
}

fn any_node(nodes: &[SceneNode], test: &dyn Fn(&SceneNode) -> bool) -> bool {
    nodes.iter().any(|n| test(n) || matches!(n, SceneNode::Group(g) if any_node(&g.children, test)))
}

/// 節點（含組裝裡的零件）是不是用到這個零件。
pub(crate) fn uses_part(n: &SceneNode, part_id: &str) -> bool {
    match n {
        SceneNode::Instance(i) => i.part_id == part_id,
        SceneNode::Assembly(a) => a.instances.iter().any(|i| i.part_id.as_deref() == Some(part_id)),
        _ => false,
    }
}

/// 節點（含組裝裡的零件）有沒有符合條件的螺孔。
pub(crate) fn has_hole(n: &SceneNode, test: impl Fn(&HoleFeature) -> bool) -> bool {
    match n {
        SceneNode::Solid(s) => s.holes.iter().any(test),
        SceneNode::Instance(i) => i.holes.iter().any(test),
        SceneNode::Assembly(a) => a.instances.iter().flat_map(|i| &i.holes).any(test),
        _ => false,
    }
}

impl Doc {
    pub fn scenes(&self) -> &SceneSet {
        &self.scenes
    }

    /// 每個場景的節點，正在編輯的場景在最前面。
    pub(crate) fn scene_nodes(&self) -> impl Iterator<Item = &[SceneNode]> {
        std::iter::once(self.nodes.as_slice()).chain(self.scenes.parked().map(|c| c.nodes.as_slice()))
    }

    /// 每個場景的內容，依清單順序。
    pub fn scene_views(&self) -> impl Iterator<Item = SceneView<'_>> {
        self.scenes.list.iter().map(|s| match &s.content {
            Some(c) => SceneView {
                id: &s.id,
                nodes: &c.nodes,
                annotations: &c.annotations,
                anim_clips: &c.anim_clips,
                interact: &c.interact,
            },
            None => SceneView {
                id: &s.id,
                nodes: &self.nodes,
                annotations: &self.annotations,
                anim_clips: &self.anim_clips,
                interact: &self.interact,
            },
        })
    }

    /// 改收起來的場景；只動 `needs` 找得到目標的場景，其他場景繼續和復原紀錄共用。
    pub(crate) fn edit_parked_nodes(
        &mut self,
        needs: &dyn Fn(&SceneNode) -> bool,
        mut edit: impl FnMut(&mut [SceneNode]),
    ) {
        for content in self.scenes.list.iter_mut().filter_map(|s| s.content.as_mut()) {
            if any_node(&content.nodes, needs) {
                edit(&mut Arc::make_mut(content).nodes);
            }
        }
    }

    fn scene_content(&self) -> SceneContent {
        SceneContent {
            nodes: self.nodes.clone(),
            annotations: self.annotations.clone(),
            explode_percent: self.explode_percent,
            explode_ids: self.explode_ids.clone(),
            explode_overrides: self.explode_overrides.clone(),
            anim_clips: self.anim_clips.clone(),
            physics: self.physics.clone(),
            interact: self.interact.clone(),
            links: self.links.clone(),
            storeys: self.storeys.clone(),
            sections: self.sections.clone(),
            sheets: self.sheets.clone(),
        }
    }

    /// 把 `next`（已在清單裡、有自己的內容）換成正在編輯的場景。
    /// `keep` 為假時丟掉原本場景的內容（刪除場景用）。
    fn show_scene(&mut self, next: usize, keep: bool) {
        let old = keep.then(|| Arc::new(self.scene_content()));
        let mut scenes = self.scenes.clone();
        let c = scenes.list[next].content.take().map(Arc::unwrap_or_clone).unwrap_or_default();
        let active = std::mem::replace(&mut scenes.active, scenes.list[next].id.clone());
        match scenes.index(&active) {
            Ok(i) if keep => scenes.list[i].content = old,
            Ok(i) => drop(scenes.list.remove(i)),
            Err(_) => {}
        }
        let shared = DocData {
            nodes: c.nodes,
            annotations: c.annotations,
            explode_percent: c.explode_percent,
            explode_ids: c.explode_ids,
            explode_overrides: c.explode_overrides,
            anim_clips: c.anim_clips,
            physics: c.physics,
            interact: c.interact,
            links: c.links,
            storeys: c.storeys,
            sections: c.sections,
            sheets: c.sheets,
            part_library: std::mem::take(&mut self.part_library),
            hole_specs: std::mem::take(&mut self.hole_specs),
            tags: std::mem::take(&mut self.tags),
            display_unit: self.display_unit,
            custom_materials: std::mem::take(&mut self.custom_materials),
            textures: std::mem::take(&mut self.textures),
            guide: std::mem::take(&mut self.guide),
            rigs: std::mem::take(&mut self.rigs),
            scenes,
        };
        self.load_data(shared);
    }

    /// 切換正在編輯的場景；已經在那個場景時回傳 `false`。
    pub fn switch_scene(&mut self, id: &str) -> Result<bool, String> {
        let next = self.scenes.index(id)?;
        if self.scenes.active == id {
            return Ok(false);
        }
        self.show_scene(next, true);
        Ok(true)
    }

    /// 新增場景並切過去，排在來源（或目前場景）後面。`copy_of` 有值時複製那個場景的內容，
    /// 物件 id 維持一樣，動畫、互動與積木的引用才不會斷；`share` 為真時兩邊共用模型。
    /// `name` 省略時自動編號。
    pub fn add_scene(&mut self, name: Option<&str>, copy_of: Option<&str>, share: bool) -> Result<String, String> {
        let from = self.scenes.index(copy_of.unwrap_or(&self.scenes.active))?;
        let name = match name {
            Some(n) => self.scenes.check_name(n, None)?,
            None => (self.scenes.list.len() + 1..)
                .map(|n| format!("場景 {n}"))
                .find(|n| self.scenes.check_name(n, None).is_ok())
                .unwrap_or_default(),
        };
        let content = match copy_of {
            None => Arc::default(),
            Some(_) => self.copied_content(from, share),
        };
        let id = new_id("scene");
        self.scenes.list.insert(from + 1, SceneSlot { id: id.clone(), name, content: Some(content) });
        self.show_scene(from + 1, true);
        Ok(id)
    }

    /// 刪除場景；刪的是正在編輯的場景時切到隔壁。至少留一個。
    pub fn delete_scene(&mut self, id: &str) -> Result<(), String> {
        let i = self.scenes.index(id)?;
        if self.scenes.list.len() < 2 {
            return Err("至少要留一個場景".into());
        }
        if self.scenes.active == id {
            self.show_scene(if i == 0 { 1 } else { i - 1 }, false);
        } else {
            self.scenes.list.remove(i);
        }
        self.scenes = std::mem::take(&mut self.scenes).repaired();
        Ok(())
    }

    /// 回傳有沒有改變。
    pub fn rename_scene(&mut self, id: &str, name: &str) -> Result<bool, String> {
        let i = self.scenes.index(id)?;
        let name = self.scenes.check_name(name, Some(id))?;
        let changed = self.scenes.list[i].label() != name;
        if changed {
            self.scenes.list[i].name = name;
        }
        Ok(changed)
    }

    /// 移到清單的第 `to` 個位置（0 起算，超過就放最後）；回傳有沒有改變。
    pub fn move_scene(&mut self, id: &str, to: usize) -> Result<bool, String> {
        let from = self.scenes.index(id)?;
        let to = to.min(self.scenes.list.len() - 1);
        if from == to {
            return Ok(false);
        }
        let slot = self.scenes.list.remove(from);
        self.scenes.list.insert(to, slot);
        Ok(true)
    }

    /// 設定開場場景；回傳有沒有改變。
    pub fn set_start_scene(&mut self, id: &str) -> Result<bool, String> {
        self.scenes.index(id)?;
        let changed = self.scenes.start() != id;
        if changed {
            self.scenes.start = Some(id.to_owned());
        }
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "scenes_tests.rs"]
mod tests;
