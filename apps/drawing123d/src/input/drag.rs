//! 框選、沿格面拖移物體、草圖拖動求解的場景端分派。

//! 場景拖拉分派。拖拉過程中只記狀態與預覽，放開時才寫一個 Command，
//! 這樣 Undo 一次就回到拖動前，不會被中間幀塞滿。
use super::state::{SceneDrag, num};
use crate::arrange_ctrl::Arrange;
use crate::sketch_ctrl::{SketchDragEnd, SketchTool};
use crate::{App, PickFilter};
use doc::SceneNode;
use egui::{Rect, pos2};
use geom::sketch::sample_entity;
use glam::{DVec3, Vec3};
use session::Command;
use viewport::subpick::{
    pick_edge, pick_scene_solid, pick_sketch, pick_vertex, ray_to_sketch_local,
};

impl App {
    // ---------- 框選與沿格面拖移 ----------

    // 開始順序即接管優先權：NURBS／縮放／草圖拖曳先問，
    // 都不接管才走一般框選與物體拖移，避免編輯模式被場景拖拉搶走。
    pub(crate) fn scene_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32, additive: bool) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_start(x, y, w, h);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_drag_start(x, y, w, h);
            return;
        }
        // v0.18 Stage 5：草圖模式 Select 工具下的拖曳（端點／本體），命中就接管。
        if self.try_sketch_drag_start(x, y, w, h) {
            return;
        }
        if self.panels.place.is_some()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
            || self.input.armed.is_some()
            || self.arrange.is_some()
            || self.scale_panel_open()
        {
            return;
        }
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let filter = self.pick_filter;
        let (sketch, solid, on_sub) = {
            let solids = self.collect_solid_pick_targets();
            let sketches = self.collect_sketch_pick_targets();
            let solid = pick_scene_solid(orig, dir, &solids);
            let sketch = pick_sketch(orig, dir, |p| self.camera.world_per_px(p, h), &sketches)
                .filter(|s| {
                    solid
                        .as_ref()
                        .is_none_or(|so| s.distance <= so.distance + 0.8)
                });
            let near = |p: Vec3| {
                solid
                    .as_ref()
                    .is_none_or(|so| (p - orig).length() <= so.distance + 2.5)
            };
            let on_sub = (matches!(filter, PickFilter::Auto | PickFilter::Vertex)
                && pick_vertex(&self.camera, w, h, x, y, &solids, 7.0)
                    .is_some_and(|v| near(v.point)))
                || (matches!(filter, PickFilter::Auto | PickFilter::Edge)
                    && pick_edge(&self.camera, w, h, x, y, &solids, 7.5)
                        .is_some_and(|e| near(e.point)));
            (
                sketch.map(|s| (s.top_id, orig + dir * s.distance)),
                solid.map(|s| (s.top_id, orig + dir * s.distance)),
                on_sub,
            )
        };
        if sketch.is_none() && on_sub {
            return;
        }
        self.input.drag = match sketch.or(solid) {
            Some((top_id, point)) => {
                if additive {
                    return;
                }
                if !self.session.selection.contains(&top_id) {
                    self.session.selection = vec![top_id];
                }
                self.sub_sel = None;
                self.gizmo.prompt = None;
                Some(SceneDrag::Free {
                    ids: self.session.selection.clone(),
                    plane_z: point.z,
                    start: point,
                    delta: [0.0; 3],
                })
            }
            None => Some(SceneDrag::Box {
                from: [x, y],
                to: [x, y],
                size: [w, h],
                additive,
            }),
        };
    }

    pub(crate) fn scene_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_move(x, y, w, h, alt);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_drag_move(x, y, w, h, alt);
            return;
        }
        // v0.18 Stage 5：草圖拖曳中的 pointer move（端點即時求解／本體平移預覽）。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.drag_active())
        {
            self.sketch_drag_move(x, y, w, h, alt);
            return;
        }
        let step = if self.snap_cfg.enabled && !alt {
            self.snap_cfg.grid_step_mm
        } else {
            0.0
        };
        match &mut self.input.drag {
            Some(SceneDrag::Box { to, size, .. }) => {
                *to = [x, y];
                *size = [w, h];
            }
            Some(SceneDrag::Free {
                plane_z,
                start,
                delta,
                ..
            }) => {
                let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
                if dir.z.abs() < 1e-4 {
                    return;
                }
                let t = (*plane_z - orig.z) / dir.z;
                if t <= 0.0 {
                    return;
                }
                let raw = (orig + dir * t - *start).as_dvec3();
                let snap = |v: f64| {
                    if step > 0.0 {
                        (v / step).round() * step
                    } else {
                        v
                    }
                };
                *delta = [snap(raw.x), snap(raw.y), 0.0];
            }
            None => {}
        }
    }

    // 框選方向決定語意（左→右完全框住、右→左碰到就選），
    // 與 selection_box_ui 的顏色提示共用同一個判斷，兩邊不可改一邊。
    pub(crate) fn scene_drag_end(&mut self) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_end();
            return;
        }
        // v0.18 Stage 5：草圖拖曳放開——只有這裡寫一個 Command。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.drag_active())
        {
            self.sketch_drag_end();
            return;
        }
        self.resize_drag_end();
        match self.input.drag.take() {
            Some(SceneDrag::Free { ids, delta, .. }) => {
                if delta != [0.0; 3] {
                    self.exec(Command::Translate { ids, delta });
                    if !self.status_err {
                        self.set_ok(self.tr_args(
                            "msg.move.done",
                            &[("x", &num(delta[0])), ("y", &num(delta[1]))],
                        ));
                    }
                }
            }
            Some(SceneDrag::Box {
                from,
                to,
                size,
                additive,
            }) => {
                let area = Rect::from_two_pos(pos2(from[0], from[1]), pos2(to[0], to[1]));
                let crossing = to[0] < from[0];
                let ids: Vec<String> = self
                    .session
                    .doc
                    .nodes
                    .iter()
                    .filter(|n| !n.hidden())
                    .filter(|n| {
                        self.screen_rect_of(n.id(), size).is_some_and(|r| {
                            if crossing {
                                area.intersects(r)
                            } else {
                                area.contains_rect(r)
                            }
                        })
                    })
                    .map(|n| n.id().to_owned())
                    .collect();
                if !additive {
                    self.session.selection.clear();
                }
                for id in ids {
                    if !self.session.selection.contains(&id) {
                        self.session.selection.push(id);
                    }
                }
                self.sub_sel = None;
                self.gizmo.prompt = None;
                self.mat_live_preview = None;
                let n = self.session.selection.len();
                if n > 0 {
                    self.set_ok(self.tr_args("msg.select.count", &[("count", &n.to_string())]));
                }
            }
            None => {}
        }
    }

    // ---------- v0.18 Stage 5：草圖拖動求解 ----------

    /// 草圖模式 Select 工具下的拖曳開始（端點優先於本體）。
    /// 回傳 true 表示已開始草圖拖曳，呼叫端不要再走場景拖曳。
    /// 畫圖工具（Rect／Circle／Polyline 等）的點擊流程完全不動。
    fn try_sketch_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some(ss) = &self.sketch_session else {
            return false;
        };
        if ss.tool != SketchTool::Select
            || self.panels.place.is_some()
            || self.feature_session.is_some()
            || self.input.armed.is_some()
            || self.arrange.is_some()
            || self.scale_panel_open()
        {
            return false;
        }
        let sid = ss.sketch_id.clone();
        let (Some(world), Some(SceneNode::Sketch(sk))) = (
            self.session.doc.world_of(&sid),
            self.session.doc.find(&sid).cloned(),
        ) else {
            return false;
        };
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            return false;
        };
        let local = [lp.x as f64, lp.y as f64];
        // 命中容差與 `on_click` 的 Select 判定一致（10px，下限 1mm）。
        let wpp = self
            .camera
            .world_per_px(world.transform_point3(DVec3::ZERO).as_vec3(), h);
        let tol = (f64::from(wpp) * 10.0).max(1.0);
        let Some(ss) = &mut self.sketch_session else {
            return false;
        };
        ss.drag_start(&sk.entities, local, tol)
    }

    /// 草圖拖曳中的 pointer move：端點改點＋即時 `solve()`，
    /// 本體只平移預覽；中間態不寫 Command（見 `SketchSession::drag_move`）。
    /// 拖曳座標先過吸附（`snap_enabled`／Alt 暫停／`grid_step_mm` 都在
    /// `drag_move` 內處理，這裡只把 ray 轉出的局部座標、草圖世界矩陣、
    /// world_per_px 與 Alt 傳進去）。
    fn sketch_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        let Some(ss) = &self.sketch_session else {
            return;
        };
        let sid = ss.sketch_id.clone();
        let (Some(world), Some(SceneNode::Sketch(sk))) = (
            self.session.doc.world_of(&sid),
            self.session.doc.find(&sid).cloned(),
        ) else {
            return;
        };
        let cons = sk.constraints.clone();
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            return;
        };
        let local = [lp.x as f64, lp.y as f64];
        let wpp = self
            .camera
            .world_per_px(world.transform_point3(DVec3::ZERO).as_vec3(), h);
        let toast = {
            let Some(ss) = &mut self.sketch_session else {
                return;
            };
            ss.drag_move(&cons, local, world, wpp, alt, &self.i18n)
        };
        if let Some(msg) = toast {
            self.set_err(msg);
        }
    }

    /// 草圖拖曳放開：只有這裡寫一個 `Command::SetSketchEntities`
    /// （undo 一次回到拖動前）；端點拖曳寫 `last_good`，本體拖曳先 `solve()`
    /// 一次，失敗還原＋toast，不寫半成品。
    fn sketch_drag_end(&mut self) {
        let Some(ss) = &self.sketch_session else {
            return;
        };
        let sid = ss.sketch_id.clone();
        let cons = match self.session.doc.find(&sid).cloned() {
            Some(SceneNode::Sketch(sk)) => sk.constraints,
            _ => return,
        };
        let end = {
            let Some(ss) = &mut self.sketch_session else {
                return;
            };
            ss.drag_end(&cons, &self.i18n)
        };
        match end {
            SketchDragEnd::NoChange => {}
            SketchDragEnd::Commit(entities) => {
                self.exec(Command::SetSketchEntities { id: sid, entities });
                if !self.status_err {
                    self.set_ok(self.tr("msg.sketch.drag_done").to_owned());
                }
            }
            SketchDragEnd::CommitEdge {
                entity_id,
                length,
                moving,
            } => {
                self.exec(Command::StretchSketchEdge {
                    sketch_id: sid,
                    entity_id,
                    length,
                    moving,
                });
                if !self.status_err {
                    self.set_ok(self.tr("msg.sketch.edge_stretched").to_owned());
                }
            }
            SketchDragEnd::Failed(msg) => self.set_err(msg),
        }
    }

    /// 最上層物體在畫面上的外框（視口局部座標）。
    pub(crate) fn screen_rect_of(&self, top_id: &str, size: [f32; 2]) -> Option<Rect> {
        // 用實際頂點投影，不用外框 8 個角：外框投影比看得到的輪廓大很多（有機網格約大 50%），
        // 框選時使用者得拖到遠超出物體的範圍才選得到；視相機只算一次，大網格也不會慢
        let mut rect = Rect::NOTHING;
        let vp = self.camera.view_proj(size[0] / size[1].max(1.0));
        let mut add = |p: Vec3| {
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w > 1e-5 {
                let ndc = clip.truncate() / clip.w;
                rect.extend_with(pos2(
                    (ndc.x * 0.5 + 0.5) * size[0],
                    (0.5 - ndc.y * 0.5) * size[1],
                ));
            }
        };
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|f| f.top_id == top_id)
        {
            if let Some(dm) = self.meshes.get(&geom::geom_key(&flat.geom)) {
                for p in dm.positions.chunks_exact(3) {
                    add(flat
                        .world
                        .transform_point3(DVec3::new(
                            f64::from(p[0]),
                            f64::from(p[1]),
                            f64::from(p[2]),
                        ))
                        .as_vec3());
                }
            }
        }
        for sk in crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|s| s.top_id == top_id)
        {
            for e in &sk.node.entities {
                for p in sample_entity(e, 24) {
                    add(sk
                        .world
                        .transform_point3(DVec3::new(p[0], p[1], 0.0))
                        .as_vec3());
                }
            }
        }
        rect.is_finite().then_some(rect)
    }
}
