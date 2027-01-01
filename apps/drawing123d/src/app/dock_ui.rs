//! dock 雜項組 adapter（dock／face_snap／import2d／project_files）：
//! 組各領域 context（自己狀態＋唯讀 core＋出口佇列），段落接縫依序
//! 執行出口。領域模組不碰 App 其他欄位；狀態欄位已收緊為 app 模組
//! 內可見，邊界由編譯器強制。入口名稱/簽名與解耦前相同。
//! dock 的左右面板組裝留在這裡：它要呼叫各領域面板入口，
//! 本來就是組合根的工作；dock.rs 只剩分頁與旗標換算邏輯。

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Ui};
use doc::SceneNode;
use glam::Vec3;
use session::Command;
use ui_kit::LIGHT_CAD;
use viewport::PickHit;
use viewport::facesnap::FaceSnapPoint;
use viewport_gpu::PointMarker;

use super::state::App;
use crate::dock::{DockState, DockTab};
use crate::face_snap::{FaceSnapCore, FaceSnapCtx, FaceSnapView};
use crate::import2d_ctrl::{Import2dCore, Import2dCtx, Import2dExit};
use crate::inspector::SketchQuickAction;
use crate::library_panel::DefView;
use crate::project_files::{
    DocumentAction, ProjectFilesCore, ProjectFilesCtx, ProjectFilesExit, UnsavedPrompt,
};
#[cfg(test)]
use crate::project_files::UnsavedChoice;

impl App {
    // ---------- dock 停靠面板 ----------

    // 旗標寫回集中一處：dock 的 sync/select/hide 都回傳同一組旗標，
    // 五個面板的開關只在這裡被寫，入口行為與解耦前一致。
    fn apply_dock_flags(&mut self, m: [bool; 5]) {
        self.show_exploded = m[0];
        self.set_parts_open(m[1]);
        self.set_shared_open(m[2]);
        self.set_holes_open(m[3]);
        self.anim.open = m[4];
        // 任何方式打開動畫分頁都進入動畫模式
        self.anim.mode |= m[4];
    }

    /// 每幀開頭呼叫：把旗標變化換算成停靠狀態，再把旗標寫回一致的值。
    /// 要在工具列繪製前呼叫，工具列按鈕的選取外觀才會跟上。
    pub(crate) fn dock_sync(&mut self) {
        let cur = [self.show_exploded, self.parts_open(), self.shared_open(), self.holes_open(), self.anim.open];
        let m = self.dock.sync(cur);
        self.apply_dock_flags(m);
    }

    /// 點右側分頁：立即切換，不等下一幀。
    pub(crate) fn dock_select(&mut self, tab: DockTab) {
        // 建築CAD模式用托盤，不開停靠面板（切換模式前開著 AI 面板會走到這裡）
        if self.profile == crate::UiProfile::Architectural {
            return;
        }
        let m = self.dock.select(tab);
        self.apply_dock_flags(m);
    }

    /// 收起停靠面板並把四個旗標一併清掉，工具列「物件樹」的按下外觀也跟著恢復。
    /// 切換到其他功能（放置形體、草圖、擠出等）時呼叫。
    pub(crate) fn dock_hide(&mut self) {
        if let Some(m) = self.dock.hide() {
            self.apply_dock_flags(m);
        }
    }

    /// 左側物件樹與右側分頁面板。要在 `CentralPanel` 之前呼叫，視口才會讓出位置。
    pub(crate) fn dock_ui(&mut self, ui: &mut Ui) {
        if !self.dock.visible {
            return;
        }
        let tab = self.dock.tab;
        egui::Panel::left("dock_left")
            .resizable(true)
            .default_size(240.0)
            .size_range(180.0..=420.0)
            .frame(DockState::frame())
            .show(ui, |ui| self.dock_left_ui(ui, tab));
        egui::Panel::right("dock_right")
            .resizable(true)
            .default_size(300.0)
            .size_range(260.0..=480.0)
            .frame(DockState::frame())
            .show(ui, |ui| self.dock_right_ui(ui, tab));
    }

