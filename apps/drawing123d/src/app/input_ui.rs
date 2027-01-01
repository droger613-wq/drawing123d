//! input adapter：組 InputCtx（input 狀態＋唯讀 core＋出口佇列），
//! 段落接縫依序執行出口。input 模組只碰自己狀態與 core，
//! 跨領域效果經出口回到 App，快捷鍵/拖曳/Undo 順序不變。
//! 對外入口名稱與簽名維持原樣（viewport/update/chrome 呼叫端不動）。

use doc::{SceneNode, mat_to_t};
use eframe::egui::{Context, Rect};
use geom::sketch::SketchSnapKind;
use glam::{DMat4, Vec3};
use session::Command;
use viewport::subpick::{SketchSnapHit, frame_from_face};
use viewport_egui::DragMods;

use crate::arrange_ctrl::Arrange;
use crate::feature_ctrl::{FeatureKind, RevolveAxisMode};
use crate::input::{
    ArrangeKind, Armed, FeatureClickStep, FeatureCore, FeaturePickCore, FeatureTag, InputCore,
    InputCtx, InputExit, ShortcutStep, SketchCore, SketchPlaneStep, TextPlaceStep,
};
use crate::sketch_ctrl::SketchTool;
use super::interact_ui::Cursor;
use super::state::{App, PickFilter};

