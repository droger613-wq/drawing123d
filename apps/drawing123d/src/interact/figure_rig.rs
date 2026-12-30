//! 裝骨架的草稿：關節位置、在 3D 畫面拖圓點，以及畫出骨架。完成才寫進文件。

use super::dot::Screen;
use doc::{FigurePlan, GroupNode, SceneNode};
use geom::Geom;
use geom::figure::{Body, Role};
use glam::{DMat4, DVec3, Vec2, Vec3};
use std::collections::HashMap;
use viewport::gizmo::gizmo_plane_point;
use viewport_egui::{PointMarker, ThickLineSegment};

const BONE: [f32; 4] = [0.10, 0.42, 0.85, 1.0];
const JOINT: [f32; 4] = [0.95, 0.45, 0.10, 1.0];
const HOVER: [f32; 4] = [1.0, 0.72, 0.05, 1.0];
/// 手指按得到的範圍（像素）。
const REACH: f32 = 22.0;

/// 人物裡的一個實體；位置是人物的座標。
pub(crate) struct Part {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) lo: DVec3,
    pub(crate) hi: DVec3,
}

pub(crate) struct RigDraft {
    pub(crate) ids: Vec<String>,
    pub(crate) name: String,
    pub(crate) body: Body,
    pub(crate) parts: Vec<Part>,
    /// 指定整個跟著哪根骨頭的實體。
    pub(crate) fixed: HashMap<String, Role>,
    /// 左右一起動。
    pub(crate) both: bool,
    pub(crate) hover: Option<usize>,
    /// 拖動中的點，以及按下的位置離它多遠。
    drag: Option<(usize, Vec3)>,
}

impl RigDraft {
    pub(crate) fn new(ids: Vec<String>, name: String, parts: Vec<Part>) -> Self {
        let body = guess(&parts);
        Self { ids, name, body, parts, fixed: HashMap::new(), both: true, hover: None, drag: None }
    }

    /// 之前指定過骨頭的網格照舊。
    pub(crate) fn keep_fixed(&mut self, group: &GroupNode) {
        for n in &group.children {
            match n {
                SceneNode::Solid(s) if matches!(s.geom, Geom::Mesh { .. }) => {
                    let whole = s.skin.as_ref().filter(|k| k.weights.is_none()).and_then(|k| k.bones.first());
                    if let Some(role) = whole.and_then(|(b, _)| Role::ALL.get(usize::from(*b))) {
                        self.fixed.insert(s.id.clone(), *role);
                    }
                }
                SceneNode::Group(g) => self.keep_fixed(g),
                _ => {}
            }
        }
    }

    pub(crate) fn guess_again(&mut self) {
        self.body = guess(&self.parts);
    }

    pub(crate) fn plan(&self) -> FigurePlan {
        let centers = self.parts.iter().map(|p| (p.id.clone(), ((p.lo + p.hi) * 0.5).to_array())).collect();
        FigurePlan { ids: self.ids.clone(), name: self.name.clone(), body: self.body, centers, fixed: self.fixed.clone() }
    }

    fn at(&self, point: usize, place: &DMat4) -> Vec3 {
        place.transform_point3(DVec3::from(self.body.points[point])).as_vec3()
    }

    /// 游標下的關節；`place` 把人物的座標換到世界座標。
    pub(crate) fn hit(&self, s: &Screen<'_>, at: [f32; 2], place: &DMat4) -> Option<usize> {
        let far = |i: usize| Some((Vec2::from(s.camera.world_to_screen(self.at(i, place), s.w, s.h)?) - Vec2::from(at)).length());
        let near = (0..self.body.points.len()).filter_map(|i| Some((i, far(i)?))).filter(|(_, d)| *d <= REACH);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    pub(crate) fn begin(&mut self, point: usize, place: &DMat4, (orig, dir): (Vec3, Vec3), forward: Vec3) {
        let at = self.at(point, place);
        let on = gizmo_plane_point(orig, dir, at, forward).unwrap_or(at);
        self.drag = Some((point, at - on));
    }

    /// 在正對鏡頭的平面上移動，前後的深度不變。
    pub(crate) fn update(&mut self, place: &DMat4, (orig, dir): (Vec3, Vec3), forward: Vec3) {
        let Some((point, grab)) = self.drag else { return };
        let Some(on) = gizmo_plane_point(orig, dir, self.at(point, place), forward) else { return };
        let to = place.inverse().transform_point3((on + grab).as_dvec3());
        self.body.move_point(point, to.to_array().map(|v| (v * 1e3).round() / 1e3), self.both);
    }

    pub(crate) fn end(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// 骨架蓋在模型上面畫，身體裡面的關節才看得到。
    pub(crate) fn draw(&self, place: &DMat4, lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
        let world = |p: DVec3| place.transform_point3(p).as_vec3();
        for (_, a, b) in self.body.segments() {
            lines.push(ThickLineSegment { a: world(a), b: world(b), color: BONE, width_px: 4.0, depth_test: false });
        }
        let hot = self.drag.map(|(i, _)| i).or(self.hover);
        for i in 0..self.body.points.len() {
            let on = hot == Some(i) || self.both && hot == Some(Body::twin(i));
            let (color, size_px) = if on { (HOVER, 18.0) } else { (JOINT, 13.0) };
            marks.push(PointMarker { pos: self.at(i, place), color, size_px, depth_test: false });
        }
    }
}

fn guess(parts: &[Part]) -> Body {
    let (lo, hi) = parts.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p.lo), hi.max(p.hi)));
    Body::guess(lo.to_array(), hi.to_array())
}
