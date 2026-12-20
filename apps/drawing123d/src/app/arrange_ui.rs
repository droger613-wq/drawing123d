//! arrange／pattern／resize adapter：App 是 composition root，負責
//! 蒸餾唯讀 core、借出 arrange 狀態，並依序排空 ArrangeExit。
//! 尚未解耦的 Measure／Mesh／Nurbs 工具分派留在這裡（下一組收回
//! context）；入口名稱／簽名與解耦前相同。
//! `App.arrange` 欄位本批不收緊：nurbs／mesh／measure 等尚未解耦
//! 的模組仍直接讀它，收緊要等那些組轉完（同 anim／chrome 先例）。

use eframe::egui::{Context, Rect};
use glam::{DMat4, Vec3};
use ui_kit::icons::Icons;
use viewport_egui::{FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment};

use super::state::App;
use crate::arrange_ctrl::{Arrange, ArrangeCore, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::pattern_ctrl::PatKind;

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
            snap_enabled: self.snap_cfg.enabled,
            snap_step: self.snap_cfg.grid_step_mm,
            session_active: self.sketch_session.is_some()
                || self.feature_session.is_some()
                || self.panels.place.is_some()
                || self.input.armed.is_some(),
        }
    }

    fn arrange_view(&self) -> ArrangeView<'_> {
        ArrangeView { arrange: &self.arrange, core: self.arrange_core() }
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
            snap_enabled: self.snap_cfg.enabled,
            snap_step: self.snap_cfg.grid_step_mm,
            session_active,
        };
        let mut exits: Vec<ArrangeExit> = Vec::new();
        let result = {
            let mut ctx = ArrangeCtx { arrange: &mut self.arrange, core, exits: &mut exits };
            f(&mut ctx)
        };
        // 出口依序執行，與解耦前的執行順序一致。
        for exit in exits {
            match exit {
                ArrangeExit::SetOk(msg) => self.set_ok(msg),
                ArrangeExit::SetErr(msg) => self.set_err(msg),
                ArrangeExit::Exec(cmd) => self.exec(cmd),
                ArrangeExit::ExecThenOk(cmd, msg) => {
                    self.exec(cmd);
                    if !self.status_is_err() {
                        self.set_ok(msg);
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
        self.nurbs_gc();
        self.nurbs_sync();
        self.with_arrange_ctx(|c| c.sync_arrange());
    }

    pub(crate) fn arrange_hover(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        if matches!(self.arrange, Some(Arrange::Pattern(_))) {
            self.with_arrange_ctx(|c| c.pattern_hover(orig, dir, x, y, w, h));
            return;
        }
        if matches!(self.arrange, Some(Arrange::Measure(_))) {
            self.measure_hover(orig, dir, x, y, w, h);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.with_arrange_ctx(|c| c.resize_hover(x, y, w, h));
            return;
        }
        if matches!(self.arrange, Some(Arrange::Mesh(_))) {
            self.hovered_top_id = None;
            self.hover_sub = None;
            return;
        }
        self.with_arrange_ctx(|c| c.arrange_hover(orig, dir, x, y, w, h));
    }

    pub(crate) fn arrange_leave(&mut self) {
        self.with_arrange_ctx(|c| c.arrange_leave());
    }

    pub(crate) fn arrange_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        if matches!(self.arrange, Some(Arrange::Pattern(_))) {
            self.with_arrange_ctx(|c| c.pattern_click(orig, dir, x, y, w, h));
            return;
        }
        if matches!(self.arrange, Some(Arrange::Measure(_))) {
            self.measure_click(orig, dir, x, y, w, h);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Nurbs(_))) {
            self.nurbs_click(x, y, w, h);
            return;
        }
        // 點其他地方不中斷智慧縮放（確認、取消或 Esc 才離開）
        if matches!(self.arrange, Some(Arrange::Resize(_) | Arrange::Mesh(_))) {
            return;
        }
        self.with_arrange_ctx(|c| c.arrange_click(orig, dir, x, y, w, h));
    }

    pub(crate) fn snap_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.with_arrange_ctx(|c| c.snap_click(orig, dir, x, y, w, h));
    }

    pub(crate) fn pattern_commit(&mut self) {
        self.with_arrange_ctx(|c| c.pattern_commit());
    }

    pub(crate) fn pattern_type(&mut self, text: &str) {
        self.with_arrange_ctx(|c| c.pattern_type(text));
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
        if let Some(Arrange::Nurbs(t)) = &self.arrange {
            self.nurbs_overlays(t, lines, points);
            return;
        }
        self.arrange_view().arrange_overlays(vp_h, faces, fills, lines, points);
    }

    pub(crate) fn arrange_cursor_hint(&self) -> Option<&str> {
        if let Some(Arrange::Measure(t)) = &self.arrange {
            return Some(t.cursor_hint(&self.i18n));
        }
        self.arrange_view().arrange_cursor_hint()
    }

    pub(crate) fn arrange_status_hint(&self) -> Option<&str> {
        match &self.arrange {
            Some(Arrange::Measure(t)) => return Some(t.status_hint(&self.i18n)),
            Some(Arrange::Mesh(t)) => return Some(t.status_hint(&self.i18n)),
            _ => {}
        }
        self.arrange_view().arrange_status_hint()
    }

    pub(crate) fn arrange_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if matches!(self.arrange, Some(Arrange::Nurbs(_))) {
            self.nurbs_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Measure(_))) {
            self.measure_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Mesh(_))) {
            self.mesh_panel_ui(ctx, icons, stage);
            return;
        }
        self.with_arrange_ctx(|c| c.arrange_panel_ui(ctx, icons, stage));
    }
}
