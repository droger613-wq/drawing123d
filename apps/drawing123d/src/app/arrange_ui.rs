//! 全部 Arrange 工具的 adapter：App 是 composition root，負責
//! 蒸餾唯讀 core、借出 arrange 狀態，並依序排空 ArrangeExit
//! （跨域效果在此落地）；入口名稱／簽名與解耦前相同。
//! `App.arrange` 欄位本批不收緊：anim_ctrl／import2d／face_snap／
//! chrome actions 等尚未解耦的模組仍直接讀寫它，收緊要等那些組
//! 轉完（同 anim／chrome 先例）。

use eframe::egui::{Context, Rect};
use glam::{DMat4, Vec3};
use ui_kit::icons::Icons;
use viewport_egui::{FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment};

use super::state::App;
use crate::arrange_ctrl::{Arrange, ArrangeCore, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::pattern_ctrl::PatKind;
use drawing123d_engine::direct::WorkerTask;
use session::Command;

// adapter 是唯一能碰 App 欄位的地方：蒸餾 core、借出狀態、
// 排空出口。入口名稱維持不變，呼叫端不需跟著改。
impl App {
    fn arrange_core(&self) -> ArrangeCore<'_> {
        ArrangeCore {
            doc: &self.session.doc,
            selection: &self.session.selection,
            i18n: &self.i18n,
            unit: self.unit(),
            unit_rev: self.unit_rev(),
            doc_rev: self.doc_rev,
            camera: &self.camera,
            meshes: &self.meshes,
            anim: &self.anim,
            explode_percent: self.explode_percent(),
            last_mesh_key: &self.last_mesh_key,
            snap_enabled: self.snap.cfg.enabled,
            snap_step: self.snap.cfg.grid_step_mm,
            sketch_regions: &self.sketch_regions,
            pending_verify: self.pending_verify.is_some(),
            session_active: self.sketch_session.is_some()
                || self.feature_session.is_some()
                || self.panels.place.is_some()
                || self.input.armed.is_some(),
        }
    }

    fn arrange_view(&self) -> ArrangeView<'_> {
        ArrangeView { arrange: &self.arrange, core: self.arrange_core(), annotation_prefs: &self.annotation_prefs }
    }

    fn with_arrange_ctx<R>(&mut self, f: impl FnOnce(&mut ArrangeCtx<'_>) -> R) -> R {
        // core 逐欄位組裝（不用 arrange_core() 整體借用），才能與
        // &mut self.arrange 並存（disjoint field borrow）。
        let (unit, unit_rev, explode_percent) = (self.unit(), self.unit_rev(), self.explode_percent());
        let session_active = self.sketch_session.is_some()
            || self.feature_session.is_some()
            || self.panels.place.is_some()
            || self.input.armed.is_some();
        let core = ArrangeCore {
            doc: &self.session.doc,
            selection: &self.session.selection,
            i18n: &self.i18n,
            unit,
            unit_rev,
            doc_rev: self.doc_rev,
            camera: &self.camera,
            meshes: &self.meshes,
            anim: &self.anim,
            explode_percent,
            last_mesh_key: &self.last_mesh_key,
            snap_enabled: self.snap.cfg.enabled,
            snap_step: self.snap.cfg.grid_step_mm,
            session_active,
            sketch_regions: &self.sketch_regions,
            pending_verify: self.pending_verify.is_some(),
        };
        let mut exits: Vec<ArrangeExit> = Vec::new();
        let result = {
            let mut ctx = ArrangeCtx {
            arrange: &mut self.arrange,
            core,
            exits: &mut exits,
            annotation_prefs: &mut self.annotation_prefs,
            next_req_id: &mut self.next_req_id,
        };
            f(&mut ctx)
        };
        // 出口依序執行，與解耦前的執行順序一致。
        for exit in exits {
            match exit {
                ArrangeExit::SetOk(msg) => self.set_ok(msg),
                ArrangeExit::SetErr(msg) => self.set_err(msg),
                ArrangeExit::Exec(cmd) => self.exec(cmd),
                ArrangeExit::ExecThenOk(cmd, msg) => {
                    self.exec_world_resize(cmd);
                    if !self.status_is_err() {
                        self.set_ok(msg);
                    }
                }
                ArrangeExit::CreateSketch { t, entities, constrain, now_sec } => {
                    self.exec(Command::AddSketches { sketches: vec![(t, entities)], constrain });
                    self.enter_new_sketch(now_sec);
                }
                ArrangeExit::CreateLoftSketches { sketches, constrain } => {
                    self.exec(Command::AddSketches { sketches, constrain });
                    if !self.status_is_err() {
                        self.toggle_nurbs(NurbsKind::Loft);
                    }
                }
                ArrangeExit::Enter(tool) => self.enter_arrange(tool),
                ArrangeExit::ClearHover => {
                    self.hovered_top_id = None;
                    self.hover_sub = None;
                }
                ArrangeExit::HoverTop(top) => self.hovered_top_id = top,
                ArrangeExit::ClearHoverSub => self.hover_sub = None,
                ArrangeExit::FaceSnapHover(snap) => self.face_snap_hover = snap,
                ArrangeExit::SetSelection(ids) => *self.selection_mut() = ids,
                ArrangeExit::InsertMesh(key, mesh) => {
                    self.meshes.insert(key, mesh);
                }
                ArrangeExit::NurbsGc => {
                    let keep = match &self.arrange {
                        Some(Arrange::Nurbs(t)) => t.preview_key.clone(),
                        _ => None,
                    };
                    self.meshes.retain(|k, _| !k.starts_with("__nurbs_") || Some(k) == keep.as_ref());
                }
                ArrangeExit::SubmitNurbs(cmd) => {
                    if self.pending_verify.is_none() {
                        match self.preview_geoms_for(&cmd) {
                            Ok(geoms) => {
                                let request_id = self.next_req_id;
                                self.next_req_id += 1;
                                self.pending_verify = Some((request_id, cmd));
                                self.worker.submit(WorkerTask::VerifyGeoms { request_id, geoms });
                            }
                            Err(e) => {
                                self.set_err(e);
                                self.nurbs_edit_reload();
                            }
                        }
                    }
                }
            }
        }
        result
    }

    /// 進入 arrange 工具：清跨域 session 後設工具（measure／mesh／
    /// nurbs 與 ArrangeExit::Enter 共用同一入口）。
    pub(crate) fn enter_arrange(&mut self, tool: Arrange) {
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.sub_sel = None;
        self.hover_sub = None;
        self.hovered_top_id = None;
        self.gizmo.cancel();
        self.gizmo.prompt = None;
        self.chrome.nav = None;
        self.arrange = Some(tool);
    }

    pub(crate) fn toggle_align(&mut self) {
        self.with_arrange_ctx(|c| c.toggle_align());
    }

    pub(crate) fn toggle_snap_face(&mut self) {
        self.with_arrange_ctx(|c| c.toggle_snap_face());
    }

    pub(crate) fn toggle_pattern(&mut self, kind: PatKind) {
        self.with_arrange_ctx(|c| c.toggle_pattern(kind));
    }

    pub(crate) fn toggle_smart_scale(&mut self) {
        self.with_arrange_ctx(|c| c.toggle_smart_scale());
    }

    /// 每幀檢查工具是否仍然成立：先清自由曲面預覽網格並同步
    /// （工具已關閉時這一幀就不再需要它們），再檢查其餘工具。
    /// nurbs_sync 會改 arrange（關閉或重載工具），必須在 context
    /// 檢查之前跑完，所以前置在 adapter、不走出口佇列。
    pub(crate) fn sync_arrange(&mut self) {
        self.with_arrange_ctx(|c| c.sync_arrange());
    }

    pub(crate) fn arrange_hover(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.arrange_hover(orig, dir, x, y, w, h));
    }

    pub(crate) fn arrange_leave(&mut self) {
        self.with_arrange_ctx(|c| c.arrange_leave());
    }

    pub(crate) fn arrange_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.arrange_click(orig, dir, x, y, w, h));
    }

    pub(crate) fn snap_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.snap_click(orig, dir, x, y, w, h));
    }

    pub(crate) fn pattern_commit(&mut self) {
        self.with_arrange_ctx(|c| c.pattern_commit());
    }

    pub(crate) fn pattern_type(&mut self, text: &str) {
        self.with_arrange_ctx(|c| {
            if !c.construct_type(text) {
                c.pattern_type(text);
            }
        });
    }

    pub(crate) fn resize_confirm(&mut self) {
        self.with_arrange_ctx(|c| c.resize_confirm());
    }

    pub(crate) fn resize_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.resize_drag_start(x, y, w, h));
    }

    pub(crate) fn resize_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        self.with_arrange_ctx(|c| c.resize_drag_move(x, y, w, h, alt));
    }

    pub(crate) fn resize_drag_end(&mut self) {
        self.with_arrange_ctx(|c| c.resize_drag_end());
    }

    pub(crate) fn arrange_preview(&self) -> Vec<(String, glam::DVec3)> {
        self.arrange_view().arrange_preview()
    }

    pub(crate) fn pattern_preview(&self) -> Vec<(String, Vec<DMat4>)> {
        self.arrange_view().pattern_preview()
    }

    pub(crate) fn resize_preview(&self) -> Option<(&str, DMat4)> {
        // 預覽 id 借 arrange 狀態，與 &self 同壽命
        match &self.arrange {
            Some(Arrange::Resize(t)) if !t.state_is_identity() => Some((t.id.as_str(), t.world_delta())),
            _ => None,
        }
    }

    pub(crate) fn arrange_overlays(
        &self,
        vp_h: f32,
        faces: &mut Vec<FaceHighlight>,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        points: &mut Vec<PointMarker>,
    ) {
        self.arrange_view().arrange_overlays(vp_h, faces, fills, lines, points);
    }

    pub(crate) fn arrange_cursor_hint(&self) -> Option<&str> {
        self.arrange_view().arrange_cursor_hint()
    }

    pub(crate) fn arrange_status_hint(&self) -> Option<&str> {
        self.arrange_view().arrange_status_hint()
    }

    pub(crate) fn arrange_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        self.with_arrange_ctx(|c| c.arrange_panel_ui(ctx, icons, stage));
    }

    // ---- measure／mesh／nurbs 入口（名稱與簽名維持不變）----

    pub(crate) fn toggle_measure(&mut self, mode: MeasureMode) {
        self.with_arrange_ctx(|c| c.toggle_measure(mode));
    }

    pub(crate) fn toggle_mesh_to_solid(&mut self) {
        self.with_arrange_ctx(|c| c.toggle_mesh_to_solid());
    }

    pub(crate) fn toggle_nurbs(&mut self, kind: NurbsKind) {
        // Enter 出口先落地（session 清理＋設定工具），再跑預覽重建
        let entered = self.with_arrange_ctx(|c| c.toggle_nurbs(kind));
        if entered {
            self.with_arrange_ctx(|c| c.nurbs_rebuild());
        }
    }

    pub(crate) fn poll_mesh_job(&mut self, ctx: &Context) {
        self.with_arrange_ctx(|c| c.poll_mesh_job(ctx));
    }

    pub(crate) fn mesh_preview_key(&self, node_id: &str) -> Option<String> {
        self.arrange_view().mesh_preview_key(node_id)
    }

    pub(crate) fn mesh_enter(&mut self) {
        self.with_arrange_ctx(|c| c.mesh_enter());
    }

    pub(crate) fn annotation_overlays(&self, lines: &mut Vec<ThickLineSegment>, points: &mut Vec<PointMarker>) {
        self.arrange_view().annotation_overlays(lines, points);
    }

    pub(crate) fn annotation_labels_ui(&mut self, ctx: &Context, stage: Rect) {
        self.with_arrange_ctx(|c| c.annotation_labels_ui(ctx, stage));
    }

    pub(crate) fn nurbs_commit(&mut self) {
        self.with_arrange_ctx(|c| c.nurbs_commit());
    }

    pub(crate) fn nurbs_move_point(&mut self, i: usize, j: usize, local_delta: [f64; 3]) {
        self.with_arrange_ctx(|c| c.nurbs_move_point(i, j, local_delta));
    }

    pub(crate) fn nurbs_edit_commit(&mut self) {
        self.with_arrange_ctx(|c| c.nurbs_edit_commit());
    }

    pub(crate) fn nurbs_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.nurbs_drag_start(x, y, w, h));
    }

    pub(crate) fn nurbs_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        self.with_arrange_ctx(|c| c.nurbs_drag_move(x, y, w, h, alt));
    }

    pub(crate) fn nurbs_drag_end(&mut self) {
        self.with_arrange_ctx(|c| c.nurbs_drag_end());
    }

    pub(crate) fn nurbs_edit_preview_key(&self, node_id: &str) -> Option<String> {
        self.arrange_view().nurbs_edit_preview_key(node_id)
    }

    pub(crate) fn nurbs_edit_active(&self) -> bool {
        self.arrange_view().nurbs_edit_active()
    }

    pub(crate) fn nurbs_edit_reload(&mut self) {
        self.with_arrange_ctx(|c| c.nurbs_edit_reload());
    }

}
