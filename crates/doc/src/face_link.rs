//! 貼在實體面上的草圖：記得自己在哪個實體的哪一面，實體移動時跟著走，改形狀後重新對上。

use crate::{Doc, FlatSketch, SceneNode, SketchNode, mat_to_t, t_to_mat};
use geom::sketch::outline::{is_outline, reattach};
use geom::{Geom, SketchEntity, Transform, Vec2, geom_key, sketch_entities_sig};
use glam::DMat4;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceLink {
    pub face: u32,
    /// 草圖在實體局部座標裡的位置。
    pub at: Transform,
    /// 輪廓是照哪個外形算的；和實體目前的外形不同就要重算。
    pub shape: String,
}

/// 草圖其中一塊的顏色，用區塊裡的一點指出是哪一塊。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionFill {
    pub point: Vec2,
    pub color: String,
}

/// 實體的外形變了、輪廓要重算的草圖。
#[derive(Clone, Debug)]
pub struct StaleFace {
    pub sketch_id: String,
    pub geom: Geom,
    pub shape: String,
    pub at: DMat4,
    pub face: u32,
    /// 原本輪廓的範圍（草圖座標）。
    pub around: Option<[f64; 4]>,
}

/// 指令執行前各實體的位置。
#[derive(Default)]
pub struct HostFrames(HashMap<String, DMat4>);

impl SketchNode {
    /// 算封閉區域用的線。新畫的草圖線會互相切開；以前的檔案照原本的方式。
    pub fn region_entities(&self) -> Cow<'_, [SketchEntity]> {
        if self.split { Cow::Owned(geom::sketch::region_entities(&self.entities)) } else { Cow::Borrowed(&self.entities) }
    }

    /// 區域快取的鑰匙，和 `region_entities` 對應。
    pub fn region_sig(&self) -> String {
        let sig = sketch_entities_sig(&self.entities);
        match (self.split, &self.on_face) {
            (false, _) => sig,
            (true, None) => format!("split|{sig}"),
            // 輪廓編號決定哪一圈是孔，不在 `sketch_entities_sig` 裡
            (true, Some(_)) => format!("face{}|{sig}", self.entities.iter().filter(|e| is_outline(e)).count()),
        }
    }

    /// 兩點在不在同一塊。
    pub fn same_piece(&self, p: Vec2, q: Vec2) -> bool {
        let chains = geom::sketch::profile_chains(&self.region_entities());
        chains.iter().map(|c| geom::sketch::outline::chain_points(c)).all(|c| {
            let c = std::slice::from_ref(&c);
            geom::import2d::in_face(c, p) == geom::import2d::in_face(c, q)
        })
    }

    /// 擠出或旋轉 `p` 所在那一塊要用的輪廓。
    pub fn profile_at(&self, p: Vec2) -> Vec<SketchEntity> {
        if self.split { geom::sketch::profile_at(&self.entities, p) } else { self.entities.clone() }
    }
}

impl Doc {
    fn linked_sketches(&self) -> impl Iterator<Item = FlatSketch<'_>> {
        self.sketches(true).into_iter().filter(|s| s.node.on_face.is_some())
    }

    pub fn host_frames(&self) -> HostFrames {
        let hosts = self.linked_sketches().filter_map(|s| s.node.host_id.clone());
        HostFrames(hosts.filter_map(|id| Some((id.clone(), self.world_of(&id)?))).collect())
    }

    /// 實體移動後草圖跟著走；草圖自己被移開就不再屬於那一面。
    pub fn follow_hosts(&mut self, before: &HostFrames) {
        let mut edits: Vec<(String, Option<Transform>)> = Vec::new();
        for s in self.linked_sketches() {
            let (Some(link), id) = (&s.node.on_face, s.node.id.clone()) else { continue };
            let host = s.node.host_id.as_deref().filter(|h| matches!(self.find(h), Some(SceneNode::Solid(_))));
            let Some((host, now)) = host.and_then(|h| Some((h, self.world_of(h)?))) else {
                edits.push((id, None));
                continue;
            };
            let should = now * t_to_mat(&link.at);
            if s.world.abs_diff_eq(should, 1e-6) {
                continue;
            }
            let moved = before.0.get(host).is_none_or(|w| !w.abs_diff_eq(now, 1e-9));
            let parent = s.world * t_to_mat(&s.node.t).inverse();
            edits.push((id, moved.then(|| mat_to_t(parent.inverse() * should))));
        }
        for (id, t) in edits {
            let Some(SceneNode::Sketch(sk)) = self.find_mut(&id) else { continue };
            match t {
                Some(t) => sk.t = t,
                None => sk.on_face = None,
            }
        }
    }

    /// 實體 `old` 合併成 `new`（放在 `t`）：貼在上面的草圖改跟新的實體。
    pub(crate) fn rehost_faces(&mut self, old: &[String], new: &str, t: &Transform) {
        let to_new = t_to_mat(t).inverse();
        let edits: Vec<(String, Transform)> = self
            .linked_sketches()
            .filter_map(|s| {
                let host = s.node.host_id.as_ref().filter(|h| old.contains(h))?;
                let at = to_new * self.world_of(host)? * t_to_mat(&s.node.on_face.as_ref()?.at);
                Some((s.node.id.clone(), mat_to_t(at)))
            })
            .collect();
        for (id, at) in edits {
            if let Some(SceneNode::Sketch(sk)) = self.find_mut(&id) {
                sk.host_id = Some(new.to_owned());
                if let Some(link) = &mut sk.on_face {
                    link.at = at;
                }
            }
        }
    }

    pub fn stale_faces(&self) -> Vec<StaleFace> {
        self.linked_sketches()
            .filter_map(|s| {
                let link = s.node.on_face.as_ref()?;
                let Some(SceneNode::Solid(host)) = self.find(s.node.host_id.as_deref()?) else { return None };
                let shape = geom_key(&host.geom);
                let edge: Vec<SketchEntity> = s.node.entities.iter().filter(|e| is_outline(e)).cloned().collect();
                (shape != link.shape).then(|| StaleFace {
                    sketch_id: s.node.id.clone(),
                    geom: host.geom.clone(),
                    shape,
                    at: t_to_mat(&link.at),
                    face: link.face,
                    around: geom::sketch::entities_bbox(&edge),
                })
            })
            .collect()
    }

    /// 換上新的輪廓；`lift` 是面沿法線移動了多少。不另記復原步驟：復原實體的修改時一起回去。
    pub fn refresh_face(&mut self, stale: &StaleFace, face: u32, lift: f64, outline: &[SketchEntity]) -> bool {
        let slide = DMat4::from_translation(glam::DVec3::Z * lift);
        let Some(SceneNode::Sketch(sk)) = self.find_mut(&stale.sketch_id) else { return false };
        sk.entities = reattach(&sk.entities, outline);
        sk.t = mat_to_t(t_to_mat(&sk.t) * slide);
        sk.on_face = Some(FaceLink { face, at: mat_to_t(stale.at * slide), shape: stale.shape.clone() });
        true
    }

    /// 對不上任何一面：留著線，不再跟著實體更新。
    pub fn drop_face_link(&mut self, sketch_id: &str) {
        if let Some(SceneNode::Sketch(sk)) = self.find_mut(sketch_id) {
            sk.on_face = None;
        }
    }

    /// 有沒有舊版讀了會遺失的草圖資料。
    pub(crate) fn has_face_sketches(&self) -> bool {
        self.sketches(true).iter().any(|s| s.node.on_face.is_some() || !s.node.fills.is_empty())
    }
}

#[cfg(test)]
#[path = "face_link_tests.rs"]
mod tests;
