//! 先選工具再點目標：待選狀態、草圖選面、文字定位、特徵點擊分派。

//! 「先選工具、再點目標」的待選流程。工具能不能直接開始由
//! `armed_ready` 依目前選取判斷；不能就進入待選並顯示提示，
//! 點選命中後由 `fire_armed` 或各 click 分派接手。
use super::state::Armed;
use crate::feature_ctrl::{FeatureKind, FeatureSession, face_text_span};
use crate::sketch_ctrl::SketchTool;
use crate::{App, PickFilter, SubSelection};
use doc::{SceneNode, mat_to_t};
use geom::sketch::sorted_unique_u32;
use geom::sketch_entities_sig;
use glam::{DMat4, DVec3, Vec3};
use viewport::subpick::{frame_from_face, pick_edge, pick_scene_solid, pick_vertex};

impl App {
    // ---------- 先選工具再點目標 ----------

    // 文字與草圖平面永遠回 false：錨點／平面必須由這次點擊的位置決定，
    // 用既有選取直接開始會落在面中心，不是使用者點的地方。
    fn armed_ready(&self, a: Armed) -> bool {
        let faces = matches!(&self.sub_sel, Some(SubSelection::Faces { .. }));
        let planar = matches!(
            &self.sub_sel,
            Some(SubSelection::Faces {
                last_planar: true,
                ..
            })
        );
        let region = matches!(&self.sub_sel, Some(SubSelection::SketchRegion { .. }))
            || self.session.selection.first().is_some_and(|id| {
                matches!(self.session.doc.find(id), Some(SceneNode::Sketch(sk))
                    if sk.face_contours.is_some() && a == Armed::Extrude
                        || self.sketch_regions.get(&sketch_entities_sig(&sk.entities)).is_some_and(|r| !r.is_empty()))
            });
        match a {
            Armed::Extrude => planar || region,
            Armed::PushPull => planar,
            Armed::Revolve => region,
            Armed::Fillet | Armed::Chamfer => {
                matches!(&self.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
            }
            Armed::EdgeTweak => {
                matches!(&self.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
                    || matches!(&self.sub_sel, Some(SubSelection::Vertex { .. }))
            }
            Armed::Shell => {
                faces
                    || (self.session.selection.len() == 1
                        && matches!(
                            self.session.doc.get(&self.session.selection[0]),
                            Some(SceneNode::Solid(_))
                        ))
            }
            // 文字錨點必須由點擊位置決定（不是面中心），已有面選取也不直接開始
            Armed::Text => false,
            // 草圖平面必須由點擊決定（點空白處就是水平面），不能用既有選取直接開始
            Armed::SketchPlane(_) => false,
        }
    }

    fn start_armed(&mut self, a: Armed) {
        self.input.armed = None;
        match a {
            Armed::Extrude | Armed::PushPull => self.start_extrude_action(),
            Armed::Revolve => self.start_revolve_action(),
            Armed::EdgeTweak => self.start_edge_tweak(),
            Armed::Fillet => self.start_edge_feature(false),
            Armed::Chamfer => self.start_edge_feature(true),
            Armed::Shell => self.start_shell(),
            // 理論上不會走到（armed_ready 永遠 false）；防禦性重新進入待定位
            Armed::Text => {
                self.input.armed = Some(Armed::Text);
                self.set_ok(Armed::Text.prompt(&self.i18n).to_owned());
            }
            Armed::SketchPlane(_) => {
                self.input.armed = Some(a);
                self.set_ok(a.prompt(&self.i18n).to_owned());
            }
        }
    }

    pub(crate) fn arm_or_start(&mut self, a: Armed) {
        if self.armed_ready(a) {
            self.start_armed(a);
            return;
        }
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.sub_sel = None;
        self.session.selection.clear();
        self.gizmo.cancel();
        self.chrome.nav = None;
        self.input.armed = Some(a);
        self.set_ok(a.prompt(&self.i18n).to_owned());
    }

    /// 場景點選之後：等待中的工具若已取得目標就開始。
    pub(crate) fn fire_armed(&mut self) {
        if let Some(a) = self.input.armed
            && self.armed_ready(a)
        {
            self.start_armed(a);
        }
    }

    pub(crate) fn effective_pick_filter(&self) -> PickFilter {
        match (
            self.input.armed,
            self.feature_session.as_ref().map(|f| &f.kind),
        ) {
            (Some(Armed::Fillet | Armed::Chamfer | Armed::EdgeTweak), _)
            | (
                _,
                Some(
                    FeatureKind::Fillet { .. }
                    | FeatureKind::Chamfer { .. }
                    | FeatureKind::EdgeTweak { .. },
                ),
            ) => PickFilter::Edge,
            (Some(Armed::PushPull | Armed::Shell | Armed::Text | Armed::SketchPlane(_)), _)
            | (_, Some(FeatureKind::Shell { .. } | FeatureKind::TextExtrude { .. })) => {
                PickFilter::Face
            }
            _ => self.pick_filter,
        }
    }

    // ---------- 草圖：先選面再開始 ----------

    /// 草圖待選面時點場景：點實體的平面就畫在那個面上（點位吸附面的角點、中點、圓心），
    /// 點空白處用目前選的預設平面（水平面、正面或側面），點曲面提示改點平面並維持待選。選好後進入草圖並套用 `tool`。
    pub(crate) fn sketch_plane_click(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        tool: SketchTool,
        now: f64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        let (t, host_id) = match hit {
            Some(hit) if hit.planar => {
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                let m = DMat4::from_cols_array(&frame_from_face(hit.point, hit.normal));
                (mat_to_t(m), Some(hit.solid_id))
            }
            Some(_) => {
                self.set_err(self.tr("err.sketch.need_plane").to_owned());
                return;
            }
            None => (
                Self::default_sketch_transform_for(self.input.sketch_plane),
                None,
            ),
        };
        self.input.armed = None;
        self.start_sketch_at(t, host_id, now);
        if let Some(s) = &mut self.sketch_session {
            s.cancel_step();
            s.tool = tool;
        }
    }

    // ---------- 文字：點面任意定位 ----------

    /// 射線與地面（Z = 0）的交點；平行或交點在背後回 `None`。
    fn ground_point(orig: Vec3, dir: Vec3) -> Option<Vec3> {
        if dir.z.abs() < 1e-6 {
            return None;
        }
        let t = -orig.z / dir.z;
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
        self.sketch_session = None;
        let mut fs = FeatureSession::new(FeatureKind::TextExtrude {
            t: mat_to_t(frame),
            host_id,
            anchor_world: anchor,
            normal_world: normal,
        });
        fs.apply_auto_text_height(span);
        self.feature_session = Some(fs);
        self.feature_preview = None;
    }

    /// 文字待定位時點場景：點平面以射線命中點為錨點開面板；
    /// 點空地落在地面（無 host）；點曲面提示改點平面，保持待定位。Esc 取消。
    pub(crate) fn text_place_click(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        match hit {
            Some(hit) if hit.planar => {
                // 錨點吸附面的角點、邊中點、圓心與面中心（和打孔一致）
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                self.input.armed = None;
                self.begin_text_at(
                    hit.point,
                    hit.normal,
                    Some(hit.solid_id),
                    Some((hit.face_min, hit.face_max)),
                );
            }
            Some(_) => {
                self.set_err(self.tr("err.feature.text_need_plane").to_owned());
            }
            None => match Self::ground_point(orig, dir) {
                Some(p) => {
                    self.input.armed = None;
                    self.begin_text_at(p, Vec3::Z, None, None);
                }
                None => {
                    self.set_err(self.tr("err.feature.text_need_plane").to_owned());
                }
            },
        }
    }

    /// 文字面板開啟中點場景：把錨點移到新點擊位置（平面命中點或地面），
    /// 字高若仍是自動預設則依新面尺寸重估；點曲面不移位並提示。
    fn text_reanchor_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        let (anchor, normal, host_id, face_bounds) = match hit {
            Some(hit) if hit.planar => {
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                (
                    hit.point,
                    hit.normal,
                    Some(hit.solid_id),
                    Some((hit.face_min, hit.face_max)),
                )
            }
            Some(_) => {
                self.set_err(self.tr("err.feature.text_need_plane").to_owned());
                return;
            }
            None => match Self::ground_point(orig, dir) {
                Some(p) => (p, Vec3::Z, None, None),
                None => return,
            },
        };
        let frame = DMat4::from_cols_array(&frame_from_face(anchor, normal));
        let span = face_bounds.map(|(mn, mx)| face_text_span(mn, mx, frame));
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        {
            let FeatureKind::TextExtrude {
                t,
                host_id: host,
                anchor_world,
                normal_world,
            } = &mut fs.kind
            else {
                return;
            };
            *t = mat_to_t(frame);
            *host = host_id;
            *anchor_world = anchor;
            *normal_world = normal;
        }
        fs.apply_auto_text_height(span);
    }

    /// 特徵編輯中點選場景：加選／取消同一實體的邊（圓角、倒角、微調）或開口面（薄殼）；
    /// 文字則是點面移位錨點。
    // 特徵編輯中的點擊總入口：先分流文字重定位與旋轉軸點選，
    // 其餘才依特徵種類挑邊／面，避免同一擊被兩個流程同時吃掉。
    pub(crate) fn feature_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        if self
            .feature_session
            .as_ref()
            .is_none_or(|f| f.verify_req_id.is_some())
        {
            return;
        }
        if matches!(
            self.feature_session.as_ref().map(|f| &f.kind),
            Some(FeatureKind::TextExtrude { .. })
        ) {
            self.text_reanchor_click(orig, dir, x, y, w, h);
            return;
        }
        if self.picking_revolve_axis() {
            self.revolve_axis_click(orig, dir, x, y, w, h);
            return;
        }
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(&self.camera, w, h, x, y, &targets, 7.5).map(|e| {
            (
                e.solid_id,
                e.top_id,
                e.edge_index,
                [e.point.x as f64, e.point.y as f64, e.point.z as f64],
                e.px_dist,
            )
        });
        let vertex = pick_vertex(&self.camera, w, h, x, y, &targets, 7.0)
            .map(|v| (v.solid_id, v.top_id, v.point, v.px_dist));
        let edge_px = edge.as_ref().map(|e| e.4);
        let face = pick_scene_solid(orig, dir, &targets);
        drop(targets);
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        match &mut fs.kind {
            FeatureKind::Fillet {
                solid_id, edges, ..
            }
            | FeatureKind::Chamfer {
                solid_id, edges, ..
            } => {
                let Some((sid, top_id, edge, point, _)) = edge.filter(|e| e.0 == *solid_id) else {
                    return;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if edges.len() > 1 => {
                        edges.remove(i);
                    }
                    Some(_) => return,
                    None => edges.push(edge),
                }
                *edges = sorted_unique_u32(std::mem::take(edges));
                self.sub_sel = Some(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges: edges.clone(),
                    points: vec![point],
                });
            }
            FeatureKind::EdgeTweak {
                solid_id,
                edges,
                points,
                world,
                ..
            } => {
                // 點端點：加選／取消該頂點（points 存實體局部座標）；
                // 點邊：加選／取消整條邊（點擊點只作浮動列錨點，不進 points）。
                // 點擊位置明顯靠近端點才算選端點，否則走選邊
                let vertex =
                    vertex.filter(|v| v.0 == *solid_id && edge_px.is_none_or(|ep| v.3 <= ep + 1.0));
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
                        Some(_) => return,
                        None => points.push(local),
                    }
                    self.sub_sel = Some(SubSelection::Vertex {
                        solid_id: sid,
                        top_id,
                        point: vp,
                    });
                    return;
                }
                let Some((sid, top_id, edge, point, _)) = edge.filter(|e| e.0 == *solid_id) else {
                    return;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if !(points.is_empty() && edges.len() == 1) => {
                        edges.remove(i);
                    }
                    Some(_) => return,
                    None => edges.push(edge),
                }
                self.sub_sel = Some(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges: edges.clone(),
                    points: vec![point],
                });
            }
            FeatureKind::Shell {
                solid_id, faces, ..
            } => {
                let Some(hit) = face.filter(|f| f.solid_id == *solid_id) else {
                    return;
                };
                match faces.iter().position(|f| *f == hit.face_index) {
                    Some(i) => {
                        faces.remove(i);
                    }
                    None => faces.push(hit.face_index),
                }
                self.sub_sel = Some(SubSelection::Faces {
                    solid_id: hit.solid_id,
                    faces: faces.clone(),
                    last_planar: hit.planar,
                    last_point: hit.face_center,
                    last_normal: hit.normal,
                });
            }
            _ => {}
        }
    }
}