    fn dock_left_ui(&mut self, ui: &mut Ui, tab: DockTab) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tr("panel.dock.tree_title")).strong().size(15.0));
            let badge = self.tr(tab.filter_key()).to_owned();
            let (fg, bg) = if tab == DockTab::Props {
                (LIGHT_CAD.muted, LIGHT_CAD.panel_stroke)
            } else {
                (Color32::from_rgb(0xB4, 0x53, 0x09), Color32::from_rgb(0xFD, 0xF1, 0xE6))
            };
            egui::Frame::NONE
                .fill(bg)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(8, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new(badge).size(11.5).color(fg));
                });
        });
        ui.separator();
        let show_tabs = matches!(tab, DockTab::Props | DockTab::Anim);
        if show_tabs {
            self.tree_tabs_ui(ui);
            ui.separator();
        }
        // 爆炸圖面板 0.33.5 起移到右側「動畫」分頁的「爆炸圖轉動畫」區。
        let footer = tab.footer_key().map(|k| self.tr(k).to_owned());
        let reserve = if footer.is_some() { 44.0 } else { 0.0 };
        let body_h = (ui.available_height() - reserve).max(60.0);
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical()
            .id_salt("dock_left_scroll")
            .max_height(body_h)
            .auto_shrink([false, false])
            .show(ui, |ui| match tab {
                DockTab::Props | DockTab::Anim => match self.schedule_ui.tab {
                    super::schedule_ui::TreeTab::Objects => self.object_tree_ui(ui),
                    super::schedule_ui::TreeTab::Schedule => self.schedule_tab_ui(ui, &ctx),
                },
                DockTab::Parts => self.parts_panel_ui(ui, DefView::Uses),
                DockTab::Shared => self.shared_holes_window_ui(ui, DefView::Uses),
                DockTab::Holes => self.holes_panel_ui(ui, DefView::Uses),
            });
        if let Some(text) = footer {
            ui.separator();
            ui.label(RichText::new(text).size(11.0).color(LIGHT_CAD.muted));
        }
    }

    /// 整份文件的物件樹（停靠面板與托盤共用）。
    pub(super) fn object_tree_ui(&mut self, ui: &mut Ui) {
        let nodes = self.doc().nodes.clone();
        self.scenes_mark_shared();
        self.storeys_ui(ui);
        self.tags_ui(ui);
        if nodes.is_empty() {
            ui.weak(self.tr("panel.tree.empty"));
        }
        for n in &nodes {
            self.draw_tree_node(ui, n, n.id(), true);
        }
    }

    /// 物件樹一列的文字：圖示、名稱、孔數、共用與隱藏標示。
    pub(super) fn tree_item_text(&self, node: &SceneNode) -> String {
        let icon = match node {
            SceneNode::Solid(_) => "◆",
            SceneNode::Group(_) => "▣",
            SceneNode::Sketch(sk) if sk.face_contours.is_some() => "■",
            SceneNode::Sketch(_) => "✎",
            SceneNode::Assembly(_) => "▦",
            SceneNode::Instance(_) => "◇",
        };
        let mut label = crate::panels::node_label(node, &self.i18n);
        if let SceneNode::Instance(i) = node
            && !i.holes.is_empty()
        {
            label.push_str(&self.tr_args(
                "panel.holes.count",
                &[("count", &i.holes.len().to_string())],
            ));
        }
        let shared_count = match node {
            SceneNode::Solid(sol) => sol.shared_holes.len(),
            SceneNode::Instance(i) => i.shared_holes.len(),
            _ => 0,
        };
        if shared_count > 0 {
            label.push_str(&self.tr_args(
                "panel.shared.count",
                &[("count", &shared_count.to_string())],
            ));
        }
        if self.scene_shared(node.id()) {
            label = self.tr_args("panel.scene.shared_item", &[("label", label.as_str())]);
        }
        if node.hidden() {
            self.tr_args(
                "panel.tree.item_hidden",
                &[("icon", icon), ("label", label.as_str())],
            )
        } else {
            format!("{icon} {label}")
        }
    }

    fn dock_right_ui(&mut self, ui: &mut Ui, tab: DockTab) {
        // 分頁列：標籤用自然寬度，不依可用寬度撐開，面板寬度才不會被內容越撐越寬
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for t in DockTab::ALL {
                let selected = t == tab;
                let text = RichText::new(self.tr(t.label_key()))
                    .size(12.5)
                    .strong()
                    .color(if selected { LIGHT_CAD.accent } else { LIGHT_CAD.muted });
                let resp = ui.add(egui::Button::selectable(selected, text).frame(false));
                if selected {
                    let r = resp.rect;
                    ui.painter().line_segment(
                        [r.left_bottom(), r.right_bottom()],
                        Stroke::new(2.0, LIGHT_CAD.accent),
                    );
                }
                if resp.clicked() {
                    picked = Some(t);
                }
            }
        });
        ui.separator();
        match tab {
            DockTab::Props => self.dock_props_ui(ui),
            DockTab::Parts => self.parts_panel_ui(ui, DefView::Defs),
            DockTab::Shared => self.shared_holes_window_ui(ui, DefView::Defs),
            DockTab::Holes => self.holes_panel_ui(ui, DefView::Defs),
            DockTab::Anim => self.anim_panel_ui(ui),
        }
        if let Some(t) = picked {
            self.dock_select(t);
        }
    }

    /// 屬性分頁：選取物件的名稱、尺寸、體積、顏色與材質（原「物件樹與屬性」視窗下半）。
    pub(super) fn dock_props_ui(&mut self, ui: &mut Ui) {
        let sel_bbox = if self.selection().is_empty() { None } else { self.bbox_for_ids(Some(self.selection())) };
        let sel_vol = self.selection_volume(self.selection());
        self.inspector_sync(sel_bbox);
        let mut cmd = None;
        let mut quick = SketchQuickAction::None;
        egui::ScrollArea::vertical().id_salt("dock_props_scroll").auto_shrink([false, false]).show(ui, |ui| {
            (cmd, quick) = self.inspector_ui(ui, sel_bbox, sel_vol);
            cmd = self.build_ui(ui).or(cmd.take());
            cmd = self.marks_ui(ui).or(cmd.take());
            cmd = self.storey_of_ui(ui).or(cmd.take());
            cmd = self.scene_members_ui(ui).or(cmd.take());
        });
        if let Some(cmd) = cmd {
            self.exec(cmd);
        }
        match quick {
            SketchQuickAction::EditSketch => {
                if let Some(sid) = self.selection().first().cloned() {
                    let now = ui.ctx().input(|i| i.time);
                    self.enter_sketch_by_id(&sid, now);
                }
            }
            SketchQuickAction::ExtrudeSketch => self.start_extrude_action(),
            SketchQuickAction::RevolveSketch => self.start_revolve_action(),
            SketchQuickAction::FaceToSketch => self.face_to_sketch(),
            SketchQuickAction::None => {}
        }
    }

    // ---------- face_snap 面吸附 ----------

    fn face_snap_core(&self) -> FaceSnapCore<'_> {
        FaceSnapCore {
            doc: &self.session.doc,
            i18n: &self.i18n,
            anim: &self.anim,
            explode: self.explode_percent(),
            meshes: &self.meshes,
            last_mesh_key: &self.last_mesh_key,
            camera: &self.camera,
            holes_armed: self.holes_armed(),
            shared_armed: self.shared_armed(),
            armed_face_pick: matches!(
                self.input.armed,
                Some(crate::input::Armed::Text | crate::input::Armed::SketchPlane(_))
            ),
            text_feature: matches!(
                self.feature_session.as_ref().map(|f| &f.kind),
                Some(crate::feature_ctrl::FeatureKind::TextExtrude { .. })
            ),
            arrange_snap: matches!(self.arrange, Some(crate::arrange_ctrl::Arrange::Snap { .. })),
            gizmo_snap_drag: self.gizmo.drag.as_ref().is_some_and(|d| {
                use viewport::gizmo::GizmoHandle as H;
                matches!(d.handle, H::Pivot | H::Move(_) | H::Plane(_))
            }) || self.interact.draft.is_some(),
            doc_rev: self.doc_rev,
        }
    }

    fn with_face_snap_ctx<R>(&mut self, f: impl FnOnce(&mut FaceSnapCtx<'_>) -> R) -> R {
        // core 不經 &self helper 組裝：helper 會借走整個 App，
        // 與下面幾個 &mut 欄位衝突；欄位不相交，inline 組裝才借得開。
        let holes_armed = self.holes_armed();
        let shared_armed = self.shared_armed();
        let explode = self.explode_percent();
        let armed_face_pick = matches!(
            self.input.armed,
            Some(crate::input::Armed::Text | crate::input::Armed::SketchPlane(_))
        );
        let text_feature = matches!(
            self.feature_session.as_ref().map(|f| &f.kind),
            Some(crate::feature_ctrl::FeatureKind::TextExtrude { .. })
        );
        let arrange_snap = matches!(self.arrange, Some(crate::arrange_ctrl::Arrange::Snap { .. }));
        let gizmo_snap_drag = self.gizmo.drag.as_ref().is_some_and(|d| {
            use viewport::gizmo::GizmoHandle as H;
            matches!(d.handle, H::Pivot | H::Move(_) | H::Plane(_))
        }) || self.interact.draft.is_some();
        let mut ctx = FaceSnapCtx {
            core: FaceSnapCore {
                doc: &self.session.doc,
                i18n: &self.i18n,
                anim: &self.anim,
                explode,
                meshes: &self.meshes,
                last_mesh_key: &self.last_mesh_key,
                camera: &self.camera,
                holes_armed,
                shared_armed,
                armed_face_pick,
                text_feature,
                arrange_snap,
                gizmo_snap_drag,
                doc_rev: self.doc_rev,
            },
            hover: &mut self.face_snap_hover,
            cache: &mut self.sketch_solid_snap_cache,
            hovered_top_id: &mut self.hovered_top_id,
            hover_sub: &mut self.hover_sub,
            input: &mut self.input,
        };
        f(&mut ctx)
    }

    pub(crate) fn face_snap_hover_wanted(&self) -> bool {
        self.face_snap_core().face_snap_hover_wanted()
    }

    pub(crate) fn gizmo_snap_sets(&self, ids: &[String]) -> (Vec<Vec3>, Vec<FaceSnapPoint>) {
        self.face_snap_core().gizmo_snap_sets(ids)
    }

    pub(crate) fn pivot_drag_point(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32, alt: bool) -> Option<Vec3> {
        self.with_face_snap_ctx(|c| c.pivot_drag_point(orig, dir, x, y, w, h, alt))
    }

    pub(crate) fn snap_hit_to_face(&self, hit: PickHit, x: f32, y: f32, w: f32, h: f32) -> PickHit {
        self.face_snap_core().snap_hit_to_face(hit, x, y, w, h)
    }

    pub(crate) fn sketch_solid_snaps(&mut self, sketch_id: &str) -> Vec<geom::sketch::SketchSnapPoint> {
        self.with_face_snap_ctx(|c| c.sketch_solid_snaps(sketch_id))
    }

    pub(crate) fn draw_sketch_plane_chooser(&mut self, ui: &Ui, rect: egui::Rect) {
        self.with_face_snap_ctx(|c| c.draw_sketch_plane_chooser(ui, rect));
    }

    pub(crate) fn face_snap_hover_update(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.with_face_snap_ctx(|c| c.face_snap_hover_update(orig, dir, x, y, w, h));
    }

    pub(crate) fn face_snap_marker(&self) -> Option<PointMarker> {
        FaceSnapView { core: self.face_snap_core(), hover: &self.face_snap_hover }.face_snap_marker()
    }

    pub(crate) fn draw_face_snap_label(&self, ui: &Ui, rect: egui::Rect) {
        FaceSnapView { core: self.face_snap_core(), hover: &self.face_snap_hover }
            .draw_face_snap_label(ui, rect);
    }

    #[cfg(test)]
    pub(crate) fn face_snap_hover_for_tests(&self) -> bool {
        self.face_snap_hover.is_some()
    }

    // ---------- import2d 匯入 2D ----------

    // 出口依序執行：對話框的取消訊息、匯入、面轉草圖的先後
    // 與原來直接呼叫的順序相同。
    fn with_import2d_ctx(&mut self, f: impl FnOnce(&mut Import2dCtx<'_>)) {
        let mut exits: Vec<Import2dExit> = Vec::new();
        {
            let mut ctx = Import2dCtx {
                dialog: &mut self.svg_dialog,
                core: Import2dCore { i18n: &self.i18n, selection: &self.session.selection },
                exits: &mut exits,
            };
            f(&mut ctx);
        }
        for exit in exits {
            match exit {
                Import2dExit::SetOk(msg) => self.set_ok(msg),
                Import2dExit::SetErr(msg) => self.set_err(msg),
                Import2dExit::ApplyImport { file, name, parsed } => {
                    self.apply_import_2d(&file, name, parsed)
                }
                Import2dExit::FaceToSketch { id } => {
                    self.sub_sel = None;
                    self.exec(Command::FaceToSketch { id });
                }
            }
        }
    }

    fn apply_import_2d(&mut self, file: &str, name: String, r: geom::import2d::Import2d) {
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.arrange = None;
        self.input.armed = None;
        self.sub_sel = None;
        self.gizmo.cancel();
        let [w, h] = r.size;
        let (ws, hs, reason) = (format!("{w:.1}"), format!("{h:.1}"), crate::core_msg::localize_all(self.i18n(), &r.reason));
        let message = self.tr_args("msg.import2d.done", &[("file", file), ("w", &ws), ("h", &hs), ("reason", &reason)]);
        let rev = self.doc_rev;
        let contours = r.face.then_some(r.contours);
        self.exec(Command::Import2d { name, entities: r.entities, contours });
        if rev != self.doc_rev {
            self.set_ok(message);
            // 草圖不在實體包圍盒內，另以匯入尺寸取景（圖面已置中於原點）
            let half = [(w * 0.5).max(1.0), (h * 0.5).max(1.0)];
            self.fit_sketch_box = Some(geom::BBox { min: [-half[0], -half[1], 0.0], max: [half[0], half[1], 0.0] });
        }
    }

    pub(crate) fn apply_import_2d_bytes(&mut self, file: &str, bytes: &[u8]) {
        self.with_import2d_ctx(|c| c.apply_import_2d_bytes(file, bytes));
    }

    /// SVG 來源選擇視窗（Enter 確定、Esc 取消）。
    pub(crate) fn svg_dialog_ui(&mut self, ctx: &egui::Context) {
        if let Some(b) = self.fit_sketch_box.take() {
            let now = ctx.input(|i| i.time);
            self.camera.animate_fit_bbox(&b, self.last_vp_aspect, now);
            ctx.request_repaint();
        }
        self.with_import2d_ctx(|c| c.svg_dialog_ui(ctx));
    }

    pub(crate) fn face_to_sketch(&mut self) {
        self.with_import2d_ctx(|c| c.face_to_sketch());
    }

    // ---------- project_files 專案檔案 ----------

    fn with_project_files_ctx(&mut self, egui_ctx: &egui::Context, f: impl FnOnce(&mut ProjectFilesCtx<'_>)) {
        let dirty = self.dirty();
        let edit_busy = self.part_editing().is_some() || self.shared_hole_editing().is_some();
        let mut exits: Vec<ProjectFilesExit> = Vec::new();
        {
            let mut ctx = ProjectFilesCtx {
                prompt: &mut self.file.unsaved_prompt,
                save_name_dialog: &mut self.file.save_name_dialog,
                #[cfg(target_arch = "wasm32")]
                pending_after_save: &mut self.file.pending_after_save,
                current_file: &mut self.file.current_file,
                close_confirmed: &mut self.file.close_confirmed,
                core: ProjectFilesCore { i18n: &self.i18n, dirty, edit_busy },
                exits: &mut exits,
            };
            f(&mut ctx);
        }
        for exit in exits {
            match exit {
                #[cfg(target_arch = "wasm32")]
                ProjectFilesExit::SetOk(msg) => self.set_ok(msg),
                ProjectFilesExit::SetErr(msg) => self.set_err(msg),
                #[cfg(target_arch = "wasm32")]
                ProjectFilesExit::SetDirty(dirty) => self.set_dirty(dirty),
                ProjectFilesExit::RunAction(action) => self.run_document_action(action, egui_ctx),
                ProjectFilesExit::SaveThen { save_as, action, focus_save } => {
                    match self.save_d123(save_as) {
                        Ok(true) => self.run_document_action(action, egui_ctx),
                        Ok(false) => {
                            // WASM：儲存視窗／命名對話框是非同步的，記下
                            // 待辦動作，存檔完成後再執行（取消則還原提示）；
                            // 桌面版 Ok(false) 是使用者取消原生對話框。
                            #[cfg(target_arch = "wasm32")]
                            {
                                self.file.pending_after_save = Some(action);
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                self.file.unsaved_prompt =
                                    Some(UnsavedPrompt { action, focus_save, error: None });
                            }
                        }
                        Err(error) => {
                            self.file.unsaved_prompt =
                                Some(UnsavedPrompt { action, focus_save, error: Some(error) });
                        }
                    }
                }
            }
        }
    }

    fn run_document_action(&mut self, action: DocumentAction, ctx: &egui::Context) {
        match action {
            DocumentAction::New => {
                self.travel_stop();
                self.exec(Command::NewDoc);
                self.scenes_reset();
                // 新文件套用 App 預設顯示單位（0.26.0）
                self.apply_default_unit();
                self.file.current_file = None;
                self.home_if_empty();
            }
            DocumentAction::Open => self.open_d123(),
            DocumentAction::Close => {
                self.file.close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn request_document_action(&mut self, action: DocumentAction, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.request_document_action(action, ctx));
    }

    pub(crate) fn guard_window_close(&mut self, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.guard_window_close(ctx));
    }

    #[cfg(test)]
    pub(crate) fn answer_unsaved_prompt(&mut self, choice: UnsavedChoice, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.answer_unsaved_prompt(choice, ctx));
    }

    pub(crate) fn unsaved_prompt_ui(&mut self, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.unsaved_prompt_ui(ctx));
    }

    /// WASM 存檔／匯出完成（picker 寫入或命名對話框下載）。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn web_save_finished(
        &mut self,
        name: String,
        project: bool,
        message: Option<String>,
        ctx: &egui::Context,
    ) {
        self.with_project_files_ctx(ctx, |c| c.web_save_finished(name, project, message, ctx));
    }

    /// WASM 儲存視窗／命名對話框取消：未存提示的待辦動作還原成提示。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn web_save_cancelled(&mut self, project: bool, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.web_save_cancelled(project));
    }

    /// WASM 命名對話框：不支援 showSaveFilePicker 的瀏覽器先命名再下載。
    pub(crate) fn save_name_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_project_files_ctx(ctx, |c| c.save_name_dialog_ui(ctx));
    }

    pub(crate) fn unsaved_prompt_open(&self) -> bool {
        self.file.unsaved_prompt.is_some()
    }

    #[cfg(test)]
    pub(crate) fn unsaved_prompt_for_tests(&self) -> Option<&UnsavedPrompt> {
        self.file.unsaved_prompt.as_ref()
    }
}
