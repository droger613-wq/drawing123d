//! 人物：掛著骨架的群組。骨架和動作整份檔案共用，同一個人物放幾份、放在哪些場景都是同一套。

mod act;
mod build;
mod script;

pub use build::FigurePlan;

use crate::scenes::SceneView;
use crate::{Doc, GroupNode, SceneNode, new_id};
use geom::Transform;
use geom::figure::Rig;
use std::collections::HashSet;
use std::sync::Arc;

/// 目前場景裡的一個人物。
#[derive(Clone, Copy)]
pub struct Figure<'a> {
    pub node: &'a GroupNode,
    pub rig: &'a Rig,
}

fn each_figure<'a>(nodes: &'a [SceneNode], f: &mut impl FnMut(&'a GroupNode, &'a str)) {
    for n in nodes {
        if let SceneNode::Group(g) = n {
            if let Some(rig) = &g.rig {
                f(g, rig);
            }
            each_figure(&g.children, f);
        }
    }
}

/// 骨架清單合不合理：編號不重複、每套都正確。
pub(crate) fn check_rigs(rigs: &[Arc<Rig>]) -> Result<(), String> {
    let mut seen = HashSet::new();
    if !rigs.iter().all(|r| !r.id.is_empty() && seen.insert(&r.id)) {
        return Err("人物的骨架資料不正確".into());
    }
    rigs.iter().try_for_each(|r| r.validate())
}

impl Doc {
    pub fn rig(&self, id: &str) -> Option<&Rig> {
        self.rigs.iter().find(|r| r.id == id).map(|r| &**r)
    }

    /// 目前場景裡的人物，包含群組裡面的。
    pub fn figures(&self) -> Vec<Figure<'_>> {
        self.figures_of(&self.nodes)
    }

    /// 某個場景裡的人物。
    pub fn figures_in<'a>(&'a self, view: &SceneView<'a>) -> Vec<Figure<'a>> {
        self.figures_of(view.nodes)
    }

    /// 有動作可以播放的人物。
    pub fn has_motions(&self) -> bool {
        self.figures().iter().any(|f| !f.rig.motions.is_empty())
    }

    fn figures_of<'a>(&'a self, nodes: &'a [SceneNode]) -> Vec<Figure<'a>> {
        let mut out = Vec::new();
        each_figure(nodes, &mut |node, id| out.extend(self.rig(id).map(|rig| Figure { node, rig })));
        out
    }

    /// 還有人物在用的骨架，不管在哪個場景；存檔只留這些。
    pub(crate) fn used_rigs(&self) -> Vec<Arc<Rig>> {
        let mut used = HashSet::new();
        for nodes in self.scene_nodes() {
            each_figure(nodes, &mut |_, id| {
                used.insert(id);
            });
        }
        self.rigs.iter().filter(|r| used.contains(r.id.as_str())).cloned().collect()
    }

    /// 把最上層的 `ids` 收成一個人物，擺在原來的位置；回傳群組 id。
    /// 已經有一模一樣的骨架（同一個檔案匯入兩次）就共用。
    pub fn add_figure(&mut self, ids: &[String], mut rig: Rig) -> Result<String, String> {
        rig.validate()?;
        let id = self.gather(ids, &rig.name)?;
        let same = |r: &&Arc<Rig>| r.name == rig.name && r.bones == rig.bones && r.motions == rig.motions;
        let known = self.rigs.iter().find(same).map(|r| r.id.clone());
        let rig = known.unwrap_or_else(|| {
            rig.id = new_id("rig");
            let id = rig.id.clone();
            self.rigs.push(Arc::new(rig));
            id
        });
        if let Some(SceneNode::Group(g)) = self.find_mut(&id) {
            g.rig = Some(rig);
        }
        Ok(id)
    }

    /// 最上層的 `ids` 收進一個新群組，擺在原來的位置。
    fn gather(&mut self, ids: &[String], name: &str) -> Result<String, String> {
        let (children, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.nodes).into_iter().partition(|n| ids.iter().any(|id| id == n.id()));
        self.nodes = rest;
        if children.is_empty() {
            return Err("人物要有至少一個物件".into());
        }
        let (id, name) = (new_id("g"), self.free_name(name));
        let t = Transform::default();
        self.nodes.push(SceneNode::Group(GroupNode { opening: None, mark: Default::default(), id: id.clone(), name, auto: None, t, children, hidden: false, rig: None, props: Vec::new() }));
        Ok(id)
    }

    /// 換掉同一個 id 的骨架與動作；回傳有沒有改變。
    pub fn set_rig(&mut self, rig: Rig) -> Result<bool, String> {
        rig.validate()?;
        let Some(slot) = self.rigs.iter_mut().find(|r| r.id == rig.id) else {
            return Err("找不到這個人物的骨架".into());
        };
        let changed = **slot != rig;
        if changed {
            *slot = Arc::new(rig);
        }
        Ok(changed)
    }

    /// 最上層還沒有人用的名稱；重複就加編號。
    fn free_name(&self, name: &str) -> String {
        let taken = |n: &str| self.nodes.iter().any(|x| x.name() == n);
        let numbered = (2..).map(|i| format!("{name} {i}"));
        std::iter::once(name.to_owned()).chain(numbered).find(|n| !taken(n)).unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
