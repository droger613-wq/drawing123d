//! 擠出草圖的線：點選線段、開始擠出。點區域是擠出實體，點線就把線拉成面。

use super::state::{App, SubSelection};
use crate::feature_ctrl::{FeatureKind, FeatureSession};
use doc::{SceneNode, SketchNode};
use geom::sketch::{entity_id, sample_entity};
use geom::SketchRegion;
use glam::{DVec3, Vec3};
use std::collections::HashMap;

/// 有線但沒有封閉區域（要等區域算好才知道）。
pub(crate) fn open_sketch(sk: &SketchNode, regions: &HashMap<String, Vec<SketchRegion>>) -> bool {
    !sk.entities.is_empty() && sk.face_contours.is_none() && regions.get(&sk.region_sig()).is_some_and(Vec::is_empty)
}

impl App {
    /// 點到草圖的線。Shift 再點同一張草圖的線是加選或取消；點別的草圖照舊是加選物體。
    pub(super) fn click_sketch_line(&mut self, sketch_id: &str, top_id: &str, line: String, shift: bool) {
        match &mut self.sub_sel {
            Some(SubSelection::SketchLines { sketch_id: id, lines }) if shift && *id == *sketch_id => {
                match lines.iter().position(|l| *l == line) {
                    Some(at) => drop(lines.remove(at)),
                    None => lines.push(line),
                }
                if lines.is_empty() {
                    self.sub_sel = None;
                }
            }
            _ => {
                self.toggle_select(top_id, shift);
                self.sub_sel = (!shift).then(|| SubSelection::SketchLines { sketch_id: sketch_id.to_owned(), lines: vec![line] });
            }
        }
        if let Some(SubSelection::SketchLines { lines, .. }) = &self.sub_sel {
            let text = self.tr_args("msg.sketch.lines_selected", &[("count", &lines.len().to_string())]);
            self.set_ok(text);
        }
    }

    /// 這條線是不是選來擠出的。
    pub(super) fn line_picked(&self, sketch: &str, line: &str) -> bool {
        matches!(&self.sub_sel, Some(SubSelection::SketchLines { sketch_id, lines })
            if sketch_id == sketch && lines.iter().any(|l| l == line))
    }

    /// 目前要擠出的線：選到的線段，或整張沒有封閉區域的草圖（清單是空的，代表全部）。
    fn lines_to_extrude(&self) -> Option<(String, Vec<String>)> {
        let sketch = |id: &str| match self.session.doc.find(id) {
            Some(SceneNode::Sketch(sk)) => Some(sk),
            _ => None,
        };
        if let Some(SubSelection::SketchLines { sketch_id, lines }) = &self.sub_sel {
            let there = |sk: &SketchNode| lines.iter().all(|l| sk.entities.iter().any(|e| entity_id(e) == l));
            return sketch(sketch_id).is_some_and(there).then(|| (sketch_id.clone(), lines.clone()));
        }
        let id = self.session.selection.first()?;
        let open = |sk: &SketchNode| open_sketch(sk, &self.sketch_regions);
        sketch(id).is_some_and(open).then(|| (id.clone(), Vec::new()))
    }

    /// 選到的是線就開始擠出，回傳有沒有開始。
    pub(super) fn start_extrude_lines(&mut self) -> bool {
        let Some((sketch_id, lines)) = self.lines_to_extrude() else { return false };
        let (Some(SceneNode::Sketch(sk)), Some(world)) = (self.session.doc.find(&sketch_id), self.session.doc.world_of(&sketch_id)) else {
            return false;
        };
        let first = sk.entities.iter().find(|e| lines.first().is_none_or(|l| entity_id(e) == l));
        let Some(mid) = first.map(|e| sample_entity(e, 8)).and_then(|p| match p.as_slice() {
            [a, b] => Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]),
            p => p.get(p.len() / 2).copied(),
        }) else {
            return false;
        };
        let anchor_world = world.transform_point3(DVec3::new(mid[0], mid[1], 0.0)).as_vec3();
        let normal_world = world.transform_vector3(DVec3::Z).as_vec3().normalize_or(Vec3::Z);
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(FeatureKind::ExtrudeLines { sketch_id, lines, anchor_world, normal_world }));
        self.feature_preview = None;
        true
    }
}

#[cfg(test)]
#[path = "extrude_lines_tests.rs"]
mod tests;
