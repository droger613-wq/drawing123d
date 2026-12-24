//! 「沿路徑／面移動」的 adapter：點選草圖線、邊或面，標出路徑。

use super::interact_ui::{Cursor, NODE_COLOR, carrier_of, leaf_target};
use super::state::{App, HoverSub};
use crate::interact::{Along, Draft, dot};
use geom::anim::AnimScene;
use geom::anim::AnimTarget;
use geom::anim::math::{self, M4};
use geom::interact::{InteractNode, InteractSetup, TrackGeometry, TrackShape, Values, node_base, node_frame};
use glam::{DMat4, Vec3};
use viewport::axis::{edge_shape, face_shape};
use viewport::subpick::{SketchPickKind, pick_edge, pick_scene_solid, pick_sketch};
use viewport_egui::{PointMarker, ThickLineSegment};

const TRACK_COLOR: [f32; 4] = [0.10, 0.65, 0.35, 1.0];
/// 點選邊的容許距離（像素）。
const EDGE_PX: f32 = 8.0;

/// 游標下的線、邊或面。
struct TrackPick {
    top_id: String,
    id: String,
    sub: HoverSub,
}

impl App {
    /// 工具列入口：打開面板；已選好一個物件就直接開始選路徑。
    pub(crate) fn interact_track_tool(&mut self) {
        self.interact.open = true;
        if self.interact_blocked().is_some() {
            return;
        }
        let scene = self.interact_scene();
        match self.interact_target().filter(|t| scene.nodes.contains_key(t)) {
            Some(t) => self.interact_begin_track(t),
            None => {
                let msg = self.tr("msg.interact.track_need_object").to_owned();
                self.set_ok(msg);
            }
        }
    }

    pub(super) fn interact_begin_track(&mut self, target: AnimTarget) {
        self.interact_take_over();
        let scene = self.interact_scene();
        let setup = &self.session.doc.interact;
        let old = setup.node_for(&target).cloned();
        // 已有圓點時以圓點為參考點，否則用物件中心
        let origin = old
            .as_ref()
            .filter(|n| n.track.is_none())
            .and_then(|n| node_frame(&scene, setup, &Values::new(), n))
            .map(|m| math::origin(&m));
        let contact = origin.unwrap_or_else(|| self.interact_center(&scene, &target).as_dvec3().to_array());
        let follow = old.as_ref().and_then(|n| n.track.as_ref()).is_none_or(|t| t.follow);
        let is_new = old.is_none();
        let node = old.unwrap_or_else(|| InteractNode::new(doc::new_id("node"), target));
        let along = Some(Along { contact, follow, picked: None });
        self.interact.draft = Some(Draft { node, is_new, pick_attach: false, hover: None, drag: None, along });
        self.interact_refresh();
    }

    pub(super) fn interact_set_follow(&mut self, on: bool) {
        let scene = self.interact_scene();
        let result = self.interact.draft.as_mut().map(|d| d.set_follow(&scene, on));
        if let Some(Err(e)) = result {
            self.set_err(e);
        }
    }

    fn interact_track_at(&self, c: Cursor) -> Option<TrackPick> {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let solids = self.collect_solid_pick_targets();
        let solid = pick_scene_solid(orig, dir, &solids);
        let front = |d: f32| solid.as_ref().is_none_or(|h| d <= h.distance + (0.02 * h.distance).max(0.5));
        let sketches = self.collect_sketch_pick_targets();
        let sketch = pick_sketch(orig, dir, |p| self.camera.world_per_px(p, c.h), &sketches);
        if let Some(s) = sketch.filter(|s| front(s.distance))
            && let SketchPickKind::Entity(entity) = s.kind
        {
            let sub = HoverSub::Sketch { sketch_id: s.sketch_id.clone(), entity };
            return Some(TrackPick { top_id: s.top_id, id: s.sketch_id, sub });
        }
        let edge = pick_edge(&self.camera, c.w, c.h, c.x, c.y, &solids, EDGE_PX);
        if let Some(e) = edge.filter(|e| front((e.point - orig).dot(dir))) {
            let sub = HoverSub::Edge { solid_id: e.solid_id.clone(), edge: e.edge_index };
            return Some(TrackPick { top_id: e.top_id, id: e.solid_id, sub });
        }
        let h = solid?;
        let sub = HoverSub::Face { solid_id: h.solid_id.clone(), face: h.face_index };
        Some(TrackPick { top_id: h.top_id, id: h.solid_id, sub })
    }

