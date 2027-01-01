//! 貼在實體面上的草圖：畫線時先備好那一面的輪廓，線把面分開就放進草圖；
//! 實體改形狀後在背景重新對上輪廓。

use doc::{FaceLink, SceneNode, StaleFace, mat_to_t};
use drawing123d_engine::direct::WorkerTask;
use geom::sketch::entity_id;
use geom::sketch::outline::{as_outline, divides, find_face, is_outline};
use geom::{SketchEntity, geom_key};
use session::{Command, outline_matrix};
use std::collections::{HashMap, HashSet};

use super::state::App;
use crate::UiProfile;

/// 草圖平面離面這麼近才算貼在上面（mm）。
const ON_FACE: f64 = 0.05;

/// 正在畫的草圖所在的面。
#[derive(Clone)]
struct DrawnFace {
    sketch_id: String,
    link: FaceLink,
    outline: Vec<SketchEntity>,
}

enum Ask {
    Drawing(DrawnFace),
    Refresh(StaleFace, u32, f64),
}

#[derive(Default)]
pub(crate) struct FaceWork {
    asks: HashMap<u64, Ask>,
    drawing: Option<DrawnFace>,
    /// 問過的（草圖、外形），找不到面也不重問。
    asked: Option<(String, String)>,
    refreshing: HashSet<(String, String)>,
}

impl App {
    /// 每幀檢查：有沒有輪廓要準備或重算。
    pub(super) fn sync_face_sketches(&mut self) {
        self.ask_drawn_face();
        for stale in self.session.doc.stale_faces() {
            let key = (stale.sketch_id.clone(), stale.shape.clone());
            let Some(mesh) = self.meshes.get(&stale.shape).filter(|_| !self.face_work.refreshing.contains(&key)) else { continue };
            match find_face(mesh, &stale.at.inverse().to_cols_array(), stale.face, stale.around) {
                Some((face, lift)) => {
                    self.face_work.refreshing.insert(key);
                    let (geom, matrix) = (stale.geom.clone(), outline_matrix(&stale, lift));
                    self.ask_outline(Ask::Refresh(stale, face, lift), geom, face, matrix);
                }
                None => self.lose_face(&stale.sketch_id),
            }
        }
    }

    fn ask_outline(&mut self, ask: Ask, geom: geom::Geom, face: u32, matrix: [f64; 16]) {
        let tag = self.next_req_id;
        self.next_req_id += 1;
        self.face_work.asks.insert(tag, ask);
        self.worker.submit(WorkerTask::FaceOutline { tag, geom, face, matrix });
    }

    /// 建築模式在實體面上開始畫線時，先把那一面的輪廓算好。
    fn ask_drawn_face(&mut self) {
        let Some(ss) = self.sketch_session.as_ref().filter(|_| self.profile == UiProfile::Architectural) else {
            (self.face_work.drawing, self.face_work.asked) = (None, None);
            return;
        };
        let id = ss.sketch_id.clone();
        let doc = &self.session.doc;
        let Some(SceneNode::Sketch(sk)) = doc.find(&id) else { return };
        // 以前的檔案裡的草圖照原本的方式，不改變形狀
        let Some(host) = sk.host_id.clone().filter(|_| sk.split && sk.on_face.is_none()) else { return };
        let Some(SceneNode::Solid(solid)) = doc.find(&host) else { return };
        let shape = geom_key(&solid.geom);
        if self.face_work.asked.as_ref().is_some_and(|(s, g)| *s == id && *g == shape) {
            return;
        }
        let (Some(mesh), Some(from), Some(at)) = (self.meshes.get(&shape), doc.world_of(&host), doc.world_of(&id)) else { return };
        let at = from.inverse() * at;
        let geom = solid.geom.clone();
        let near = Some([-1e-3, -1e-3, 1e-3, 1e-3]);
        let found = find_face(mesh, &at.inverse().to_cols_array(), u32::MAX, near).filter(|(_, lift)| lift.abs() <= ON_FACE);
        self.face_work.drawing = None;
        self.face_work.asked = Some((id.clone(), shape.clone()));
        if let Some((face, _)) = found {
            let link = FaceLink { face, at: mat_to_t(at), shape };
            let ask = Ask::Drawing(DrawnFace { sketch_id: id, link, outline: Vec::new() });
            self.ask_outline(ask, geom, face, at.inverse().to_cols_array());
        }
    }

