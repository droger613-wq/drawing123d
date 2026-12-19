//! 中央視口面板：組裝渲染參數、處理視口事件；回傳視口矩形與 gizmo 資訊給浮動面板。

use doc::{Doc, SceneNode, mat_to_t, t_to_mat};
use drawing123d_engine::direct::{KernelWorker, WorkerDone, WorkerTask};
use eframe::egui;
use geom::sketch::{sample_entity, sorted_unique_u32, tangent_edge_chain, tangent_face_chain};
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, Geom, LengthUnit, MaterialSpec, SketchEntity,
    SketchRegion, Transform, WeldedMesh, encode_mesh_b64, export_pairs, geom_key, hash_bytes,
    hash_text, sketch_entities_sig,
};
use glam::{DMat4, DVec3, Vec3};
use session::{Command, Session};
use crate::sketch_ctrl::{
    SketchClickAction, SketchSession, SketchTool, SketchUiAction, constraint_badges,
};
use std::collections::{HashMap, HashSet};
use viewport::gizmo::gizmo_scale;
use viewport::subpick::{
    SketchPickKind, SketchPickTarget, SolidPickTarget, edge_world_ends, edge_world_segments,
    face_triangle_positions, frame_from_face, pick_edge, pick_scene_solid, pick_sketch,
    pick_vertex, selection_anchor,
};
use viewport_egui::{
    DimOverlay, FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment, ViewportEvent,
    ViewportParams, init_gpu_viewport, show_viewport,
};
use viewport_gpu::{GizmoDrawState, RenderInstance};
use crate::arrange_ctrl;
use crate::input;
use super::state::{App, PickFilter, SubSelection, HoverSub};
use super::settings::{snap_labels};

