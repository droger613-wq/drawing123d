//! 標記（分類，可以整類開關顯示）與鎖定。

use crate::{Doc, SceneNode, Storeys, new_id};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub hidden: bool,
}

/// 物件的標記與鎖定。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// 所屬標記的 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// 鎖住的物件不能移動、修改或刪除。
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub locked: bool,
    /// 所屬樓層的 id，只有最上層物件會有（見 storey.rs）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey: Option<String>,
    /// 標記或樓層目前關著；由 `Doc::refresh_tags` 算出來，不存檔。
    #[serde(skip)]
    pub(crate) off: bool,
}

impl Mark {
    pub(crate) fn is_empty(&self) -> bool {
        self.tag.is_none() && !self.locked && self.storey.is_none()
    }
}

const NAME_LEN: usize = 60;

fn each_mut(nodes: &mut [SceneNode], f: &mut dyn FnMut(&mut SceneNode)) {
    for n in nodes {
        f(n);
        if let SceneNode::Group(g) = n {
            each_mut(&mut g.children, f);
        }
    }
}

fn any(nodes: &[SceneNode], f: &dyn Fn(&SceneNode) -> bool) -> bool {
    nodes.iter().any(|n| f(n) || matches!(n, SceneNode::Group(g) if any(&g.children, f)))
}

impl Doc {
    /// 標記與樓層的開關套到每個物件上；清單或物件的歸屬改變後要呼叫。
    pub(crate) fn refresh_tags(&mut self) {
        let off: HashSet<String> = self.tags.iter().filter(|t| t.hidden).map(|t| t.id.clone()).collect();
        let apply = |nodes: &[SceneNode], storeys: &Storeys| -> Option<Vec<SceneNode>> {
            let closed = storeys.off();
            let now = |m: &Mark| {
                m.tag.as_ref().is_some_and(|t| off.contains(t)) || m.storey.as_deref().is_some_and(|s| closed.contains(s))
            };
            any(nodes, &|n| now(n.mark()) != n.mark().off).then(|| {
                let mut out = nodes.to_vec();
                each_mut(&mut out, &mut |n| n.mark_mut().off = now(n.mark()));
                out
            })
        };
        if let Some(nodes) = apply(&self.nodes, &self.storeys) {
            self.nodes = nodes;
        }
        for c in self.scenes.parked_mut() {
            // 沒有要改的場景不複製內容（復原紀錄共用同一份）
            if let Some(nodes) = apply(&c.nodes, &c.storeys) {
                Arc::make_mut(c).nodes = nodes;
            }
        }
    }

    /// 改每個場景裡符合條件的物件；沒有要改的場景不複製內容（復原紀錄共用同一份）。
    fn update_marks(&mut self, wanted: &dyn Fn(&SceneNode) -> bool, change: &dyn Fn(&mut Mark)) {
        let mut set = |n: &mut SceneNode| {
            if wanted(n) {
                change(n.mark_mut());
            }
        };
        each_mut(&mut self.nodes, &mut set);
        for c in self.scenes.parked_mut().filter(|c| any(&c.nodes, wanted)) {
            each_mut(&mut Arc::make_mut(c).nodes, &mut set);
        }
    }

    /// 有標記清單，或有物件鎖著。
    pub(crate) fn has_marks(&self) -> bool {
        !self.tags.is_empty() || self.scene_nodes().any(|nodes| any(nodes, &|n| !n.mark().is_empty()))
    }

    fn tag_name(&self, name: &str, own: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_LEN {
            return Err("標記的名稱不能空白，最多 60 字".into());
        }
        if self.tags.iter().any(|t| t.name == name && Some(t.id.as_str()) != own) {
            return Err("已經有同名的標記".into());
        }
        Ok(name.to_owned())
    }

    fn tag_mut(&mut self, id: &str) -> Result<&mut Tag, String> {
        self.tags.iter_mut().find(|t| t.id == id).ok_or_else(|| "找不到這個標記".to_owned())
    }

    pub fn add_tag(&mut self, name: &str) -> Result<String, String> {
        let name = self.tag_name(name, None)?;
        let id = new_id("tag");
        self.tags.push(Tag { id: id.clone(), name, hidden: false });
        Ok(id)
    }

