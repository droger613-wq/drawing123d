//! 先選工具再點目標：待選狀態、草圖選面、文字定位、特徵點擊分派。

//! 「先選工具、再點目標」的待選流程。工具能不能直接開始由
//! `armed_ready` 依目前選取判斷；不能就進入待選並顯示提示，
//! 點選命中後由 `fire_armed` 或各 click 分派接手。
use super::context::{
    FeatureClickStep, FeatureTag, InputCtx, InputExit, SketchPlaneStep, TextPlaceStep,
};
use super::state::Armed;
use crate::app::extrude_lines::open_sketch;
use crate::feature_ctrl::{FeatureSession, face_text_span};
use crate::sketch_ctrl::SketchTool;
use crate::{PickFilter, SubSelection, UiProfile};
use doc::{SceneNode, mat_to_t};
use geom::sketch::sorted_unique_u32;
use glam::{DMat4, DVec3, Vec3};
use viewport::PickHit;
use viewport::subpick::{frame_from_face, pick_edge, pick_scene_solid, pick_vertex};

impl InputCtx<'_> {
    // ---------- 先選工具再點目標 ----------

    // 文字與草圖平面永遠回 false：錨點／平面必須由這次點擊的位置決定，
    // 用既有選取直接開始會落在面中心，不是使用者點的地方。
    fn armed_ready(&self, a: Armed) -> bool {
        let faces = matches!(self.core.sub_sel, Some(SubSelection::Faces { .. }));
        let planar = matches!(
            self.core.sub_sel,
            Some(SubSelection::Faces {
                last_planar: true,
                ..
            })
        );
        let region = matches!(self.core.sub_sel, Some(SubSelection::SketchRegion { .. }))
            || self.selection().first().is_some_and(|id| {
                matches!(self.doc().find(id), Some(SceneNode::Sketch(sk))
                    if sk.face_contours.is_some() && a == Armed::Extrude
                        || self.core.sketch_regions.get(&sk.region_sig()).is_some_and(|r| !r.is_empty()))
            });
        let lines = matches!(self.core.sub_sel, Some(SubSelection::SketchLines { .. }))
            || self.selection().first().is_some_and(|id| {
                matches!(self.doc().find(id), Some(SceneNode::Sketch(sk)) if open_sketch(sk, self.core.sketch_regions))
            });
        match a {
            Armed::Extrude => planar || region || lines,
            // 建築CAD模式的推拉不分草圖區域或實體平面，畫完矩形就能直接拉
            Armed::PushPull => planar || ((region || lines) && self.core.profile == UiProfile::Architectural),
            Armed::Revolve => region,
            Armed::Fillet | Armed::Chamfer => {
                matches!(self.core.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
            }
            Armed::EdgeTweak => {
                matches!(self.core.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
                    || matches!(self.core.sub_sel, Some(SubSelection::Vertex { .. }))
            }
            Armed::Shell => {
                faces
                    || (self.selection().len() == 1
                        && matches!(
                            self.doc().get(&self.selection()[0]),
                            Some(SceneNode::Solid(_))
                        ))
            }
            // 文字錨點必須由點擊位置決定（不是面中心），已有面選取也不直接開始
            Armed::Text => false,
            // 草圖平面必須由點擊決定（點空白處就是水平面），不能用既有選取直接開始
            Armed::SketchPlane(_) => false,
            Armed::Erase | Armed::Paint | Armed::Opening(_) | Armed::Stand(_) | Armed::Component(_) => false,
        }
    }

    fn start_armed(&mut self, a: Armed) {
        match a {
            // 理論上不會走到（armed_ready 永遠 false）；防禦性重新進入待定位
            Armed::Text
            | Armed::SketchPlane(_)
            | Armed::Erase
            | Armed::Paint
            | Armed::Opening(_)
            | Armed::Stand(_)
            | Armed::Component(_) => {
                self.state.armed = Some(a);
                self.queue_set_ok(a.prompt(self.core.profile, self.i18n()).to_owned());
            }
            _ => {
                self.state.armed = None;
                self.queue(InputExit::StartArmed(a));
            }
        }
    }

    pub(crate) fn arm_or_start(&mut self, a: Armed) {
        if self.armed_ready(a) {
            self.start_armed(a);
            return;
        }
        self.queue(InputExit::ClearForArm);
        self.state.armed = Some(a);
        self.queue_set_ok(a.prompt(self.core.profile, self.i18n()).to_owned());
    }

    /// 場景點選之後：等待中的工具若已取得目標就開始。
    pub(crate) fn fire_armed(&mut self) {
        if let Some(a) = self.state.armed
            && self.armed_ready(a)
        {
            self.start_armed(a);
        }
    }

    pub(crate) fn effective_pick_filter(&self) -> PickFilter {
        match (
            self.state.armed,
            self.core.feature.as_ref().map(|f| f.tag),
        ) {
            (Some(Armed::Fillet | Armed::Chamfer | Armed::EdgeTweak), _)
            | (_, Some(FeatureTag::Fillet | FeatureTag::Chamfer | FeatureTag::EdgeTweak)) => {
                PickFilter::Edge
            }
            (Some(Armed::Erase | Armed::Paint | Armed::Opening(_) | Armed::Stand(_) | Armed::Component(_)), _) => PickFilter::Solid,
            (Some(Armed::PushPull | Armed::Shell | Armed::Text | Armed::SketchPlane(_)), _)
            | (_, Some(FeatureTag::Shell | FeatureTag::Text)) => PickFilter::Face,
            _ => self.core.pick_filter,
        }
    }

    // ---------- 草圖：先選面再開始 ----------

    /// 草圖待選面時點場景：點實體的平面就畫在那個面上（點位吸附面的角點、中點、圓心），
    /// 點空白處用目前選的預設平面（水平面、正面或側面），點曲面提示改點平面並維持待選。選好後進入草圖並套用 `tool`。
    pub(crate) fn sketch_plane_pick(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        tool: SketchTool,
        now: f64,
    ) -> SketchPlaneStep {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        match hit {
            // 平面命中先交 adapter 做面吸附，再回來 finish
            Some(hit) if hit.planar => SketchPlaneStep::Planar(hit),
            Some(_) => {
                self.queue_set_err(self.tr("err.sketch.need_plane").to_owned());
                SketchPlaneStep::Done
            }
            None => {
                self.state.armed = None;
                self.queue(InputExit::StartSketchAt {
                    t: self.core.default_sketch_transform.clone(),
                    host_id: None,
                    now,
                    tool,
                });
                SketchPlaneStep::Done
            }
        }
    }

    pub(crate) fn sketch_plane_finish(&mut self, hit: PickHit, tool: SketchTool, now: f64) {
        let m = DMat4::from_cols_array(&frame_from_face(hit.point, hit.normal));
        self.state.armed = None;
        self.queue(InputExit::StartSketchAt {
            t: mat_to_t(m),
            host_id: Some(hit.solid_id),
            now,
            tool,
        });
    }

    // ---------- 文字：點面任意定位 ----------

    /// 目前樓層的地面高度；不分樓層時是 0。
    fn floor_z(&self) -> f32 {
        self.core.default_sketch_transform.p[2] as f32
    }

    /// 射線與地面（Z = `floor`）的交點；平行或交點在背後回 `None`。
    pub(crate) fn ground_point(orig: Vec3, dir: Vec3, floor: f32) -> Option<Vec3> {
        if dir.z.abs() < 1e-6 {
            return None;
        }
        let t = (floor - orig.z) / dir.z;
        (t > 0.0 && t.is_finite()).then(|| orig + dir * t)
    }

    /// 在錨點開文字面板：錨點是文字中心（輪廓以原點為中心），
    /// 座標系由面法向決定；有 host 面時依面尺寸估算預設字高。
    fn begin_text_at(
        &mut self,
        anchor: Vec3,
        normal: Vec3,
        host_id: Option<String>,
        face_bounds: Option<(Vec3, Vec3)>,
    ) {
        let frame = DMat4::from_cols_array(&frame_from_face(anchor, normal));
        let span = face_bounds.map(|(mn, mx)| face_text_span(mn, mx, frame));
        let mut fs = FeatureSession::new(crate::feature_ctrl::FeatureKind::TextExtrude {
            t: mat_to_t(frame),
            host_id,
            anchor_world: anchor,
            normal_world: normal,
        });
        fs.apply_auto_text_height(span);
        self.queue(InputExit::SetTextFeature(Box::new(fs)));
    }

    /// 文字待定位時點場景：點平面以射線命中點為錨點開面板；
    /// 點空地落在地面（無 host）；點曲面提示改點平面，保持待定位。Esc 取消。
    pub(crate) fn text_place_pick(&mut self, orig: Vec3, dir: Vec3) -> TextPlaceStep {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        match hit {
            // 錨點吸附面的角點、邊中點、圓心與面中心（和打孔一致，adapter 吸附）
            Some(hit) if hit.planar => TextPlaceStep::Planar(hit),
            Some(_) => {
                self.queue_set_err(self.tr("err.feature.text_need_plane").to_owned());
                TextPlaceStep::Done
            }
            None => match Self::ground_point(orig, dir, self.floor_z()) {
                Some(p) => {
                    self.state.armed = None;
                    self.begin_text_at(p, Vec3::Z, None, None);
                    TextPlaceStep::Done
                }
                None => {
                    self.queue_set_err(self.tr("err.feature.text_need_plane").to_owned());
                    TextPlaceStep::Done
                }
            },
        }
    }

    pub(crate) fn text_place_finish(&mut self, hit: PickHit) {
        self.state.armed = None;
        self.begin_text_at(
            hit.point,
            hit.normal,
            Some(hit.solid_id),
            Some((hit.face_min, hit.face_max)),
        );
    }

    /// 文字面板開啟中點場景：把錨點移到新點擊位置（平面命中點或地面），
    /// 字高若仍是自動預設則依新面尺寸重估；點曲面不移位並提示。
    fn text_reanchor_pick(&mut self, orig: Vec3, dir: Vec3) -> FeatureClickStep {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        match hit {
            Some(hit) if hit.planar => FeatureClickStep::TextPlanar(hit),
            Some(_) => {
                self.queue_set_err(self.tr("err.feature.text_need_plane").to_owned());
                FeatureClickStep::Done
            }
            None => match Self::ground_point(orig, dir, self.floor_z()) {
                Some(p) => {
                    self.queue(InputExit::TextReanchor {
                        anchor: p,
                        normal: Vec3::Z,
                        host_id: None,
                        span: None,
                    });
                    FeatureClickStep::Done
                }
                None => FeatureClickStep::Done,
            },
        }
    }

    pub(crate) fn text_reanchor_finish(&mut self, hit: PickHit) {
        let frame = DMat4::from_cols_array(&frame_from_face(hit.point, hit.normal));
        let span = Some(face_text_span(hit.face_min, hit.face_max, frame));
        self.queue(InputExit::TextReanchor {
            anchor: hit.point,
            normal: hit.normal,
            host_id: Some(hit.solid_id),
            span,
        });
    }

    /// 特徵編輯中點選場景：加選／取消同一實體的邊（圓角、倒角、微調）或開口面（薄殼）；
    /// 文字則是點面移位錨點。
    // 特徵編輯中的點擊總入口：先分流文字重定位與旋轉軸點選，
    // 其餘才依特徵種類挑邊／面，避免同一擊被兩個流程同時吃掉。
    pub(crate) fn feature_click_begin(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> FeatureClickStep {
        let Some(feature) = &self.core.feature else {
            return FeatureClickStep::Done;
        };
        if feature.verify_pending {
            return FeatureClickStep::Done;
        }
        let tag = feature.tag;
        let pick = feature.pick.clone();
        if tag == FeatureTag::Text {
            return self.text_reanchor_pick(orig, dir);
        }
        if self.picking_revolve_axis() {
            self.revolve_axis_click(orig, dir, x, y, w, h);
            return FeatureClickStep::Done;
        }
        let Some(pick) = pick else {
            return FeatureClickStep::Done;
        };
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(self.core.camera, w, h, x, y, &targets, 7.5).map(|e| {
            (
                e.solid_id,
                e.top_id,
                e.edge_index,
                [e.point.x as f64, e.point.y as f64, e.point.z as f64],
                e.px_dist,
            )
        });
        let vertex = pick_vertex(self.core.camera, w, h, x, y, &targets, 7.0)
            .map(|v| (v.solid_id, v.top_id, v.point, v.px_dist));
        let edge_px = edge.as_ref().map(|e| e.4);
        let face = pick_scene_solid(orig, dir, &targets);
        drop(targets);
        match tag {
            FeatureTag::Fillet | FeatureTag::Chamfer => {
                let mut edges = pick.edges;
                let Some((sid, top_id, edge, point, _)) =
                    edge.filter(|e| e.0 == pick.solid_id)
                else {
                    return FeatureClickStep::Done;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if edges.len() > 1 => {
                        edges.remove(i);
                    }
                    Some(_) => return FeatureClickStep::Done,
                    None => edges.push(edge),
                }
                let edges = sorted_unique_u32(edges);
                self.queue(InputExit::SetFeatureEdges(edges.clone()));
                self.queue(InputExit::SetSubSel(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges,
                    points: vec![point],
                }));
            }
            FeatureTag::EdgeTweak => {
                let mut edges = pick.edges;
                let mut points = pick.points;
                let world = pick.world;
                // 點端點：加選／取消該頂點（points 存實體局部座標）；
                // 點邊：加選／取消整條邊（點擊點只作浮動列錨點，不進 points）。
                // 點擊位置明顯靠近端點才算選端點，否則走選邊
                let vertex =
                    vertex.filter(|v| v.0 == pick.solid_id && edge_px.is_none_or(|ep| v.3 <= ep + 1.0));
                if let Some((sid, top_id, vp, _)) = vertex {
                    let local = world
                        .inverse()
                        .transform_point3(DVec3::new(vp.x as f64, vp.y as f64, vp.z as f64))
                        .to_array();
                    match points
                        .iter()
                        .position(|p| (0..3).all(|i| (p[i] - local[i]).abs() < 1e-6))
                    {
                        Some(i) if !(edges.is_empty() && points.len() == 1) => {
                            points.remove(i);
                        }
                        Some(_) => return FeatureClickStep::Done,
                        None => points.push(local),
                    }
                    self.queue(InputExit::SetFeaturePoints(points));
                    self.queue(InputExit::SetSubSel(SubSelection::Vertex {
                        solid_id: sid,
                        top_id,
                        point: vp,
                    }));
                    return FeatureClickStep::Done;
                }
                let Some((sid, top_id, edge, point, _)) =
                    edge.filter(|e| e.0 == pick.solid_id)
                else {
                    return FeatureClickStep::Done;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if !(points.is_empty() && edges.len() == 1) => {
                        edges.remove(i);
                    }
                    Some(_) => return FeatureClickStep::Done,
                    None => edges.push(edge),
                }
                self.queue(InputExit::SetFeatureEdges(edges.clone()));
                self.queue(InputExit::SetSubSel(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges,
                    points: vec![point],
                }));
            }
            FeatureTag::Shell => {
                let mut faces = pick.faces;
                let Some(hit) = face.filter(|f| f.solid_id == pick.solid_id) else {
                    return FeatureClickStep::Done;
                };
                match faces.iter().position(|f| *f == hit.face_index) {
                    Some(i) => {
                        faces.remove(i);
                    }
                    None => faces.push(hit.face_index),
                }
                self.queue(InputExit::SetFeatureFaces(faces.clone()));
                self.queue(InputExit::SetSubSel(SubSelection::Faces {
                    solid_id: hit.solid_id,
                    faces,
                    last_planar: hit.planar,
                    last_point: hit.face_center,
                    last_normal: hit.normal,
                }));
            }
            _ => {}
        }
        FeatureClickStep::Done
    }
}
