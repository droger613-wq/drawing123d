//! 幫選取的物件裝上人形骨架，或重新調整裝好的骨架。

use crate::{Doc, SceneNode, SolidNode, new_id, t_to_mat};
use geom::figure::{Body, Rig, Role, Skin, bind_mesh, bind_to, bind_whole};
use geom::{Geom, Vec3, decode_mesh_b64};
use glam::DMat4;
use std::collections::HashMap;
use std::sync::Arc;

/// 要裝在誰身上、關節在哪裡。
#[derive(Clone, Debug)]
pub struct FigurePlan {
    /// 最上層的物件：一個群組，或要收成一個人物的幾個物件。
    pub ids: Vec<String>,
    /// 新人物的名稱；已經是群組時不改名。
    pub name: String,
    /// 群組座標；還不是群組時是世界座標。
    pub body: Body,
    /// 每個實體的中心，座標同上；CAD 實體用它找最近的骨頭。
    pub centers: HashMap<String, Vec3>,
    /// 指定整個跟著哪根骨頭的實體；其他的自動判斷。
    pub fixed: HashMap<String, Role>,
}

fn each_solid<'a>(nodes: &'a [SceneNode], up: DMat4, f: &mut impl FnMut(&'a SolidNode, DMat4)) {
    for n in nodes {
        match n {
            SceneNode::Solid(s) => f(s, up * t_to_mat(&s.t)),
            SceneNode::Group(g) => each_solid(&g.children, up * t_to_mat(&g.t), f),
            _ => {}
        }
    }
}

fn has_figure(nodes: &[SceneNode]) -> bool {
    nodes.iter().any(|n| matches!(n, SceneNode::Group(g) if g.rig.is_some() || has_figure(&g.children)))
}

impl FigurePlan {
    fn skin(&self, solid: &SolidNode, place: DMat4) -> Result<Skin, String> {
        if let Some(role) = self.fixed.get(&solid.id) {
            return Ok(bind_to(&self.body, *role));
        }
        if let Geom::Mesh { data, hash, .. } = &solid.geom {
            return Ok(bind_mesh(&self.body, &decode_mesh_b64(data)?, hash, place));
        }
        let origin = place.w_axis.truncate().to_array();
        Ok(bind_whole(&self.body, self.centers.get(&solid.id).copied().unwrap_or(origin)))
    }
}

impl Doc {
    /// 人物裡的實體，以及它的座標換到人物座標的矩陣。
    pub fn figure_solids(&self, id: &str) -> Vec<(&SolidNode, DMat4)> {
        let mut out = Vec::new();
        if let Some(SceneNode::Group(g)) = self.find(id) {
            each_solid(&g.children, DMat4::IDENTITY, &mut |s, place| out.push((s, place)));
        }
        out
    }

    /// 裝上骨架；已經裝過的換成新的關節位置，動作留著。回傳人物的群組 id。
    pub fn build_figure(&mut self, plan: &FigurePlan) -> Result<String, String> {
        let nodes: Vec<&SceneNode> = self.nodes.iter().filter(|n| plan.ids.iter().any(|id| id == n.id())).collect();
        let group = match nodes[..] {
            [SceneNode::Group(g)] => Some(g),
            _ => None,
        };
        let old = group.and_then(|g| g.rig.as_deref()).and_then(|id| self.rig(id)).cloned();
        if old.as_ref().is_some_and(|r| Body::of(r).is_none()) {
            return Err("這個人物已經有自己的骨架".into());
        }
        let inside = |n: &&SceneNode| has_figure(std::slice::from_ref(*n));
        if group.map_or_else(|| nodes.iter().any(inside), |g| has_figure(&g.children)) {
            return Err("選取的物件裡面已經有人物".into());
        }
        let mut skins = HashMap::new();
        let mut failed = None;
        let mut bind = |s: &SolidNode, place: DMat4| match plan.skin(s, place) {
            Ok(skin) => drop(skins.insert(s.id.clone(), skin)),
            Err(e) => failed = Some(e),
        };
        match group {
            Some(g) => each_solid(&g.children, DMat4::IDENTITY, &mut bind),
            None => nodes.iter().for_each(|n| each_solid(std::slice::from_ref(*n), DMat4::IDENTITY, &mut bind)),
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if skins.is_empty() {
            return Err("人物要有至少一個物件".into());
        }
        let known = group.map(|g| (g.id.clone(), g.name.clone()));
        let name = known.as_ref().map_or(plan.name.as_str(), |(_, name)| name.as_str());
        let mut rig = plan.body.rig(name.to_owned());
        rig.validate()?;
        if let Some(old) = old {
            rig = Rig { id: old.id.clone(), name: old.name.clone(), bones: rig.bones, motions: old.motions.clone() };
            rig.refit(&old);
        }
        let id = match known {
            Some((id, _)) => id,
            None => self.gather(&plan.ids, &plan.name)?,
        };
        let rig = self.own_rig(rig);
        self.wear(&id, &rig, skins);
        Ok(id)
    }

    /// 放進骨架清單，回傳編號；別的人物也在用同一套時另外放一份。
    fn own_rig(&mut self, mut rig: Rig) -> String {
        let shared = self.scene_nodes().map(|nodes| {
            let mut n = 0;
            super::each_figure(nodes, &mut |_, id| n += usize::from(id == rig.id));
            n
        });
        let shared = shared.sum::<usize>() > 1;
        match self.rigs.iter_mut().find(|r| r.id == rig.id).filter(|_| !shared) {
            Some(slot) => *slot = Arc::new(rig.clone()),
            None => {
                rig.id = new_id("rig");
                self.rigs.push(Arc::new(rig.clone()));
            }
        }
        rig.id
    }

    fn wear(&mut self, id: &str, rig: &str, skins: HashMap<String, Skin>) {
        if let Some(SceneNode::Group(g)) = self.find_mut(id) {
            g.rig = Some(rig.to_owned());
        }
        for (solid, skin) in skins {
            if let Some(SceneNode::Solid(s)) = self.find_mut(&solid) {
                s.skin = Some(skin);
            }
        }
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