    pub(super) fn interact_hover_track(&mut self, c: Cursor) {
        self.hover_sub = self.interact_track_at(c).map(|p| p.sub);
    }

    /// 點到的線、邊或面設成路徑；再點別的就改選。
    pub(super) fn interact_pick_track(&mut self, c: Cursor) {
        let Some(p) = self.interact_track_at(c) else { return };
        let scene = self.interact_scene();
        let Some(leaf) = leaf_target(&scene, &p.top_id, &p.id) else { return };
        let Some(target) = self.interact.draft.as_ref().map(|d| d.node.target.clone()) else { return };
        if scene.is_ancestor_or_self(&target, &leaf) {
            let msg = self.tr("err.interact.track_self").to_owned();
            self.set_err(msg);
            return;
        }
        let Some(shape) = self.interact_track_shape(&p) else { return };
        let source = carrier_of(&scene, &target, leaf, &p.top_id);
        let result = self.interact.draft.as_mut().map(|d| d.set_along(&scene, source, shape));
        if let Some(Err(e)) = result {
            self.set_err(e);
        }
    }

    fn interact_track_shape(&self, p: &TrackPick) -> Option<TrackShape> {
        let targets = self.collect_solid_pick_targets();
        let solid = targets.iter().find(|t| t.solid_id == p.id && t.top_id == p.top_id);
        match &p.sub {
            HoverSub::Sketch { sketch_id, entity } => self.session.doc.sketch_track(sketch_id, Some(entity)).ok(),
            HoverSub::Edge { edge, .. } => solid.and_then(|t| edge_shape(t.mesh, *edge, t.model)),
            HoverSub::Face { face, .. } => solid.and_then(|t| face_shape(t.mesh, *face, t.model)),
            _ => None,
        }
    }

    pub(super) fn interact_draw_along(
        &self,
        d: &Draft,
        scene: &AnimScene,
        h: f32,
        lines: &mut Vec<ThickLineSegment>,
        marks: &mut Vec<PointMarker>,
    ) {
        let chosen = d.node.track.is_some() || d.along.as_ref().is_some_and(|a| a.picked.is_some());
        let Some(frame) = d.frame(scene).filter(|_| chosen) else { return };
        if d.node.track.is_some() {
            let base = node_base(scene, &InteractSetup::default(), &Values::new(), &d.node);
            draw_track(&d.node, &frame, base.as_ref(), lines, marks);
        } else {
            self.interact_draw_node(&d.node, &frame, h, lines, marks);
        }
    }
}

/// 畫出整條路徑與目前的接觸點；面只畫接觸點。
pub(super) fn draw_track(
    node: &InteractNode,
    frame: &DMat4,
    base: Option<&M4>,
    lines: &mut Vec<ThickLineSegment>,
    marks: &mut Vec<PointMarker>,
) {
    let geometry = node.track.as_ref().map(geom::interact::Track::geometry);
    if let (Some(TrackGeometry::Path { points, .. }), Some(base)) = (geometry, base) {
        let at = |p: [f64; 3]| {
            let q = math::transform_point(base, p);
            Vec3::new(q[0] as f32, q[1] as f32, q[2] as f32)
        };
        lines.extend(points.windows(2).map(|w| ThickLineSegment {
            a: at(w[0]),
            b: at(w[1]),
            color: TRACK_COLOR,
            width_px: 3.0,
            depth_test: false,
        }));
    }
    dot::center(marks, frame.w_axis.truncate().as_vec3(), NODE_COLOR, 11.0);
}
