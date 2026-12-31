//! 匯出解說時，把會做事的人物連同骨架放進模型檔。

use super::act::group_in;
use crate::Doc;
use geom::anim::{AnimScene, AnimTarget};
use geom::figure::{Member, Script, VertexMap};
use geom::glb::{GlbSceneNode, GlbSkin};
use geom::{Geom, decode_mesh_b64};
use glam::DMat4;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

impl Doc {
    /// 會做事的人物身上、跟著骨頭動的實體。
    pub(crate) fn worn_solids(&self) -> HashSet<&str> {
        let cast = self.act_cast(self.scenes().active());
        let solids = cast.iter().flat_map(|id| self.figure_solids(id));
        solids.filter(|(s, _)| s.skin.is_some()).map(|(s, _)| s.id.as_str()).collect()
    }

    /// 這個場景的演出資料，骨頭接在 `nodes` 後面；沒有人物做事時是 `None`。
    /// 步驟由 [`Doc::guide_viewer`] 補上。`nodes` 已經有全部要輸出的物件，`index` 是它們的位置。
    pub(crate) fn figure_script(
        &self,
        scene: &AnimScene,
        nodes: &mut Vec<GlbSceneNode>,
        index: &HashMap<AnimTarget, usize>,
    ) -> Option<Script> {
        let mut out = Script::default();
        for id in self.act_cast(self.scenes().active()) {
            let Some(&node) = index.get(&AnimTarget::node(&id)) else { continue };
            let Some((group, base)) = group_in(&self.nodes, DMat4::IDENTITY, &id) else { continue };
            let Some(rig) = group.rig.as_ref().and_then(|r| self.shared_rig(r)) else { continue };
            let bones = nodes.len();
            for (bone, at) in rig.bones.iter().zip(rig.rest()) {
                nodes.push(GlbSceneNode {
                    name: bone.name.clone(),
                    extras: None,
                    parent: Some(bone.parent.map_or(node, |p| bones + usize::from(p))),
                    local: crate::t_to_mat(&at).to_cols_array(),
                    mesh: None,
                });
            }
            self.figure_skins(&id, bones, index, &mut out.skins);
            out.cast.push(Member { id, rig: rig.clone(), base, node, bones });
        }
        if out.cast.is_empty() {
            return None;
        }
        out.spots = self.interact.places.entries.iter().map(|e| (e.id.clone(), (e.at, e.turn))).collect();
        out.clips = self.guide_clips().cloned().collect();
        out.nodes = index.clone();
        out.scene = scene.clone();
        Some(out)
    }

    fn figure_skins(&self, figure: &str, bones: usize, index: &HashMap<AnimTarget, usize>, out: &mut Vec<GlbSkin>) {
        for (solid, place) in self.figure_solids(figure) {
            let (Some(skin), Some(&node)) = (&solid.skin, index.get(&AnimTarget::node(&solid.id))) else { continue };
            let vertices = match &solid.geom {
                Geom::Mesh { data, hash, .. } => decode_mesh_b64(data).ok().and_then(|m| VertexMap::new(skin, &m, hash)),
                _ => None,
            };
            out.push(GlbSkin {
                node,
                joints: skin.bones.iter().map(|(b, _)| bones + usize::from(*b)).collect(),
                inverse: skin.binds(place).iter().map(DMat4::to_cols_array).collect(),
                vertices: vertices.map(Arc::new),
            });
        }
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
