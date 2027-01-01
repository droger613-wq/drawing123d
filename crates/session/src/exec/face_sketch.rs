//! 貼在實體面上的草圖：畫線分割、各塊上色、實體改形狀後重算輪廓。
use crate::Session;
use doc::{FaceLink, RegionFill, SceneNode, StaleFace};
use geom::sketch::outline::{as_outline, find_face, is_outline};
use geom::{SketchEntity, Vec2};
use glam::DMat4;
use kernel_api::GeometryKernel;

impl Session {
    pub(crate) fn exec_divide_face(
        &mut self,
        id: &str,
        drawn: Vec<SketchEntity>,
        outline: Vec<SketchEntity>,
        face: FaceLink,
    ) -> Result<String, String> {
        let host = match self.doc.find(id) {
            Some(SceneNode::Sketch(sk)) => sk.host_id.clone(),
            _ => return Err("找不到要更新的草圖".into()),
        };
        if !host.is_some_and(|h| matches!(self.doc.find(&h), Some(SceneNode::Solid(_)))) {
            return Err("這張草圖不在實體的面上".into());
        }
        let prev = self.doc.to_data();
        if let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(id) {
            sk.entities = as_outline(outline);
            sk.entities.extend(drawn.into_iter().filter(|e| !is_outline(e)));
            sk.face_contours = None;
            sk.split = true;
            sk.on_face = Some(face);
        }
        self.history.push(&prev);
        self.dirty = true;
        Ok("線條已把這個面分成幾塊".into())
    }

    pub(crate) fn exec_region_fill(&mut self, id: &str, points: Vec<Vec2>, color: Option<String>) -> Result<String, String> {
        let prev = self.doc.to_data();
        let Some(SceneNode::Sketch(sk)) = self.doc.find_mut(id) else {
            return Err("找不到要更新的草圖".into());
        };
        let kept: Vec<RegionFill> = sk.fills.iter().filter(|f| !points.iter().any(|p| sk.same_piece(f.point, *p))).cloned().collect();
        sk.fills = kept;
        sk.fills.extend(color.iter().flat_map(|c| points.iter().map(|p| RegionFill { point: *p, color: c.clone() })));
        self.history.push(&prev);
        self.dirty = true;
        Ok("已更新區塊顏色".into())
    }

    /// 有草圖貼著的實體改了形狀：重新找到那一面、換上新的輪廓。回傳對不上的草圖名稱。
    /// 桌面與網頁版在背景算，見 app 的 `face_sketch.rs`；這裡給命令列同步執行。
    pub fn refresh_faces(&mut self, kernel: &mut dyn GeometryKernel) -> Vec<String> {
        let mut lost = Vec::new();
        for stale in self.doc.stale_faces() {
            let found = kernel.mesh(&stale.geom).ok().and_then(|m| find_face(&m.mesh, &stale.at.inverse().to_cols_array(), stale.face, stale.around));
            let outline = found.and_then(|(face, lift)| {
                kernel.project_face(&stale.geom, face, &outline_matrix(&stale, lift)).ok().filter(|o| !o.is_empty())
            });
            match (found, outline) {
                (Some((face, lift)), Some(o)) => {
                    self.doc.refresh_face(&stale, face, lift, &as_outline(o));
                }
                _ => lost.push(self.lose_face(&stale.sketch_id)),
            }
        }
        lost
    }

    /// 放棄對應，回傳草圖名稱給提示用。
    pub fn lose_face(&mut self, sketch_id: &str) -> String {
        self.doc.drop_face_link(sketch_id);
        self.doc.find(sketch_id).map(|n| n.name().to_owned()).unwrap_or_default()
    }
}

/// 實體局部座標到草圖平面（面已移動 `lift`）的矩陣。
pub fn outline_matrix(stale: &StaleFace, lift: f64) -> [f64; 16] {
    (stale.at * DMat4::from_translation(glam::DVec3::Z * lift)).inverse().to_cols_array()
}