    /// 匯入用：同名的標記就用它，沒有才新增，開關照來源。名稱太長會截短；沒有名稱回 `None`。
    pub fn import_tag(&mut self, name: &str, hidden: bool) -> Option<String> {
        let name: String = name.trim().chars().take(NAME_LEN).collect();
        if let Some(t) = self.tags.iter().find(|t| t.name == name) {
            return Some(t.id.clone());
        }
        let id = self.add_tag(&name).ok()?;
        self.set_tag_hidden(&id, hidden).ok()?;
        Some(id)
    }

    pub fn rename_tag(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = self.tag_name(name, Some(id))?;
        self.tag_mut(id)?.name = name;
        Ok(())
    }

    /// 刪掉標記；原本屬於它的物件變成沒有標記，不會跟著刪。
    pub fn delete_tag(&mut self, id: &str) -> Result<(), String> {
        self.tag_mut(id)?;
        self.tags.retain(|t| t.id != id);
        self.update_marks(&|n| n.mark().tag.as_deref() == Some(id), &|m| m.tag = None);
        self.refresh_tags();
        Ok(())
    }

    pub fn set_tag_hidden(&mut self, id: &str, hidden: bool) -> Result<(), String> {
        self.tag_mut(id)?.hidden = hidden;
        self.refresh_tags();
        Ok(())
    }

    /// 物件歸到一個標記；`None` 是拿掉標記。
    pub fn assign_tag(&mut self, ids: &[String], tag: Option<&str>) -> Result<(), String> {
        if let Some(t) = tag {
            self.tag_mut(t)?;
        }
        for id in ids {
            self.find_mut(id).ok_or("找不到目標物體")?.mark_mut().tag = tag.map(str::to_owned);
        }
        self.refresh_tags();
        Ok(())
    }

    pub fn set_locked(&mut self, ids: &[String], locked: bool) -> Result<(), String> {
        for id in ids {
            self.find_mut(id).ok_or("找不到目標物體")?.mark_mut().locked = locked;
        }
        Ok(())
    }

    /// 物件自己或外層的群組鎖著。
    pub fn is_locked(&self, id: &str) -> bool {
        fn walk(nodes: &[SceneNode], id: &str, above: bool) -> Option<bool> {
            nodes.iter().find_map(|n| {
                let locked = above || n.mark().locked;
                if n.id() == id {
                    return Some(locked);
                }
                if let SceneNode::Group(g) = n { walk(&g.children, id, locked) } else { None }
            })
        }
        walk(&self.nodes, id, false).unwrap_or(false)
    }

    /// 鎖住的物件現在的樣子（最外層鎖住的那一個，含裡面的全部）。
    pub fn locked_nodes(&self) -> Vec<LockedNode> {
        fn walk(doc: &Doc, nodes: &[SceneNode], out: &mut Vec<LockedNode>) {
            for n in nodes {
                if n.mark().locked {
                    out.push(LockedNode { id: n.id().to_owned(), node: bare(n), world: doc.world_of(n.id()) });
                } else if let SceneNode::Group(g) = n {
                    walk(doc, &g.children, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, &self.nodes, &mut out);
        out
    }
}

/// 給指令檢查用：改動前後要一樣。
pub struct LockedNode {
    id: String,
    node: SceneNode,
    world: Option<glam::DMat4>,
}

impl LockedNode {
    pub fn name(&self) -> &str {
        self.node.name()
    }

    /// 這個物件在 `doc` 裡還是一樣；顯示、標記、鎖定與所在群組可以變。
    pub fn same_in(&self, doc: &Doc) -> bool {
        let placed = match (self.world, doc.world_of(&self.id)) {
            (Some(a), Some(b)) => a.abs_diff_eq(b, 1e-6),
            (a, b) => a.is_none() && b.is_none(),
        };
        placed && doc.find(&self.id).is_some_and(|n| bare(n) == self.node)
    }
}

/// 拿掉可以自由改的部分再比較；位置另外用世界座標比。
fn bare(n: &SceneNode) -> SceneNode {
    let mut out = [n.clone()];
    each_mut(&mut out, &mut |n| {
        n.set_hidden(false);
        *n.mark_mut() = Mark::default();
    });
    let [mut out] = out;
    *out.transform_mut() = Default::default();
    out
}

#[cfg(test)]
#[path = "mark_tests.rs"]
mod tests;