impl App {
    /// 組 context 跑一段 input 邏輯，結束後依序執行出口。
    fn with_input_ctx<R>(
        &mut self,
        egui_ctx: Option<&Context>,
        f: impl FnOnce(&mut InputCtx<'_>) -> R,
    ) -> R {
        // 先把需要 &self 方法的值快照算好，再借 input 狀態（不相交欄位借用）。
        let scale_open = self.scale_panel_open();
        let arrange_hint = self.arrange_cursor_hint().map(str::to_owned);
        let explode_percent = self.explode_percent();
        let copy_series_open = self.copy_series_open();
        let anim_path_picking = self.anim_path_picking();
        let anim_role_picking = self.anim.role_picking();
        let gizmo_custom_pivot = self
            .gizmo
            .custom_pivot_for(&self.session.selection, self.doc_rev);
        let default_sketch_transform = self.sketch_plane_on_floor(self.input.sketch_plane);
        let sketch = self.sketch_session.as_ref().map(|ss| SketchCore {
            sketch_id: ss.sketch_id.clone(),
            tool: ss.tool,
            draft_pts: ss.draft_pts.clone(),
            hover_local: ss.hover_snap.as_ref().map(|h| h.local),
            drag_active: ss.drag_active(),
            cancel_step_would: ss.pending_dim.is_some()
                || ss.dim_first.is_some()
                || !ss.draft_pts.is_empty()
                || ss.offset_pending_id.is_some()
                || ss.tool != SketchTool::Select,
            hint: (ss.tool != SketchTool::Select)
                .then(|| ss.tool.hint(ss.hint_step(), &self.i18n).to_owned()),
        });
        let feature = self.feature_session.as_ref().map(|fs| {
            let (tag, revolve, pick) = match &fs.kind {
                FeatureKind::ExtrudeSketch { .. } | FeatureKind::ExtrudeLines { .. } => (FeatureTag::Extrude, None, None),
                FeatureKind::RevolveSketch {
                    sketch_id,
                    sketch_world,
                    ..
                } => (
                    FeatureTag::Revolve,
                    Some((sketch_id.clone(), *sketch_world)),
                    None,
                ),
                FeatureKind::FaceExtrude { .. } => (FeatureTag::FaceExtrude, None, None),
                FeatureKind::Fillet { solid_id, edges, .. } => (
                    FeatureTag::Fillet,
                    None,
                    Some(FeaturePickCore {
                        solid_id: solid_id.clone(),
                        edges: edges.clone(),
                        faces: Vec::new(),
                        points: Vec::new(),
                        world: DMat4::IDENTITY,
                    }),
                ),
                FeatureKind::Chamfer { solid_id, edges, .. } => (
                    FeatureTag::Chamfer,
                    None,
                    Some(FeaturePickCore {
                        solid_id: solid_id.clone(),
                        edges: edges.clone(),
                        faces: Vec::new(),
                        points: Vec::new(),
                        world: DMat4::IDENTITY,
                    }),
                ),
                FeatureKind::Shell { solid_id, faces, .. } => (
                    FeatureTag::Shell,
                    None,
                    Some(FeaturePickCore {
                        solid_id: solid_id.clone(),
                        edges: Vec::new(),
                        faces: faces.clone(),
                        points: Vec::new(),
                        world: DMat4::IDENTITY,
                    }),
                ),
                FeatureKind::EdgeTweak {
                    solid_id,
                    edges,
                    points,
                    world,
                    ..
                } => (
                    FeatureTag::EdgeTweak,
                    None,
                    Some(FeaturePickCore {
                        solid_id: solid_id.clone(),
                        edges: edges.clone(),
                        faces: Vec::new(),
                        points: points.clone(),
                        world: *world,
                    }),
                ),
                FeatureKind::TextExtrude { .. } => (FeatureTag::Text, None, None),
            };
            FeatureCore {
                tag,
                verify_pending: fs.verify_req_id.is_some(),
                revolve,
                pick,
            }
        });
        let arrange = self.arrange.as_ref().map(|a| match a {
            Arrange::Align { .. } => ArrangeKind::Align,
            Arrange::Snap { .. } => ArrangeKind::Snap,
            Arrange::Pattern(_) => ArrangeKind::Pattern,
            Arrange::Measure(_) => ArrangeKind::Measure,
            Arrange::Resize(_) => ArrangeKind::Resize,
            Arrange::Mesh(_) => ArrangeKind::Mesh,
            Arrange::Nurbs(_) => ArrangeKind::Nurbs,
        });
        let mut exits: Vec<InputExit> = Vec::new();
        let result = {
            let mut ctx = InputCtx {
                state: &mut self.input,
                core: InputCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    selection: &self.session.selection,
                    camera: &self.camera,
                    sub_sel: &self.sub_sel,
                    sketch_regions: &self.sketch_regions,
                    meshes: &self.meshes,
                    anim: &self.anim,
                    unit: self.session.doc.display_unit,
                    profile: self.profile,
                    doc_rev: self.doc_rev,
                    pick_filter: self.pick_filter,
                    help_open: self.chrome.help_open,
                    nav_open: self.chrome.nav.is_some(),
                    modal_dialog_open: self.svg_dialog.is_some()
                        || self.io.unit_dialog.is_some()
                        || self.io.step_import_dialog.is_some()
                        || self.io.export_format_dialog.is_some()
                        || self.chrome.shot_dialog_open(),
                    place_label_key: self.panels.place.as_ref().map(|p| p.kind.label_key()),
                    scale_open,
                    arrange,
                    arrange_hint,
                    sketch,
                    feature,
                    gizmo_enabled: self.gizmo.enabled,
                    copy_series: copy_series_open,
                    gizmo_dragging: self.gizmo.is_dragging(),
                    gizmo_prompt_open: self.gizmo.prompt.is_some(),
                    gizmo_custom_pivot,
                    // 建築CAD模式的材質是托盤的一區，不是浮動視窗，Esc 不該先關它
                    mat_picker_open: self.mat.picker.open && self.profile == crate::UiProfile::Industrial,
                    anim_path_picking,
                    anim_role_picking,
                    holes_armed: self.holes.armed,
                    shared_armed: self.shared.armed,
                    snap_enabled: self.snap.cfg.enabled,
                    snap_grid_step: self.snap.cfg.grid_step_mm,
                    explode_percent,
                    default_sketch_transform,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        self.apply_input_exits(egui_ctx, exits);
        result
    }

    // 出口逐一對應原來 input 內直接改 App 欄位/呼叫分派的那一行，
    // 順序即原執行順序；exec 仍走 App::exec（錄製守門/doc_rev 不變）。
    fn apply_input_exits(&mut self, egui_ctx: Option<&Context>, exits: Vec<InputExit>) {
        for exit in exits {
            match exit {
                InputExit::Exec(cmd) => self.exec(cmd),
                InputExit::ExecOk { cmd, ok_msg } => {
                    self.exec(cmd);
                    if !self.status_is_err() {
                        self.set_ok(ok_msg);
                    }
                }
                InputExit::ExecSketchWithConstraints {
                    sketch_id,
                    entities,
                    constraints,
                    msg,
                } => self.exec_sketch_entities_with_constraints(sketch_id, entities, constraints, msg),
                InputExit::SetOk(msg) => self.set_ok(msg),
                InputExit::SetErr(msg) => self.set_err(msg),
                InputExit::RunAct(act) => {
                    self.run_act(act, Rect::NOTHING, egui_ctx.expect("RunAct 出口需要 egui ctx"))
                }
                InputExit::FitAll { now } => {
                    self.fit_all(now);
                    egui_ctx.expect("FitAll 出口需要 egui ctx").request_repaint();
                }
                InputExit::SetHelpOpen(open) => self.chrome.help_open = open,
                InputExit::SetSelection(ids) => *self.selection_mut() = ids,
                InputExit::ClearSubSel => self.sub_sel = None,
                InputExit::SetSubSel(sel) => self.sub_sel = Some(sel),
                InputExit::ClearGizmoPrompt => self.gizmo.prompt = None,
                InputExit::GizmoCancel => self.gizmo.cancel(),
                InputExit::DisableGizmo => self.gizmo.enabled = false,
                InputExit::SetGizmoPrompt(prompt) => self.gizmo.prompt = Some(prompt),
                InputExit::SetCustomPivot(pivot) => self.gizmo.custom_pivot = Some(pivot),
                InputExit::ClearNav => self.chrome.nav = None,
                InputExit::CloseMatPicker => {
                    self.mat.picker.open = false;
                    self.mat.live_preview = None;
                }
                InputExit::ClearMatLivePreview => self.mat.live_preview = None,
                InputExit::CancelSharedHoleTool => {
                    self.cancel_shared_hole_tool();
                }
                InputExit::CancelHoleTool => {
                    self.cancel_hole_tool();
                }
                InputExit::StopAnimRolePicking => self.anim.physics_brush = None,
                InputExit::StopAnimPathPicking => {
                    if let Some(p) = self.anim.path.as_mut() {
                        p.picking = false;
                    }
                }
                InputExit::SketchDragCancel => {
                    if let Some(ss) = &mut self.sketch_session {
                        ss.drag_cancel();
                    }
                }
                InputExit::SketchCancelStep => {
                    if let Some(ss) = &mut self.sketch_session {
                        ss.cancel_step();
                    }
                }
                InputExit::ExitSketch => self.sketch_session = None,
                InputExit::SetSketchTool(tool) => {
                    if let Some(ss) = &mut self.sketch_session {
                        ss.set_tool(tool);
                    }
                }
                InputExit::SketchLock(axis) => self.sketch_lock(axis),
                InputExit::CopySeriesType(text) => self.copy_series_type(&text),
                InputExit::ExitFeature => {
                    self.feature_session = None;
                    self.feature_preview = None;
                    self.pending_verify = None;
                }
                InputExit::CommitFeature => self.commit_feature_session(),
                InputExit::FeatureTypeMain(text) => {
                    if let Some(fs) = &mut self.feature_session {
                        fs.type_into_main(&text);
                    }
                }
                InputExit::CancelArrange => self.arrange = None,
                InputExit::NurbsCommit => self.nurbs_commit(),
                InputExit::PatternCommit => self.pattern_commit(),
                InputExit::ResizeConfirm => self.resize_confirm(),
                InputExit::MeshEnter => self.mesh_enter(),
                InputExit::PatternType(text) => self.pattern_type(&text),
                InputExit::ClearForArm => {
                    self.sketch_session = None;
                    self.feature_session = None;
                    self.feature_preview = None;
                    self.pending_verify = None;
                    self.sub_sel = None;
                    self.selection_mut().clear();
                    self.gizmo.cancel();
                    self.chrome.nav = None;
                }
                InputExit::StartArmed(a) => match a {
                    Armed::Extrude | Armed::PushPull => self.start_extrude_action(),
                    Armed::Revolve => self.start_revolve_action(),
                    Armed::EdgeTweak => self.start_edge_tweak(),
                    Armed::Fillet => self.start_edge_feature(false),
                    Armed::Chamfer => self.start_edge_feature(true),
                    Armed::Shell => self.start_shell(),
                    // 文字/草圖平面在 input 內防禦性重新待選，不會走到這裡
                    Armed::Text
                    | Armed::SketchPlane(_)
                    | Armed::Erase
                    | Armed::Paint
                    | Armed::Opening(_)
                    | Armed::Stand(_)
                    | Armed::Component(_) => {}
                },
                InputExit::StartSketchAt {
                    t,
                    host_id,
                    now,
                    tool,
                } => {
                    self.start_sketch_at(t, host_id, now);
                    if let Some(s) = &mut self.sketch_session {
                        s.cancel_step();
                        s.tool = tool;
                    }
                }
                InputExit::SetTextFeature(fs) => {
                    self.sketch_session = None;
                    self.feature_session = Some(*fs);
                    self.feature_preview = None;
                }
                InputExit::TextReanchor {
                    anchor,
                    normal,
                    host_id,
                    span,
                } => {
                    let frame = DMat4::from_cols_array(&frame_from_face(anchor, normal));
                    if let Some(fs) = &mut self.feature_session
                        && let FeatureKind::TextExtrude {
                            t,
                            host_id: host,
                            anchor_world,
                            normal_world,
                        } = &mut fs.kind
                    {
                        *t = mat_to_t(frame);
                        *host = host_id;
                        *anchor_world = anchor;
                        *normal_world = normal;
                        fs.apply_auto_text_height(span);
                    }
                }
                InputExit::SetAxisHover(line) => {
                    if let Some(fs) = &mut self.feature_session {
                        fs.axis_hover = line;
                    }
                }
                InputExit::ClearHover => {
                    self.hovered_top_id = None;
                    self.hover_sub = None;
                }
                InputExit::SetCustomAxis(axis) => {
                    if let Some(fs) = &mut self.feature_session {
                        if let FeatureKind::RevolveSketch { custom_axis, .. } = &mut fs.kind {
                            *custom_axis = Some(axis);
                        }
                        fs.axis_mode = RevolveAxisMode::CustomEdge;
                    }
                }
                InputExit::SetFeatureEdges(edges) => {
                    if let Some(fs) = &mut self.feature_session {
                        match &mut fs.kind {
                            FeatureKind::Fillet { edges: e, .. }
                            | FeatureKind::Chamfer { edges: e, .. }
                            | FeatureKind::EdgeTweak { edges: e, .. } => *e = edges,
                            _ => {}
                        }
                    }
                }
                InputExit::SetFeaturePoints(points) => {
                    if let Some(fs) = &mut self.feature_session
                        && let FeatureKind::EdgeTweak { points: p, .. } = &mut fs.kind
                    {
                        *p = points;
                    }
                }
                InputExit::SetFeatureFaces(faces) => {
                    if let Some(fs) = &mut self.feature_session
                        && let FeatureKind::Shell { faces: f, .. } = &mut fs.kind
                    {
                        *f = faces;
                    }
                }
                InputExit::SketchDimCancel => {
                    if let Some(ss) = &mut self.sketch_session {
                        ss.cancel_step();
                    }
                }
                InputExit::SketchDimCommit {
                    sketch_id,
                    point,
                    at,
                } => {
                    if let Some(SceneNode::Sketch(sk)) = self.doc().find(&sketch_id).cloned() {
                        // 輸入值是精確座標：容差給 0，避免被吸到起點
                        let action = self.with_sketch_session_i18n(|ss, i18n| {
                            ss.hover_snap = Some(SketchSnapHit {
                                local: point,
                                world: at,
                                kind: SketchSnapKind::Free,
                            });
                            ss.on_click(&sk, 0.0, i18n, false)
                        });
                        if let Some(action) = action {
                            self.with_input_ctx(None, |ctx| {
                                ctx.apply_sketch_action(sketch_id, action)
                            });
                        }
                    }
                }
            }
        }
    }

    // ---------- 對外入口（名稱/簽名不變） ----------

    pub(crate) fn help_ui(&mut self, ctx: &Context, stage: Rect) {
        self.with_input_ctx(Some(ctx), |c| c.help_ui(ctx, stage));
    }

    pub(crate) fn input_overlays_ui(&mut self, ctx: &Context, stage: Rect) {
        // 標註標籤是 measure 領域，組合順序留在 adapter（同 chrome overlays 作法）
        self.annotation_labels_ui(ctx, stage);
        self.with_input_ctx(Some(ctx), |c| c.input_overlays_ui(ctx, stage));
    }

    pub(crate) fn remember_focus(&mut self, ctx: &Context) {
        self.with_input_ctx(Some(ctx), |c| c.remember_focus(ctx));
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        let step = self.with_input_ctx(Some(ctx), |c| c.handle_shortcuts(ctx));
        if let ShortcutStep::EnterSketchFinish(sid) = step
            && let Some(SceneNode::Sketch(sk)) = self.doc().find(&sid).cloned()
        {
            let action = self
                .with_sketch_session_i18n(|ss, i18n| ss.finish_open_chain(&sk, i18n));
            if let Some(action) = action {
                self.with_input_ctx(None, |c| c.apply_sketch_action(sid, action));
            }
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.with_input_ctx(None, |c| c.select_all());
    }

    pub(crate) fn arm_or_start(&mut self, a: Armed) {
        self.with_input_ctx(None, |c| c.arm_or_start(a));
    }

    pub(crate) fn fire_armed(&mut self) {
        self.with_input_ctx(None, |c| c.fire_armed());
    }

    pub(crate) fn effective_pick_filter(&mut self) -> PickFilter {
        self.with_input_ctx(None, |c| c.effective_pick_filter())
    }

    pub(crate) fn picking_revolve_axis(&mut self) -> bool {
        self.with_input_ctx(None, |c| c.picking_revolve_axis())
    }

    pub(crate) fn revolve_axis_hover(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        self.with_input_ctx(None, |c| c.revolve_axis_hover(orig, dir, x, y, w, h));
    }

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
        let step = self.with_input_ctx(None, |c| c.sketch_plane_pick(orig, dir, tool, now));
        if let SketchPlaneStep::Planar(hit) = step {
            let hit = self.snap_hit_to_face(hit, x, y, w, h);
            self.with_input_ctx(None, |c| c.sketch_plane_finish(hit, tool, now));
        }
    }

    pub(crate) fn text_place_click(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let step = self.with_input_ctx(None, |c| c.text_place_pick(orig, dir));
        if let TextPlaceStep::Planar(hit) = step {
            let hit = self.snap_hit_to_face(hit, x, y, w, h);
            self.with_input_ctx(None, |c| c.text_place_finish(hit));
        }
    }

    pub(crate) fn feature_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let step = self.with_input_ctx(None, |c| c.feature_click_begin(orig, dir, x, y, w, h));
        if let FeatureClickStep::TextPlanar(hit) = step {
            let hit = self.snap_hit_to_face(hit, x, y, w, h);
            self.with_input_ctx(None, |c| c.text_reanchor_finish(hit));
        }
    }

    pub(crate) fn exec_gizmo(&mut self, cmd: Command) {
        let (cmd, op, keep_pivot, shift) = self.with_input_ctx(None, |c| c.exec_gizmo_plan(cmd));
        self.exec(cmd);
        let status_err = self.status_is_err();
        let doc_rev = self.doc_rev;
        let selection = self.selection().clone();
        self.with_input_ctx(None, |c| {
            c.exec_gizmo_finish(op, keep_pivot, shift, status_err, doc_rev, selection)
        });
    }

    pub(crate) fn screen_rect_of(&mut self, top_id: &str, size: [f32; 2]) -> Option<Rect> {
        self.with_input_ctx(None, |c| c.screen_rect_of(top_id, size))
    }

    // 拖拉接管順序即優先權：NURBS／縮放／草圖拖曳先問，
    // 都不接管才走一般框選與物體拖移，避免編輯模式被場景拖拉搶走。
    pub(crate) fn scene_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32, additive: bool) {
        let cursor = Cursor { x, y, w, h };
        if self.figure_rig_drag_start(cursor) || self.figure_motion_drag_start(cursor) || self.places_drag_start(cursor) || self.interact_drag_start(cursor) || self.erase_drag_start(x, y, w, h) || self.paint_drag_start(cursor) {
            return;
        }
        if self.nurbs_edit_active() {
            self.nurbs_drag_start(x, y, w, h);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_drag_start(x, y, w, h);
            return;
        }
        // v0.18 Stage 5：草圖模式 Select 工具下的拖曳（端點／本體），命中就接管。
        if let Some((sid, local, tol)) =
            self.with_input_ctx(None, |c| c.sketch_drag_start_params(x, y, w, h))
        {
            let entities = match self.doc().find(&sid) {
                Some(SceneNode::Sketch(sk)) => sk.entities.clone(),
                _ => Vec::new(),
            };
            if self
                .sketch_session
                .as_mut()
                .is_some_and(|ss| ss.drag_start(&entities, local, tol))
            {
                return;
            }
        }
        self.with_input_ctx(None, |c| c.scene_drag_start_pick(x, y, w, h, additive));
    }

    pub(crate) fn scene_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, mods: DragMods) {
        let alt = mods.alt;
        let cursor = Cursor { x, y, w, h };
        if self.figure_rig_drag_move(cursor) || self.figure_motion_drag_move(cursor) || self.places_drag_move(cursor, mods) || self.interact_drag_move(cursor, mods) || self.erase_drag_move(x, y, w, h) || self.paint_drag_move(cursor) {
            return;
        }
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
            if let Some((cons, local, world, wpp)) =
                self.with_input_ctx(None, |c| c.sketch_drag_move_params(x, y, w, h))
            {
                let toast = self.with_sketch_session_i18n(|ss, i18n| {
                    ss.drag_move(&cons, local, world, wpp, alt, i18n)
                });
                if let Some(Some(msg)) = toast {
                    self.set_err(msg);
                }
            }
            return;
        }
        self.with_input_ctx(None, |c| c.scene_drag_move_scene(x, y, w, h, mods));
    }

    pub(crate) fn scene_drag_end(&mut self) {
        if self.figure_rig_drag_end() || self.figure_motion_drag_end() || self.places_drag_end() || self.interact_drag_end() || self.erase_drag_end() || self.paint_drag_end() {
            return;
        }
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
            if let Some((sid, cons)) = self.with_input_ctx(None, |c| c.sketch_drag_end_params()) {
                let end = self.with_sketch_session_i18n(|ss, i18n| ss.drag_end(&cons, i18n));
                if let Some(end) = end {
                    self.with_input_ctx(None, |c| c.sketch_drag_end_apply(sid, end));
                }
            }
            return;
        }
        self.resize_drag_end();
        self.with_input_ctx(None, |c| c.scene_drag_end_scene());
    }
}

#[cfg(test)]
mod shortcut_tests;