    pub(super) fn face_outline_done(&mut self, tag: u64, result: Result<Vec<SketchEntity>, String>) {
        let outline = result.map(as_outline).unwrap_or_default();
        match self.face_work.asks.remove(&tag) {
            Some(Ask::Drawing(mut d)) => {
                let wanted = self.face_work.asked.as_ref().is_some_and(|(s, g)| *s == d.sketch_id && *g == d.link.shape);
                if wanted && !outline.is_empty() {
                    d.outline = outline;
                    self.face_work.drawing = Some(d);
                }
            }
            Some(Ask::Refresh(stale, face, lift)) => {
                self.face_work.refreshing.remove(&(stale.sketch_id.clone(), stale.shape.clone()));
                // 算的時候又改了形狀或復原：交給下一輪
                if !self.session.doc.stale_faces().iter().any(|s| s.sketch_id == stale.sketch_id && s.shape == stale.shape) {
                    return;
                }
                if outline.is_empty() {
                    self.lose_face(&stale.sketch_id);
                } else if self.session.doc.refresh_face(&stale, face, lift, &outline) {
                    self.doc_rev = self.doc_rev.wrapping_add(1);
                }
            }
            None => {}
        }
    }

    fn lose_face(&mut self, sketch_id: &str) {
        let name = self.session.lose_face(sketch_id);
        self.doc_rev = self.doc_rev.wrapping_add(1);
        self.set_err(self.tr_args("err.sketch.face_lost", &[("name", &name)]));
    }

    /// 寫入草圖的線時，線把面分開了就改成連輪廓一起放進去。
    pub(super) fn with_face_outline(&self, cmd: Command) -> Command {
        let Command::SetSketchEntities { id, entities } = cmd else { return cmd };
        match self.face_work.drawing.as_ref().filter(|d| d.sketch_id == id && divides(&entities, &d.outline)) {
            Some(d) => Command::DivideFace { id, entities, outline: d.outline.clone(), face: d.link.clone() },
            None => Command::SetSketchEntities { id, entities },
        }
    }

    /// 畫線時也能吸附到面的邊上。
    pub(super) fn with_drawn_outline(&self, sketch: &doc::SketchNode) -> Vec<SketchEntity> {
        let edge = self.face_work.drawing.as_ref().filter(|d| d.sketch_id == sketch.id && sketch.on_face.is_none());
        sketch.entities.iter().chain(edge.iter().flat_map(|d| &d.outline)).cloned().collect()
    }

    /// 滑鼠指到的線是面的輪廓，不是使用者畫的。
    pub(super) fn is_face_outline(&self, sketch_id: &str, line: &str) -> bool {
        let Some(SceneNode::Sketch(sk)) = self.session.doc.find(sketch_id) else { return false };
        sk.on_face.is_some() && sk.entities.iter().any(|e| entity_id(e) == line && is_outline(e))
    }

    /// 顏料桶點到草圖的一塊。
    pub(super) fn paint_region(&mut self, id: String, point: [f64; 2]) {
        if self.mat.brush.is_some() {
            self.set_err(self.tr("err.paint.region_color_only").to_owned());
            return;
        }
        let color = Some(self.mat.picker.color_hex.clone());
        self.exec(Command::SetRegionFill { id, points: vec![point], color });
    }
}

#[cfg(test)]
#[path = "face_sketch_tests.rs"]
mod tests;