impl App {
    /// 中央視口：事件分派（點選/拖曳/快捷動作）都在這裡收尾，
    /// 回傳視口矩形與 gizmo 資訊給浮動面板定位，不要改成全域狀態。
    pub(crate) fn viewport_panel(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
    ) -> (Option<egui::Rect>, Option<(Vec3, f32)>) {
        let mut result = (None, None);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                result = self.viewport_panel_body(ctx, ui);
            });
        result
    }

    // CentralPanel closure 只負責把結果帶出；本體與事件分派拆開，
    // 讓準備資料（show）與事件收尾（event）各自可讀、順序不變。
    fn viewport_panel_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
    ) -> (Option<egui::Rect>, Option<(Vec3, f32)>) {
        let rect = ui.available_rect_before_wrap();
        self.last_vp_aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
        let (events, gizmo_draw_info, base_center) = self.viewport_show(ui, rect);
        self.draw_face_snap_label(ui, rect);
        self.draw_sketch_plane_chooser(ui, rect);
        for ev in events {
            self.viewport_event(ctx, ev, base_center);
        }
        (Some(rect), gizmo_draw_info)
    }

    fn viewport_show(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
    ) -> (Vec<ViewportEvent>, Option<(Vec3, f32)>, Vec3) {
        let (gizmo_draw, gizmo_draw_info, base_center, gizmo_center, g_scale) =
            self.viewport_gizmo_draw(rect.height());
        let ppp = ui.ctx().pixels_per_point();
        self.vp_px = (
            (rect.width() * ppp).round().max(0.0) as u32,
            (rect.height() * ppp).round().max(0.0) as u32,
        );
        let (
            instances, snap_hit, dim_overlay, feature_arrow, feature_arrow_dragging,
            face_highlights, sketch_fills, thick_lines, point_markers, dim_overlays,
            sketch_snap_hit, crosshair_cursor,
        ) = self.viewport_frame_data(rect, gizmo_center, g_scale);
        let events = show_viewport(
            ui,
            &mut self.camera,
            ViewportParams {
                rect,
                mode: self.display_mode,
                show_grid: self.show_grid,
                exposure: self.render_exposure,
                environment: self.render_env,
                background: self.render_bg,
                ssao: self.render_ssao,
                instances,
                meshes: &self.meshes,
                uploaded: &mut self.uploaded_gpu,
                gizmo: gizmo_draw,
                gizmo_dragging: self.gizmo.is_dragging(),
                face_highlights,
                sketch_fills,
                thick_lines,
                point_markers,
                feature_arrow,
                feature_arrow_dragging,
                snap_hit: snap_hit.as_ref(),
                sketch_snap_hit: sketch_snap_hit.as_ref(),
                dim_overlay,
                dim_overlays: &dim_overlays,
                crosshair_cursor,
                nav: self.chrome.nav,
                home_tip: self.i18n.t("tool.view_home.tip"),
                snap_labels: snap_labels(&self.i18n),
                cube_tip: self.i18n.t("tool.viewcube.tip"),
                // 順序與 viewport::VIEWCUBE_FACES 的 index 相同
                capture: self.chrome.take_shot_request(),
                cube_labels: [
                    self.i18n.t("panel.viewcube.right"),
                    self.i18n.t("panel.viewcube.left"),
                    self.i18n.t("panel.viewcube.back"),
                    self.i18n.t("panel.viewcube.front"),
                    self.i18n.t("panel.viewcube.top"),
                    self.i18n.t("panel.viewcube.bottom"),
                ],
            },
        );
        (events, gizmo_draw_info, base_center)
    }

    fn viewport_gizmo_draw(
        &self,
        rect_height: f32,
    ) -> (Option<GizmoDrawState>, Option<(Vec3, f32)>, Vec3, Vec3, f32) {
        let mut gizmo_draw_info = None;
        let gizmo_visible = self.gizmo.enabled
            && self.arrange.is_none()
            && !self.input.moving_objects()
            && !self.session.selection.is_empty()
            && self.sketch_session.is_none()
            && self.feature_session.is_none()
            && !self.anim.previewing;
        let base_center = self.gizmo_base_center();
        let gizmo_center = self.gizmo.gizmo_center_with_drag(base_center);
        let g_scale = gizmo_scale(&self.camera, gizmo_center, rect_height);
        let gizmo_draw = gizmo_visible.then_some(GizmoDrawState {
            visible: true,
            mode: self.gizmo.mode,
            center: gizmo_center,
            scale: g_scale,
            hover: self.gizmo.hover,
            active: self.gizmo.active_handle(),
        });
        if gizmo_visible {
            gizmo_draw_info = Some((gizmo_center, g_scale));
        }
        (gizmo_draw, gizmo_draw_info, base_center, gizmo_center, g_scale)
    }

    fn viewport_frame_data(
        &mut self,
        rect: egui::Rect,
        gizmo_center: Vec3,
        g_scale: f32,
    ) -> (
        Vec<RenderInstance>, Option<viewport::snap::SnapHit>, Option<DimOverlay>,
        Vec<viewport_gpu::FeatureArrowDraw>, bool, Vec<FaceHighlight>,
        Vec<SketchFillOverlay>, Vec<ThickLineSegment>, Vec<PointMarker>,
        Vec<DimOverlay>, Option<viewport::subpick::SketchSnapHit>, bool,
    ) {
        // 連續圖輸出中：只畫模型、材質與光線，不畫選取、懸停與提示
        let frames_active = self.frames_job.is_some();
        let mut instances = self.build_render_instances();
        if frames_active {
            for inst in &mut instances {
                inst.selected = false;
                inst.hovered = false;
            }
        } else {
            instances.extend(self.place_preview_instance());
        }
        let snap_hit = self
            .gizmo
            .drag
            .as_ref()
            .and_then(|d| d.snap_hit.clone())
            .filter(|_| !frames_active);
        let dim_overlay = self
            .gizmo
            .dim_overlay(gizmo_center, g_scale, &self.i18n, self.unit())
            .filter(|_| !frames_active);
        let feature_arrow = self
            .feature_session
            .as_ref()
            .map(|fs| fs.arrow_draws(&self.camera, rect.height()))
            .unwrap_or_default();
        let feature_arrow_dragging = self
            .feature_session
            .as_ref()
            .is_some_and(|fs| fs.arrow_dragging);
        let (mut face_highlights, sketch_fills, thick_lines, mut point_markers, mut dim_overlays) =
            self.build_overlays(rect.height());
        if frames_active {
            face_highlights.clear();
            point_markers.clear();
            dim_overlays.clear();
        }
        let sketch_snap_hit = self
            .sketch_session
            .as_ref()
            .and_then(|s| s.hover_snap.clone());
        let crosshair_cursor = self.holes.armed
            || self.anim_path_picking()
            || self.shared.armed
            || self.panels.place.is_some()
            || matches!(self.arrange, Some(arrange_ctrl::Arrange::Measure(_)))
            || self
                .sketch_session
                .as_ref()
                .is_some_and(|s| s.tool != SketchTool::Select);
        (
            instances, snap_hit, dim_overlay, feature_arrow, feature_arrow_dragging,
            face_highlights, sketch_fills, thick_lines, point_markers, dim_overlays,
            sketch_snap_hit, crosshair_cursor,
        )
    }

    // 事件分派順序即優先序：特徵箭頭與 gizmo 先於一般 hover/click，
    // 分組 helper 只收自己那組 variant（兜底 unreachable）。
    fn viewport_event(&mut self, ctx: &egui::Context, ev: ViewportEvent, base_center: Vec3) {
        match ev {
            ViewportEvent::FeatureArrowHover(..)
            | ViewportEvent::FeatureArrowPress { .. }
            | ViewportEvent::FeatureArrowDragMove { .. }
            | ViewportEvent::FeatureArrowDragEnd => {
                self.viewport_event_feature_arrow(ctx, ev)
            }
            ViewportEvent::GizmoHover(..)
            | ViewportEvent::GizmoPress { .. }
            | ViewportEvent::GizmoDragMove { .. }
            | ViewportEvent::GizmoDragEnd => self.viewport_event_gizmo(ev, base_center),
            ViewportEvent::SceneDragStart {
                local_x,
                local_y,
                width,
                height,
                additive,
            } => {
                self.scene_drag_start(local_x, local_y, width, height, additive);
            }
            ViewportEvent::SceneDragMove {
                local_x,
                local_y,
                width,
                height,
                alt,
            } => {
                self.scene_drag_move(local_x, local_y, width, height, alt);
            }
            ViewportEvent::SceneDragEnd => self.scene_drag_end(),
            ViewportEvent::HoverMove { local_x, local_y, width, height } => {
                self.viewport_hover_move(ctx, local_x, local_y, width, height)
            }
            ViewportEvent::HoverLeave => self.viewport_hover_leave(),
            ViewportEvent::DoubleClicked { .. }
                if self.panels.place.is_some() || self.arrange.is_some() => {}
            ViewportEvent::DoubleClicked { local_x, local_y, width, height } => {
                self.viewport_double_click(ctx, local_x, local_y, width, height)
            }
            ViewportEvent::Clicked { local_x, local_y, width, height, shift } => {
                self.viewport_click(ctx, local_x, local_y, width, height, shift)
            }
        }
    }

    fn viewport_event_feature_arrow(&mut self, ctx: &egui::Context, ev: ViewportEvent) {
        match ev {
            ViewportEvent::FeatureArrowHover(hit) => {
                if let Some(fs) = &mut self.feature_session {
                    fs.arrow_hovered = hit;
                }
            }
            ViewportEvent::FeatureArrowPress {
                axis,
                local_x,
                local_y,
                width,
                height,
            } => {
                if let Some(fs) = &mut self.feature_session {
                    fs.begin_arrow_drag(
                        &self.camera,
                        local_x,
                        local_y,
                        width,
                        height,
                        axis,
                    );
                }
            }
            ViewportEvent::FeatureArrowDragMove {
                local_x,
                local_y,
                width,
                height,
            } => {
                let snap_step = if ctx.input(|i| i.modifiers.alt) {
                    0.0
                } else {
                    1.0
                };
                if let Some(fs) = &mut self.feature_session {
                    fs.update_arrow_drag(
                        &self.camera,
                        local_x,
                        local_y,
                        width,
                        height,
                        snap_step,
                    );
                }
            }
            ViewportEvent::FeatureArrowDragEnd => {
                if let Some(fs) = &mut self.feature_session {
                    fs.end_arrow_drag();
                }
            }
            _ => unreachable!("viewport_event_feature_arrow 只收特徵箭頭事件"),
        }
    }

    fn viewport_event_gizmo(&mut self, ev: ViewportEvent, base_center: Vec3) {
        match ev {
            ViewportEvent::GizmoHover(h) => {
                self.gizmo.hover = h;
                if h.is_some() {
                    self.hovered_top_id = None;
                }
            }
            ViewportEvent::GizmoPress { handle, local_x, local_y, width, height } => {
                self.viewport_gizmo_press(handle, local_x, local_y, width, height, base_center)
            }
            ViewportEvent::GizmoDragMove { local_x, local_y, width, height, alt } => {
                self.viewport_gizmo_drag_move(local_x, local_y, width, height, alt)
            }
            ViewportEvent::GizmoDragEnd => {
                self.face_snap_hover = None;
                if let Some(cmd) = self.gizmo.end_drag(self.doc_rev) {
                    self.exec_gizmo(cmd);
                }
            }
            _ => unreachable!("viewport_event_gizmo 只收 gizmo 事件"),
        }
    }

    fn viewport_gizmo_press(
        &mut self,
        handle: viewport::gizmo::GizmoHandle,
        local_x: f32, local_y: f32, width: f32, height: f32,
        base_center: Vec3,
    ) {
        let ids = self.session.selection.clone();
        let bbox = self.bbox_for_ids(Some(&ids));
        let mut base_transforms = HashMap::new();
        for id in &ids {
            if let Some(n) = self.session.doc.get(id) {
                base_transforms.insert(id.clone(), n.transform().clone());
            }
        }
        self.gizmo.begin_drag(
            handle,
            &self.camera,
            DVec3::new(
                base_center.x as f64,
                base_center.y as f64,
                base_center.z as f64,
            ),
            bbox,
            local_x,
            local_y,
            width,
            height,
            ids.clone(),
            base_transforms,
        );
        if matches!(
            handle,
            viewport::gizmo::GizmoHandle::Move(_)
                | viewport::gizmo::GizmoHandle::Plane(_)
        ) {
            let (src, dst) = self.gizmo_snap_sets(&ids);
            self.gizmo.set_snap_sets(src, dst);
        }
    }

    fn viewport_gizmo_drag_move(
        &mut self,
        local_x: f32, local_y: f32, width: f32, height: f32,
        alt: bool,
    ) {
        let pivot_drag =
            self.gizmo.drag.as_ref().is_some_and(|d| {
                d.handle == viewport::gizmo::GizmoHandle::Pivot
            });
        let drag_ids = self.gizmo.dragging_top_ids();
        let candidates: Vec<(DMat4, &DisplayMesh)> = crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|f| !drag_ids.contains(f.top_id))
            .filter_map(|f| {
                self.meshes.get(&geom_key(&f.geom)).map(|dm| (f.world, dm))
            })
            .collect();
        self.gizmo.update_drag(
            &self.camera,
            local_x,
            local_y,
            width,
            height,
            alt,
            &self.snap_cfg,
            &candidates,
        );
        drop(candidates);
        if pivot_drag {
            let (orig, dir) =
                self.camera.ray_from_screen(local_x, local_y, width, height);
            let target = self.pivot_drag_point(
                orig, dir, local_x, local_y, width, height, alt,
            );
            self.gizmo.set_pivot_target(target.map(|p| p.as_dvec3()));
        } else {
            // 移動時吸到其他物體的特徵點：標出吸到的點
            self.face_snap_hover =
                self.gizmo.drag.as_ref().and_then(|d| d.feature_snap);
        }
    }

    fn viewport_hover_move(
        &mut self,
        ctx: &egui::Context,
        local_x: f32, local_y: f32, width: f32, height: f32,
    ) {
        self.input.pointer_on_stage = true;
        let pick_filter = self.effective_pick_filter();
        let (orig, dir) =
            self.camera.ray_from_screen(local_x, local_y, width, height);
        let alt_no_snap = ctx.input(|i| i.modifiers.alt);
        self.face_snap_hover = None;
        // 草圖模式下，實體面的特徵點要先算好（內部有快取），下面才能一併交給草圖吸附
        let solid_snaps =
            match self.sketch_session.as_ref().map(|ss| ss.sketch_id.clone()) {
                Some(id) => self.sketch_solid_snaps(&id),
                None => Vec::new(),
            };
        if self.panels.place.is_some() {
            self.place_hover(orig, dir, alt_no_snap);
            self.hovered_top_id = None;
            self.hover_sub = None;
        } else if self.arrange.is_some() {
            self.arrange_hover(orig, dir, local_x, local_y, width, height);
        } else if self.picking_revolve_axis() {
            self.revolve_axis_hover(orig, dir, local_x, local_y, width, height);
        } else if self.face_snap_hover_wanted() && self.sketch_session.is_none()
        {
            self.face_snap_hover_update(
                orig, dir, local_x, local_y, width, height,
            );
        } else if let Some(ss) = &mut self.sketch_session {
            // v0.18 Stage 5：拖曳中不更新 hover，免得 hover_snap 蓋掉拖曳位置。
            if !ss.drag_active()
                && let Some(SceneNode::Sketch(sk)) =
                    self.session.doc.find(&ss.sketch_id).cloned()
                && let Some(world) = self.session.doc.world_of(&ss.sketch_id)
            {
                let origin_w = world.transform_point3(DVec3::ZERO).as_vec3();
                let wpp = self.camera.world_per_px(origin_w, height);
                ss.update_hover(
                    orig,
                    dir,
                    world,
                    &sk.entities,
                    wpp,
                    alt_no_snap,
                    &solid_snaps,
                );
                self.hovered_top_id = None;
                self.hover_sub = None;
            }
        } else {
            self.viewport_hover_pick(orig, dir, pick_filter, local_x, local_y, width, height);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_hover_pick(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        pick_filter: PickFilter,
        local_x: f32, local_y: f32, width: f32, height: f32,
    ) {
        let solids = self.collect_solid_pick_targets();
        let sketches = self.collect_sketch_pick_targets();
        let solid_hit = pick_scene_solid(orig, dir, &solids);
        let sketch_hit = pick_sketch(
            orig,
            dir,
            |p| self.camera.world_per_px(p, height),
            &sketches,
        );
        let prefer_sketch = sketch_hit.as_ref().is_some_and(|sh| {
            solid_hit
                .as_ref()
                .is_none_or(|so| sh.distance <= so.distance + 0.8)
        });
        let (next_top, next_sub) = if prefer_sketch && let Some(sh) = sketch_hit {
            viewport_hover_sketch_sub(sh)
        } else {
            self.viewport_hover_solid_sub(
                orig, pick_filter, local_x, local_y, width, height, &solids, solid_hit,
            )
        };
    self.hovered_top_id = next_top;
    self.hover_sub = next_sub;
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_hover_solid_sub(
        &self,
        orig: Vec3,
        pick_filter: PickFilter,
        local_x: f32, local_y: f32, width: f32, height: f32,
        solids: &[SolidPickTarget<'_>],
        solid_hit: Option<viewport::PickHit>,
    ) -> (Option<String>, Option<HoverSub>) {
        let v_hit = matches!(
            pick_filter,
            PickFilter::Auto | PickFilter::Vertex
        )
        .then(|| {
            pick_vertex(
                &self.camera,
                width,
                height,
                local_x,
                local_y,
                &solids,
                7.0,
            )
        })
        .flatten();
        let e_hit = matches!(
            pick_filter,
            PickFilter::Auto | PickFilter::Edge
        )
        .then(|| {
            pick_edge(
                &self.camera,
                width,
                height,
                local_x,
                local_y,
                &solids,
                7.5,
            )
        })
        .flatten();

        if let Some(vp) = v_hit
            && (pick_filter == PickFilter::Vertex
                || solid_hit.as_ref().is_none_or(|so| {
                    (vp.point - orig).length() <= so.distance + 2.5
                }))
        {
            (
                Some(vp.top_id),
                Some(HoverSub::Vertex { point: vp.point }),
            )
        } else if let Some(ep) = e_hit
            && (pick_filter == PickFilter::Edge
                || solid_hit.as_ref().is_none_or(|so| {
                    (ep.point - orig).length() <= so.distance + 2.5
                }))
        {
            (
                Some(ep.top_id),
                Some(HoverSub::Edge {
                    solid_id: ep.solid_id,
                    edge: ep.edge_index,
                }),
            )
        } else if let Some(so) = solid_hit {
            let sub = (pick_filter != PickFilter::Solid).then_some(
                HoverSub::Face {
                    solid_id: so.solid_id,
                    face: so.face_index,
                },
            );
            (Some(so.top_id), sub)
        } else {
            (None, None)
        }
    }

    fn viewport_hover_leave(&mut self) {
        self.input.pointer_on_stage = false;
        self.place_leave();
        self.arrange_leave();
        self.face_snap_hover = None;
        if let Some(fs) = &mut self.feature_session {
            fs.axis_hover = None;
        }
        self.hovered_top_id = None;
        self.hover_sub = None;
    }

    fn viewport_double_click(
        &mut self,
        ctx: &egui::Context,
        local_x: f32, local_y: f32, width: f32, height: f32,
    ) {
        let pick_filter = self.effective_pick_filter();
        let now_sec = ctx.input(|i| i.time);
        if self.sketch_session.is_some() {
            self.viewport_double_click_sketch();
        } else {
            self.viewport_double_click_pick(pick_filter, now_sec, local_x, local_y, width, height);
        }
    }

    fn viewport_double_click_sketch(&mut self) {
        if let Some(ss) = &mut self.sketch_session {
            if let Some(SceneNode::Sketch(sk)) =
                self.session.doc.find(&ss.sketch_id).cloned()
            {
                match ss.finish_open_chain(&sk, &self.i18n) {
                    SketchClickAction::UpdateEntities(entities, msg) => {
                        let sid = ss.sketch_id.clone();
                        self.exec(Command::SetSketchEntities {
                            id: sid,
                            entities,
                        });
                        self.set_ok(msg);
                    }
                    SketchClickAction::Msg(m) => self.set_ok(m),
                    _ => {}
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_double_click_pick(
        &mut self,
        pick_filter: PickFilter,
        now_sec: f64,
        local_x: f32, local_y: f32, width: f32, height: f32,
    ) {
        let (orig, dir) =
            self.camera.ray_from_screen(local_x, local_y, width, height);
        let solids = self.collect_solid_pick_targets();
        let sketches = self.collect_sketch_pick_targets();
        if !self.viewport_double_click_edge(
            pick_filter, local_x, local_y, width, height, &solids,
        ) {
        if let Some(sh) = pick_sketch(
            orig,
            dir,
            |p| self.camera.world_per_px(p, height),
            &sketches,
        ) {
            self.enter_sketch_by_id(&sh.sketch_id, now_sec);
        } else if let Some(so) = pick_scene_solid(orig, dir, &solids)
            && let Some(SceneNode::Solid(sol)) =
                self.session.doc.find(&so.solid_id)
            && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
        {
            // 雙擊曲面展開相切面鏈
            let chain = tangent_face_chain(dm, so.face_index, 0.05);
            self.session.selection = vec![so.top_id.clone()];
            self.sub_sel = Some(SubSelection::Faces {
                solid_id: so.solid_id,
                faces: chain.clone(),
                last_planar: so.planar,
                last_point: so.face_center,
                last_normal: so.normal,
            });
            self.set_ok(self.tr_args(
                "msg.select.tangent_faces",
                &[("count", &chain.len().to_string())],
            ));
        }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_double_click_edge(
        &mut self,
        pick_filter: PickFilter,
        local_x: f32, local_y: f32, width: f32, height: f32,
        solids: &[SolidPickTarget<'_>],
    ) -> bool {
        if let Some(ep) =
            matches!(pick_filter, PickFilter::Auto | PickFilter::Edge)
                .then(|| {
                    pick_edge(
                        &self.camera,
                        width,
                        height,
                        local_x,
                        local_y,
                        &solids,
                        7.5,
                    )
                })
                .flatten()
            && let Some(SceneNode::Solid(sol)) =
                self.session.doc.find(&ep.solid_id)
            && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
            && let Some(world) = self.session.doc.world_of(&ep.solid_id)
        {
            // 雙擊邊線展開相切邊鏈
            let chain = tangent_edge_chain(dm, ep.edge_index, 0.05);
            let points: Vec<geom::Vec3> = chain
                .iter()
                .filter_map(|&ei| {
                    edge_world_ends(dm, ei, world.as_mat4()).map(
                        |(_, _, m)| [m.x as f64, m.y as f64, m.z as f64],
                    )
                })
                .collect();
            self.session.selection = vec![ep.top_id.clone()];
            self.sub_sel = Some(SubSelection::Edges {
                solid_id: ep.solid_id,
                top_id: ep.top_id,
                edges: chain.clone(),
                points,
            });
            self.set_ok(self.tr_args(
                "msg.select.tangent_edges",
                &[("count", &chain.len().to_string())],
            ));
            true
        } else {
            false
        }
    }

    fn viewport_click(
        &mut self,
        ctx: &egui::Context,
        local_x: f32, local_y: f32, width: f32, height: f32,
        shift: bool,
    ) {
        let pick_filter = self.effective_pick_filter();
        // 視口事件的 shift 已含 Shift 與 Ctrl；這裡再補 Mac 的 Cmd，一樣當成加選
        let ctrl = ctx.input(|i| i.modifiers.command);
        let (orig, dir) =
            self.camera.ray_from_screen(local_x, local_y, width, height);
        if self.panels.place.is_some() {
            self.place_hover(orig, dir, ctx.input(|i| i.modifiers.alt));
            self.place_commit();
        } else if self.arrange.is_some() {
            self.arrange_click(orig, dir, local_x, local_y, width, height);
        } else if self.feature_session.is_some() {
            self.feature_click(orig, dir, local_x, local_y, width, height);
        } else if self.sketch_session.is_some() {
            self.viewport_click_sketch(orig, dir, height, shift, ctrl);
        } else if let Some(input::Armed::SketchPlane(tool)) = self.input.armed {
            // 草圖待選面：點實體的平面或空白處（水平面）後才進入草圖
            self.sketch_plane_click(
                orig,
                dir,
                tool,
                ctx.input(|i| i.time),
                local_x,
                local_y,
                width,
                height,
            );
        } else if self.input.armed == Some(input::Armed::Text) {
            // 文字待定位：點平面以命中點為錨點開面板（點空地落地面）
            self.text_place_click(orig, dir, local_x, local_y, width, height);
        } else if self.anim_path_picking() {
            // 動畫沿路徑移動：點草圖線段加入路徑
            self.anim_path_pick(orig, dir, height);
        } else if self.shared.armed {
            // 共用孔待挖：點實體／Instance 的面就用草圖外型挖洞
            // （fallback 拾取：同面連打不必等新網格算完）
            let solids = self.collect_solid_pick_targets_fallback(true);
            match pick_scene_solid(orig, dir, &solids) {
                Some(hit) => {
                    let hit = self
                        .snap_hit_to_face(hit, local_x, local_y, width, height);
                    self.shared_hole_click(hit)
                }
                None => {
                    self.set_err(self.tr("err.shared.need_face").to_owned())
                }
            }
        } else if self.holes.armed {
            // 打孔工具：點 Instance 的面就打孔，不走一般選取
            let solids = self.collect_solid_pick_targets_fallback(true);
            match pick_scene_solid(orig, dir, &solids) {
                Some(hit) => {
                    let hit = self
                        .snap_hit_to_face(hit, local_x, local_y, width, height);
                    self.hole_click(hit)
                }
                None => self.set_err(self.tr("err.holes.need_face").to_owned()),
            }
        } else {
            self.viewport_click_select(
                orig, dir, pick_filter, local_x, local_y, width, height, shift, ctrl,
            );
        }
    }

    // 草圖點擊先算出 SketchClickAction 再交給動作分派，
    // 避免 ss 借用與 exec 的 &mut self 在同一段交錯。
    fn viewport_click_sketch(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        height: f32,
        shift: bool,
        ctrl: bool,
    ) {
        if let Some(ss) = &mut self.sketch_session {
            let sid = ss.sketch_id.clone();
            let wpp = self
                .session
                .doc
                .world_of(&sid)
                .map(|w| {
                    self.camera.world_per_px(
                        w.transform_point3(DVec3::ZERO).as_vec3(),
                        height,
                    )
                })
                .unwrap_or(0.5);
            if ss.tool == SketchTool::Project {
                let solids = self.collect_solid_pick_targets();
                if let Some(hit) = pick_scene_solid(orig, dir, &solids)
                    && let Some(SceneNode::Solid(sol)) =
                        self.session.doc.find(&hit.solid_id)
                    && let Some(solid_w) =
                        self.session.doc.world_of(&hit.solid_id)
                    && let Some(sk_w) = self.session.doc.world_of(&sid)
                {
                    // matrix 將實體局部座標轉換至草圖局部平面
                    let rel = (sk_w.inverse() * solid_w).to_cols_array();
                    self.worker.submit(WorkerTask::ProjectFace {
                        sketch_id: sid,
                        geom: sol.geom.clone(),
                        face: hit.face_index,
                        matrix: rel,
                    });
                    self.set_ok(self.tr("msg.project.running").to_owned());
                } else {
                    self.set_err(self.tr("err.project.need_face").to_owned());
                }
        } else if let Some(SceneNode::Sketch(sk)) =
            self.session.doc.find(&sid).cloned()
        {
            let action = ss.on_click(&sk, wpp, &self.i18n, shift || ctrl);
            self.viewport_sketch_click_action(sid, action);
        }
        }
    }

    fn viewport_sketch_click_action(&mut self, sid: String, action: SketchClickAction) {
        match action {
            SketchClickAction::UpdateEntities(entities, msg) => {
                self.exec(Command::SetSketchEntities {
                    id: sid,
                    entities,
                });
                self.set_ok(msg);
            }
            SketchClickAction::UpdateEntitiesWithConstraints(
                entities,
                constraints,
                msg,
            ) => {
                // 先寫圖元，再逐條發 AddConstraint（走 session.execute 才能逐條收錯誤，
                // 其餘記帳比照 exec：成功加 doc_rev、失敗 force_resync）。
                match self.session.execute(Command::SetSketchEntities {
                    id: sid.clone(),
                    entities,
                }) {
                    Ok(_) => {
                        self.doc_rev = self.doc_rev.wrapping_add(1);
                        self.gizmo.prompt = None;
                        let mut failed: Option<String> = None;
                        for c in constraints {
                            match self.session.execute(
                                Command::AddConstraint {
                                    sketch_id: sid.clone(),
                                    constraint: c,
                                },
                            ) {
                                Ok(_) => {
                                    self.doc_rev =
                                        self.doc_rev.wrapping_add(1)
                                }
                                Err(e) => {
                                    if failed.is_none() {
                                        failed = Some(e);
                                    }
                                }
                            }
                        }
                        match failed {
                            None => self.set_ok(msg),
                            Some(e) => self.set_err(e),
                        }
                    }
                    Err(e) => {
                        self.inspector.force_resync();
                        self.set_err(e);
                    }
                }
            }
            SketchClickAction::Msg(m) => self.set_ok(m),
            SketchClickAction::Err(e) => self.set_err(e),
            SketchClickAction::None
            | SketchClickAction::RequestProjectFace => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_click_select(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        pick_filter: PickFilter,
        local_x: f32, local_y: f32, width: f32, height: f32,
        shift: bool,
        ctrl: bool,
    ) {
        self.picked_hole = None;
        let solids = self.collect_solid_pick_targets();
        let sketches = self.collect_sketch_pick_targets();
        let solid_hit = pick_scene_solid(orig, dir, &solids);
        let sketch_hit = pick_sketch(
            orig,
            dir,
            |p| self.camera.world_per_px(p, height),
            &sketches,
        );
        let prefer_sketch = sketch_hit.as_ref().is_some_and(|sh| {
            solid_hit
                .as_ref()
                .is_none_or(|so| sh.distance <= so.distance + 0.8)
        });

        if prefer_sketch && let Some(sh) = sketch_hit {
            self.viewport_click_sketch_hit(sh, shift);
        } else {
            self.viewport_click_solid_hit(
                orig, pick_filter, local_x, local_y, width, height, shift, ctrl,
                &solids, solid_hit,
            );
        }
        self.fire_armed();
    }

    fn viewport_click_sketch_hit(
        &mut self,
        sh: viewport::subpick::SketchPickHit,
        shift: bool,
    ) {
            self.toggle_select(&sh.top_id, shift);
            match sh.kind {
                SketchPickKind::Region(ri) => {
                    if let Some(SceneNode::Sketch(sk)) =
                        self.session.doc.find(&sh.sketch_id)
                        && let Some(reg) = self
                            .sketch_regions
                            .get(&sketch_entities_sig(&sk.entities))
                            .and_then(|rs| rs.get(ri))
                    {
                        self.sub_sel = Some(SubSelection::SketchRegion {
                            sketch_id: sh.sketch_id,
                            point: reg.point,
                        });
                        self.set_ok(self.tr_args(
                            "msg.sketch.region_selected",
                            &[("area", &format!("{:.1}", reg.area))],
                        ));
                    }
                }
                SketchPickKind::Entity(_) => {
                    self.sub_sel = None;
                }
            }
    }

    #[allow(clippy::too_many_arguments)]
    fn viewport_click_solid_hit(
        &mut self, orig: Vec3, pick_filter: PickFilter,
        local_x: f32, local_y: f32, width: f32, height: f32,
        shift: bool, ctrl: bool,
        solids: &[SolidPickTarget<'_>],
        solid_hit: Option<viewport::PickHit>,
    ) {
            let v_hit = matches!(
                pick_filter,
                PickFilter::Auto | PickFilter::Vertex
            )
            .then(|| {
                pick_vertex(
                    &self.camera,
                    width,
                    height,
                    local_x,
                    local_y,
                    &solids,
                    7.0,
                )
            })
            .flatten();
            let e_hit =
                matches!(pick_filter, PickFilter::Auto | PickFilter::Edge)
                    .then(|| {
                        pick_edge(
                            &self.camera,
                            width,
                            height,
                            local_x,
                            local_y,
                            &solids,
                            7.5,
                        )
                    })
                    .flatten();

            // 螺紋孔：點孔壁／盲孔底選那顆孔（孔口邊仍走邊選取）
            let hole_hit =
                (pick_filter == PickFilter::Auto && !shift && !ctrl)
                    .then(|| {
                        solid_hit.as_ref().and_then(|so| {
                            self.pick_hole(
                                so,
                                self.camera.world_per_px(so.point, height),
                            )
                        })
                    })
                    .flatten();

            if let Some(ph) = hole_hit {
                self.select_picked_hole(ph);
            } else if let Some(vp) = v_hit
        } else if let Some(vp) = v_hit
            && (pick_filter == PickFilter::Vertex
                || solid_hit.as_ref().is_none_or(|so| {
                    (vp.point - orig).length() <= so.distance + 2.5
                }))
        {
            self.viewport_click_vertex_hit(vp);
        } else if let Some(ep) = e_hit
            && (pick_filter == PickFilter::Edge
                || solid_hit.as_ref().is_none_or(|so| {
                    (ep.point - orig).length() <= so.distance + 2.5
                }))
        {
            self.viewport_click_edge_hit(ep, shift);
            } else if let Some(so) = solid_hit {
                self.click_solid_hit(so, pick_filter, shift, ctrl);
            } else if !shift && !ctrl {
                self.session.selection.clear();
                self.clear_selected_instance();
                self.sub_sel = None;
                self.gizmo.cancel();
                self.mat_live_preview = None;
            }
    }

    fn viewport_click_vertex_hit(&mut self, vp: viewport::subpick::VertexPick) {
            && (pick_filter == PickFilter::Vertex
                || solid_hit.as_ref().is_none_or(|so| {
                    (vp.point - orig).length() <= so.distance + 2.5
                }))
        {
            self.toggle_select(&vp.top_id, false);
            self.sub_sel = Some(SubSelection::Vertex {
                solid_id: vp.solid_id,
                top_id: vp.top_id,
                point: vp.point,
            });
            self.set_ok(self.tr_args(
                "msg.select.vertex",
                &[
                    ("x", &format!("{:.1}", vp.point.x)),
                    ("y", &format!("{:.1}", vp.point.y)),
                    ("z", &format!("{:.1}", vp.point.z)),
                ],
            ));
    }

    fn viewport_click_edge_hit(&mut self, ep: viewport::subpick::EdgePick, shift: bool) {
            let p3 = [
                ep.point.x as f64,
                ep.point.y as f64,
                ep.point.z as f64,
            ];
            if shift
                && let Some(SubSelection::Edges {
                    solid_id,
                    top_id,
                    edges,
                    points,
                }) = &mut self.sub_sel
                && *solid_id == ep.solid_id
            {
                if let Some(pos) =
                    edges.iter().position(|x| *x == ep.edge_index)
                {
                    edges.remove(pos);
                    if pos < points.len() {
                        points.remove(pos);
                    }
                } else {
                    edges.push(ep.edge_index);
                    points.push(p3);
                }
                let sorted = sorted_unique_u32(std::mem::take(edges));
                let msg = self.i18n.t_args(
                    "msg.select.edges",
                    &[("count", &sorted.len().to_string())],
                );
                *edges = sorted;
                let _ = top_id;
                self.set_ok(msg);
            } else {
                self.toggle_select(&ep.top_id, false);
                self.sub_sel = Some(SubSelection::Edges {
                    solid_id: ep.solid_id,
                    top_id: ep.top_id,
                    edges: vec![ep.edge_index],
                    points: vec![p3],
                });
                self.set_ok(self.tr_args(
                    "msg.select.edge",
                    &[("index", &ep.edge_index.to_string())],
                ));
            }
    }
}

fn viewport_hover_sketch_sub(
    sh: viewport::subpick::SketchPickHit,
) -> (Option<String>, Option<HoverSub>) {
        let sub = match sh.kind {
            SketchPickKind::Region(_) => {
                Some(HoverSub::SketchRegion {
                    sketch_id: sh.sketch_id,
                    point: [
                        sh.local_point.x as f64,
                        sh.local_point.y as f64,
                    ],
                })
            }
            SketchPickKind::Entity(_) => Some(HoverSub::Sketch {
                sketch_id: sh.sketch_id,
            }),
        };
        (Some(sh.top_id), sub)
}
