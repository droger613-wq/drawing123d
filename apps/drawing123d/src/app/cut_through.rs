//! 草圖擠出差集穿過相鄰實體時，一起切、一起預覽。

use super::state::App;
use crate::feature_ctrl::FeatureKind;
use doc::SceneNode;
use drawing123d_engine::direct::WorkerTask;
use geom::{Geom, geom_key, sketch_entities_sig};
use glam::DMat4;
use session::SketchSweep;
use std::borrow::Cow;

/// 預覽裡除了草圖所在實體以外的部分。
#[derive(Default)]
pub(crate) struct CutThrough {
    /// 被預覽取代的實體。
    ids: Vec<String>,
    /// 切好的樣子：（網格的 key, 世界矩陣）。
    pub(super) solids: Vec<(String, DMat4)>,
}

impl CutThrough {
    pub(super) fn hides(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == id)
    }
}

impl App {
    /// 依目前的距離找出會一起切到的實體。
    pub(super) fn find_cut_through(&mut self) {
        let Some(fs) = self.feature_session.as_mut() else {
            return;
        };
        fs.through = match &fs.kind {
            FeatureKind::ExtrudeSketch { sketch_id, point, .. } => {
                let regions = match self.session.doc.find(sketch_id) {
                    Some(SceneNode::Sketch(sk)) => self.sketch_regions.get(&sketch_entities_sig(&sk.entities)),
                    _ => None,
                };
                let sweep = SketchSweep { sketch_id, point: *point, dist: fs.dist, draft: fs.draft, mode: fs.bool_mode };
                let mesh = |g: &Geom| self.meshes.get(&geom_key(g)).map(Cow::Borrowed);
                self.session.solids_cut_through(sweep, regions.map_or(&[], Vec::as_slice), mesh)
            }
            _ => Vec::new(),
        };
    }

    /// 請核心算切好的網格；比主要的預覽先送，回來時就能一起畫。
    pub(super) fn request_cut_through(&mut self, ids: Vec<String>, solids: Vec<(Geom, DMat4)>) -> CutThrough {
        let mut out = CutThrough { ids, solids: Vec::new() };
        for (geom, world) in solids {
            let key = geom_key(&geom);
            if !self.meshes.contains_key(&key) && self.requested_meshes.insert(key.clone()) {
                self.worker.submit(WorkerTask::Mesh { key: key.clone(), geom });
            }
            out.solids.push((key, world));
        }
        out
    }

    /// 目前畫面上的差集預覽。
    pub(super) fn cut_through_preview(&self) -> Option<&CutThrough> {
        (self.feature_session.is_some() && self.feature_preview.is_some()).then_some(&self.preview_through.0)
    }
}

#[cfg(test)]
#[path = "cut_through_tests.rs"]
mod tests;
