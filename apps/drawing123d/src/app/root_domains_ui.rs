//! root 領域 adapter（ai／update／analysis／modeling／matlib／library／
//! hole_props／parts／assembly）：組各領域 context
//! （自己狀態＋唯讀 core＋出口佇列），段落接縫依序執行出口。
//! 領域模組不碰 App 其他欄位；狀態欄位已收緊為 app 模組內可見，
//! 邊界由編譯器強制。入口名稱/簽名與解耦前相同。

use eframe::egui;
use viewport_egui::{SketchFillOverlay, ThickLineSegment};

use super::state::App;
use crate::ai_panel::{AiCore, AiCtx, AiExit};
use crate::analysis_ui::{AnalysisCore, AnalysisCtx, AnalysisExit};
use crate::sheet_ui::{SheetCore, SheetCtx, SheetExit};
use crate::modeling_ui::{ModelingCore, ModelingCtx, ModelingExit};
use crate::library_panel::{DefEvent, DefRow, DefTexts, DefView, LibraryExit};
use crate::material_library::{MatlibCore, MatlibCtx, MatlibExit};
use crate::holes::{HolesCore, HolesCtx, HolesExit};
use crate::parts_library::{PartsCore, PartsCtx, PartsExit};
use crate::side_panels::{HolePropsCore, HolePropsCtx, HolePropsExit};
use crate::update::{UpdateCore, UpdateCtx, UpdateExit};

impl App {
    // ---------- AI 面板 ----------

    // 四個領域共用同一形狀：狀態＋唯讀 core＋出口佇列。
    // 欄位收緊 pub(super) 後，領域外只剩這裡的入口與 toggle，
    // 新程式碼想繞過邊界會被編譯器擋下。
    fn run_ai_ctx_once<R>(&mut self, f: impl FnOnce(&mut AiCtx<'_>) -> R) -> (R, Vec<AiExit>) {
        let dock_visible = self.dock.visible;
        let dock_tab = self.dock.tab;
        let anim_recording = self.anim.recording();
        let mut exits: Vec<AiExit> = Vec::new();
        let result = {
            let mut ctx = AiCtx {
                state: &mut self.ai,
                core: AiCore {
                    doc: &self.session.doc,
                    selection: &self.session.selection,
                    i18n: &self.i18n,
                    dock_visible,
                    dock_tab,
                    anim_recording,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        (result, exits)
    }

    fn with_ai_ctx<R>(&mut self, f: impl FnOnce(&mut AiCtx<'_>) -> R) -> R {
        let (result, exits) = self.run_ai_ctx_once(f);
        // 出口用佇列依序處理，不遞迴呼叫泛型 with_ai_ctx（會觸發
        // monomorphization 遞迴上限）；ApplyOps 收尾產生的出口排在
        // 剩餘出口之前，與原遞迴版的執行順序一致。
        let mut pending: Vec<AiExit> = exits.into_iter().rev().collect();
        while let Some(exit) = pending.pop() {
            match exit {
                AiExit::SetOk(msg) => self.set_ok(msg),
                AiExit::SetErr(msg) => self.set_err(msg),
                AiExit::DockHide => self.dock_hide(),
                AiExit::DockSelect(tab) => self.dock_select(tab),
                AiExit::ApplyOps(ops) => {
                    let result = self.apply_ai_ops(&ops);
                    if result.is_ok() {
                        self.doc_rev = self.doc_rev.wrapping_add(1);
                        self.sub_sel = None;
                    }
                    let (_, finish_exits) =
                        self.run_ai_ctx_once(|c| c.ai_apply_finish(result));
                    pending.extend(finish_exits.into_iter().rev());
                }
            }
        }
        result
    }

    pub(crate) fn toggle_ai_panel(&mut self) {
        self.with_ai_ctx(|c| c.toggle_ai_panel());
    }

    pub(crate) fn ai_poll(&mut self, ctx: &egui::Context) {
        self.with_ai_ctx(|c| c.ai_poll(ctx));
    }

    pub(crate) fn ai_panel_ui(&mut self, ui: &mut egui::Ui) {
        self.with_ai_ctx(|c| c.ai_panel_ui(ui));
    }

    // ---------- 自動更新 ----------

    fn with_update_ctx<R>(&mut self, f: impl FnOnce(&mut UpdateCtx<'_>) -> R) -> R {
        let dirty = self.dirty();
        let mut exits: Vec<UpdateExit> = Vec::new();
        let result = {
            let mut ctx = UpdateCtx {
                state: &mut self.update,
                core: UpdateCore {
                    i18n: &self.i18n,
                    dirty,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        for exit in exits {
            match exit {
                UpdateExit::SetOk(msg) => self.set_ok(msg),
                UpdateExit::SetErr(msg) => self.set_err(msg),
                UpdateExit::ConfirmClose => self.file.close_confirmed = true,
            }
        }
        result
    }

    pub(crate) fn update_startup_tick(&mut self, ctx: &egui::Context) {
        self.with_update_ctx(|c| c.update_startup_tick(ctx));
    }

    pub(crate) fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        self.with_update_ctx(|c| c.start_update_check(ctx, manual));
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn update_checked_web(&mut self, result: Result<String, String>) {
        self.with_update_ctx(|c| c.update_checked_web(result));
    }

    pub(crate) fn update_poll(&mut self, ctx: &egui::Context) {
        self.with_update_ctx(|c| c.update_poll(ctx));
    }

    pub(crate) fn update_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_update_ctx(|c| c.update_dialog_ui(ctx));
    }

    // ---------- 分析（剖面／接觸） ----------

    fn with_analysis_ctx<R>(&mut self, f: impl FnOnce(&mut AnalysisCtx<'_>) -> R) -> R {
        // 顯示實體清單只在剖面視窗開著或剖面顯示中才需要（滑桿範圍/裁切刷新）；
        // 視窗內剛勾選顯示時 section_open 為真，清單已備好，時序與原版一致。
        let flats = if self.analysis.section_open || self.analysis.section_view {
            let explode = self.explode_percent();
            crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, explode)
                .iter()
                .flat_map(|f| {
                    let key = self.display_mesh_key(f.id, &f.geom);
                    let pieces = self.painted_pieces(f.id, &key);
                    std::iter::once((f.id.to_owned(), key)).chain(pieces).map(|(id, key)| (id, key, f.world))
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut exits: Vec<AnalysisExit> = Vec::new();
        let result = {
            let mut ctx = AnalysisCtx {
                state: &mut self.analysis,
                core: AnalysisCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    meshes: &self.meshes,
                    flats,
                    editing: self.session.part_editing().is_some()
                        || self.session.shared_hole_editing().is_some(),
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        for exit in exits {
            match exit {
                AnalysisExit::SetOk(msg) => self.set_ok(msg),
                AnalysisExit::SetErr(msg) => self.set_err(msg),
                AnalysisExit::InsertMesh(key, mesh) => {
                    self.meshes.insert(key, mesh);
                }
                AnalysisExit::RemoveMesh(key) => {
                    self.meshes.remove(&key);
                }
                AnalysisExit::Section(edit) => {
                    self.exec(session::Command::Section(edit));
                    // 沒有成功的改名要換回原來的字
                    self.analysis.saved_seen.clear();
                }
            }
        }
        result
    }

    pub(crate) fn analysis_windows_ui(&mut self, ctx: &egui::Context) {
        self.with_analysis_ctx(|c| c.analysis_windows_ui(ctx));
        self.deviation_window_ui(ctx);
    }

    pub(crate) fn section_overlay(
        &self,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
    ) {
        AnalysisCtx::section_overlay(&self.analysis, fills, lines);
    }

    pub(crate) fn toggle_section_query(&mut self) {
        self.analysis.section_open = !self.analysis.section_open;
    }

    pub(crate) fn toggle_deviation(&mut self) {
        self.analysis.deviation.toggle();
    }

    pub(crate) fn toggle_contact_check(&mut self) {
        self.analysis.contact_open = !self.analysis.contact_open;
    }

    // ---------- 圖紙編輯 ----------

    pub(crate) fn toggle_sheet_editor(&mut self) {
        self.sheet_ui.open = !self.sheet_ui.open;
    }

    pub(crate) fn sheet_window_ui(&mut self, ctx: &egui::Context) {
        if !self.sheet_ui.open {
            return;
        }
        let mut exits: Vec<SheetExit> = Vec::new();
        {
            let mut sheet_ctx = SheetCtx {
                state: &mut self.sheet_ui,
                core: SheetCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    editing: self.session.part_editing().is_some()
                        || self.session.shared_hole_editing().is_some(),
                    doc_rev: self.doc_rev,
                },
                exits: &mut exits,
            };
            sheet_ctx.sheet_window_ui(ctx);
        }
        for exit in exits {
            match exit {
                SheetExit::SetOk(msg) => self.set_ok(msg),
                SheetExit::SetErr(msg) => self.set_err(msg),
                SheetExit::Sheet(edit) => {
                    self.exec(session::Command::Sheet(edit));
                    self.sheet_ui.force_resync();
                }
            }
        }
    }

    // ---------- 網格造型 ----------

    fn with_modeling_ctx<R>(&mut self, f: impl FnOnce(&mut ModelingCtx<'_>) -> R) -> R {
        let mut exits: Vec<ModelingExit> = Vec::new();
        let result = {
            let mut ctx = ModelingCtx {
                state: &mut self.modeling,
                core: ModelingCore {
                    doc: &self.session.doc,
                    selection: &self.session.selection,
                    i18n: &self.i18n,
                    meshes: &self.meshes,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        for exit in exits {
            match exit {
                ModelingExit::SetErr(msg) => self.set_err(msg),
                ModelingExit::Exec(cmd) => self.exec(cmd),
            }
        }
        result
    }

    pub(crate) fn modeling_window_ui(&mut self, ctx: &egui::Context) {
        self.with_modeling_ctx(|c| c.modeling_window_ui(ctx));
    }

    pub(crate) fn toggle_modeling_window(&mut self) {
        self.modeling.open = !self.modeling.open;
    }

    // matlib/hole_props 欄位已收緊 pub(super)：領域外只剩這裡的
    // 入口，狀態存取被編譯器擋在 adapter 之外。
    // ---------- 個人材質庫 ----------

    fn with_matlib_ctx<R>(&mut self, f: impl FnOnce(&mut MatlibCtx<'_>) -> R) -> R {
        let mut exits: Vec<MatlibExit> = Vec::new();
        let result = {
            let mut ctx = MatlibCtx {
                state: &mut self.mat.library,
                core: MatlibCore {
                    doc: &self.session.doc,
                    selection: &self.session.selection,
                    i18n: &self.i18n,
                    #[cfg(target_arch = "wasm32")]
                    last_ctx: self.last_ctx.clone(),
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        for exit in exits {
            match exit {
                MatlibExit::SetOk(msg) => self.set_ok(msg),
                MatlibExit::SetErr(msg) => self.set_err(msg),
                MatlibExit::Exec(cmd) => self.exec(cmd),
            }
        }
        result
    }

    pub(crate) fn ensure_material_library(&mut self) {
        self.with_matlib_ctx(|c| c.ensure_material_library());
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn material_library_loaded(&mut self, result: Result<Option<String>, String>) {
        self.with_matlib_ctx(|c| c.material_library_loaded(result));
    }

    pub(crate) fn apply_library_material(&mut self, id: &str, apply_ids: Vec<String>) {
        self.with_matlib_ctx(|c| c.apply_library_material(id, apply_ids));
    }

    pub(crate) fn pick_material_import_files(&mut self) {
        self.with_matlib_ctx(|c| c.pick_material_import_files());
    }

    pub(crate) fn start_material_import(&mut self, files: Vec<(String, Vec<u8>)>) {
        self.with_matlib_ctx(|c| c.start_material_import(files));
    }

    pub(crate) fn merge_material_library_bytes(&mut self, bytes: &[u8]) {
        self.with_matlib_ctx(|c| c.merge_material_library_bytes(bytes));
    }

    pub(crate) fn material_library_items(
        &mut self,
        ctx: &egui::Context,
    ) -> Vec<ui_kit::material_ui::LibraryMaterialItem> {
        self.with_matlib_ctx(|c| c.material_library_items(ctx))
    }

    pub(crate) fn material_library_ui(&mut self, ctx: &egui::Context) {
        self.with_matlib_ctx(|c| c.material_library_ui(ctx));
    }

    pub(crate) fn material_import_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_matlib_ctx(|c| c.material_import_dialog_ui(ctx));
    }

    pub(crate) fn import_preview_live(
        &self,
    ) -> Option<(
        &geom::CustomMaterial,
        Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
    )> {
        crate::material_library::import_preview_live(&self.mat.library, &self.session.selection)
    }

    #[cfg(test)]
    pub(crate) fn matlib_for_tests(
        &mut self,
    ) -> &mut crate::material_library::MaterialLibraryState {
        &mut self.mat.library
    }

    // ---------- 定義管理面板（零件庫／共用孔／螺紋孔共用版型） ----------

    pub(crate) fn def_list_ui(
        &self,
        ui: &mut egui::Ui,
        texts: &DefTexts,
        rows: &[DefRow],
        search: &mut String,
        view: DefView,
        row_extra: impl FnMut(&mut egui::Ui, usize),
    ) -> Option<DefEvent> {
        crate::library_panel::def_list_ui(&self.i18n, ui, texts, rows, search, view, row_extra)
    }

    pub(crate) fn hole_use_label(
        &self,
        template_part: Option<&str>,
        assembly_id: Option<&str>,
        focus_id: Option<&str>,
        host_name: &str,
    ) -> String {
        crate::library_panel::hole_use_label(
            &self.session.doc,
            &self.i18n,
            template_part,
            assembly_id,
            focus_id,
            host_name,
        )
    }

    pub(crate) fn hole_use_detail(&self, position: [f64; 3], depth: Option<f64>) -> String {
        crate::library_panel::hole_use_detail(&self.i18n, position, depth)
    }

    pub(crate) fn pick_def_use(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: Option<&str>,
        select_id: Option<&str>,
        focus_id: Option<&str>,
        label: &str,
        msg_key: &str,
        now_sec: f64,
    ) {
        let mut exits: Vec<LibraryExit> = Vec::new();
        crate::library_panel::pick_def_use(
            &self.i18n,
            &mut exits,
            assembly_id,
            instance_id,
            select_id,
            focus_id,
            label,
            msg_key,
            now_sec,
        );
        for exit in exits {
            match exit {
                LibraryExit::SelectAssemblyInstance(aid, iid) => {
                    self.select_assembly_instance(aid, iid)
                }
                LibraryExit::SelectOne(id) => {
                    *self.selection_mut() = vec![id];
                    self.clear_selected_instance();
                    self.sub_sel = None;
                }
                LibraryExit::FocusOnFlat(id, now) => {
                    self.focus_on_flat(&id, now);
                }
                LibraryExit::SetOk(msg) => self.set_ok(msg),
            }
        }
    }

    // ---------- 螺紋孔屬性面板 ----------

    fn with_hole_props_ctx<R>(&mut self, f: impl FnOnce(&mut HolePropsCtx<'_>) -> R) -> R {
        // 點選孔、特徵、宿主名、顯示世界矩陣先蒸餾進 core；截圖中或
        // 沒點選孔時不算（與原面板提早返回的成本一致）。
        let capturing = self.chrome.capturing();
        let picked = self.picked_hole.clone();
        let feature = if capturing || picked.is_none() {
            None
        } else {
            self.picked_hole_feature()
        };
        let (host, world) = match (&picked, &feature) {
            (Some(p), Some(_)) => (
                self.hole_host_name(&p.target),
                self.display_world(&p.top_id, &p.solid_id),
            ),
            _ => (None, None),
        };
        let unit = self.unit();
        let shared_editing = self.shared_hole_editing().is_some();
        let part_editing = self.part_editing().is_some();
        let mut exits: Vec<HolePropsExit> = Vec::new();
        let result = {
            let mut ctx = HolePropsCtx {
                state: &mut self.hole_props,
                core: HolePropsCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    unit,
                    capturing,
                    picked,
                    feature,
                    host,
                    world,
                    shared_editing,
                    part_editing,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        for exit in exits {
            match exit {
                HolePropsExit::Exec(cmd) => self.exec(cmd),
                HolePropsExit::OpenAddHoleSpec => self.open_add_hole_spec_dialog(),
                HolePropsExit::OpenHoles => self.holes.open = true,
                HolePropsExit::OpenShared => self.shared.open = true,
                HolePropsExit::OpenParts => self.parts.open = true,
            }
        }
        result
    }

    pub(crate) fn hole_props_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_hole_props_ctx(|c| c.hole_props_ui(ctx, stage));
    }

    pub(crate) fn change_picked_hole_spec(
        &mut self,
        picked: &crate::hole_pick::PickedHole,
        from: &str,
        to: String,
    ) {
        self.with_hole_props_ctx(|c| c.change_picked_hole_spec(picked, from, to));
    }

    #[cfg(test)]
    pub(crate) fn hole_props_for_tests(&mut self) -> &mut crate::side_panels::HolePropsState {
        &mut self.hole_props
    }

    // ---------- 螺紋孔／共用孔／點選孔 ----------

    // 三份狀態欄位已收緊 pub(super)：領域外只剩這裡的入口與
    // 開關／待鑽旗標介面，狀態存取被編譯器擋在 adapter 之外。
    pub(crate) fn holes_open(&self) -> bool {
        self.holes.open
    }

    pub(crate) fn shared_open(&self) -> bool {
        self.shared.open
    }

    pub(crate) fn holes_armed(&self) -> bool {
        self.holes.armed
    }

    pub(crate) fn shared_armed(&self) -> bool {
        self.shared.armed
    }

    pub(crate) fn set_holes_open(&mut self, open: bool) {
        self.holes.open = open;
    }

    pub(crate) fn set_shared_open(&mut self, open: bool) {
        self.shared.open = open;
    }

    pub(crate) fn toggle_holes_window(&mut self) {
        self.holes.open = !self.holes.open;
    }

    pub(crate) fn toggle_shared_window(&mut self) {
        self.shared.open = !self.shared.open;
    }

    pub(crate) fn disarm_hole_tools(&mut self) {
        self.holes.armed = false;
        self.shared.armed = false;
    }

    pub(crate) fn clear_picked_hole(&mut self) {
        self.picked_hole = None;
    }

    #[cfg(test)]
    pub(crate) fn picked_hole_for_tests(
        &self,
    ) -> &Option<crate::hole_pick::PickedHole> {
        &self.picked_hole
    }

    // 孔領域 adapter：組 HolesCtx 並依序執行出口；ExecThen 的
    // 收尾出口排在剩餘出口之前，順序與解耦前一致。
    fn run_holes_once<R>(
        &mut self,
        with_thickness: bool,
        f: impl FnOnce(&mut HolesCtx<'_>) -> R,
    ) -> (R, Vec<HolesExit>) {
        // 選取宿主厚度估計只在規格對話框／控制區需要（建議圈數），
        // 每幀 validate 不算，成本與原版一致。
        let selected_thickness = if with_thickness && !self.session.selection.is_empty() {
            self.bbox_for_ids(Some(&self.session.selection)).and_then(|bbox| {
                let extent = (0..3)
                    .map(|i| bbox.max[i] - bbox.min[i])
                    .filter(|e| e.is_finite() && *e > 0.0)
                    .fold(f64::INFINITY, f64::min);
                extent.is_finite().then_some(extent)
            })
        } else {
            None
        };
        let unit = self.unit();
        let status_err = self.status_is_err();
        let shared_editing = self
            .shared_hole_editing()
            .map(|(id, name)| (id.to_owned(), name.to_owned()));
        let explode_target = self.explode_edit_target();
        let explode_percent = self.explode_percent();
        let mut exits: Vec<HolesExit> = Vec::new();
        let result = {
            let mut ctx = HolesCtx {
                holes: &mut self.holes,
                shared: &mut self.shared,
                picked: &mut self.picked_hole,
                core: HolesCore {
                    doc: &self.session.doc,
                    selection: &self.session.selection,
                    i18n: &self.i18n,
                    unit,
                    doc_rev: self.doc_rev,
                    status_err,
                    shared_editing,
                    sketch_active: self.sketch_session.is_some(),
                    feature_active: self.feature_session.is_some(),
                    sub_sel_present: self.sub_sel.is_some(),
                    selected_instance: self.assembly.selected_instance.clone(),
                    explode_target,
                    explode_percent,
                    anim: &self.anim,
                    camera: &self.camera,
                    selected_thickness,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        (result, exits)
    }

    fn with_holes_ctx<R>(&mut self, f: impl FnOnce(&mut HolesCtx<'_>) -> R) -> R {
        self.with_holes_ctx_thickness(false, f)
    }

    fn with_holes_ctx_thickness<R>(
        &mut self,
        with_thickness: bool,
        f: impl FnOnce(&mut HolesCtx<'_>) -> R,
    ) -> R {
        let (result, exits) = self.run_holes_once(with_thickness, f);
        // 出口用佇列依序處理；ExecThen 執行後以新 core 回呼收尾，
        // 收尾產生的出口排在剩餘出口之前，與原遞迴版順序一致。
        let mut pending: Vec<HolesExit> = exits.into_iter().rev().collect();
        while let Some(exit) = pending.pop() {
            match exit {
                HolesExit::SetOk(msg) => self.set_ok(msg),
                HolesExit::SetErr(msg) => self.set_err(msg),
                HolesExit::Exec(cmd) => self.exec(cmd),
                HolesExit::ExecThen(cmd, after) => {
                    self.exec(cmd);
                    let rev_after = self.doc_rev;
                    let (_, finish_exits) =
                        self.run_holes_once(false, |c| c.holes_after(after, rev_after));
                    pending.extend(finish_exits.into_iter().rev());
                }
                HolesExit::SelectAssemblyInstance(aid, iid) => {
                    self.select_assembly_instance(aid, iid)
                }
                HolesExit::SelectHost(id) => {
                    *self.selection_mut() = vec![id];
                    self.clear_selected_instance();
                    self.sub_sel = None;
                }
                HolesExit::ToggleSelect(id) => self.toggle_select(&id, false),
                HolesExit::ClearSelectedInstance => self.clear_selected_instance(),
                HolesExit::ClearSubSel => self.sub_sel = None,
                HolesExit::PickDefUse {
                    assembly_id,
                    instance_id,
                    select_id,
                    focus_id,
                    label,
                    msg_key,
                    now_sec,
                } => self.pick_def_use(
                    assembly_id.as_deref(),
                    instance_id.as_deref(),
                    select_id.as_deref(),
                    focus_id.as_deref(),
                    &label,
                    msg_key,
                    now_sec,
                ),
                HolesExit::EnterSketch(id, now_sec) => self.enter_sketch_by_id(&id, now_sec),
                HolesExit::ClearSketchSession => self.sketch_session = None,
                HolesExit::InspectorResync => self.inspector.force_resync(),
                HolesExit::CloseParts => self.parts.open = false,
                HolesExit::ShowExploded => self.show_exploded = true,
            }
        }
        result
    }

    pub(crate) fn holes_dialog_open(&self) -> bool {
        self.holes.dialog_open()
    }

    pub(crate) fn validate_hole_state(&mut self) {
        self.with_holes_ctx(|c| c.validate_hole_state());
    }

    pub(crate) fn cancel_hole_tool(&mut self) -> bool {
        self.with_holes_ctx(|c| c.cancel_hole_tool())
    }

    pub(crate) fn open_add_hole_spec_dialog(&mut self) {
        self.with_holes_ctx(|c| c.open_add_hole_spec_dialog());
    }

    pub(crate) fn hole_spec_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_holes_ctx_thickness(true, |c| c.hole_spec_dialog_ui(ctx));
    }

    pub(crate) fn holes_panel_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        self.with_holes_ctx_thickness(true, |c| c.holes_panel_ui(ui, view));
    }

    pub(crate) fn hole_controls_ui(&mut self, ui: &mut egui::Ui) {
        self.with_holes_ctx_thickness(true, |c| c.hole_controls_ui(ui));
    }

    pub(crate) fn hole_click(&mut self, hit: viewport::PickHit) {
        self.with_holes_ctx(|c| c.hole_click(hit));
    }

    pub(crate) fn shared_dialog_open(&self) -> bool {
        self.shared.dialog_open()
    }

    pub(crate) fn validate_shared_hole_state(&mut self) {
        self.with_holes_ctx(|c| c.validate_shared_hole_state());
    }

    pub(crate) fn cancel_shared_hole_tool(&mut self) -> bool {
        self.with_holes_ctx(|c| c.cancel_shared_hole_tool())
    }

    pub(crate) fn shared_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_holes_ctx(|c| c.shared_dialog_ui(ctx));
    }

    pub(crate) fn shared_holes_window_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        self.with_holes_ctx(|c| c.shared_holes_window_ui(ui, view));
    }

    pub(crate) fn shared_hole_click(&mut self, hit: viewport::PickHit) {
        self.with_holes_ctx(|c| c.shared_hole_click(hit));
    }

    pub(crate) fn shared_hole_edit_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_holes_ctx(|c| c.shared_hole_edit_banner_ui(ctx, stage));
    }

    pub(crate) fn hole_target_for_pick(
        &self,
        top_id: &str,
        solid_id: &str,
    ) -> Option<(doc::HoleTarget, String)> {
        crate::hole_pick::hole_target_for_pick(&self.session.doc, top_id, solid_id)
    }

    pub(crate) fn display_world(
        &self,
        top_id: &str,
        solid_id: &str,
    ) -> Option<glam::DMat4> {
        crate::hole_pick::display_world(
            &self.session.doc,
            &self.anim,
            self.explode_percent(),
            top_id,
            solid_id,
        )
    }

    pub(crate) fn pick_hole(
        &self,
        hit: &viewport::PickHit,
        world_per_px: f32,
    ) -> Option<crate::hole_pick::PickedHole> {
        crate::hole_pick::pick_hole(
            &self.session.doc,
            &self.anim,
            self.explode_percent(),
            hit,
            world_per_px,
        )
    }

    pub(crate) fn select_picked_hole(&mut self, picked: crate::hole_pick::PickedHole) {
        self.with_holes_ctx(|c| c.select_picked_hole(picked));
    }

    pub(crate) fn picked_hole_feature(&self) -> Option<(doc::HoleFeature, usize)> {
        crate::hole_pick::picked_hole_feature(&self.session.doc, &self.picked_hole)
    }

    pub(crate) fn hole_host_name(&self, target: &doc::HoleTarget) -> Option<String> {
        crate::hole_pick::hole_host_name(&self.session.doc, &self.i18n, target)
    }

    pub(crate) fn validate_picked_hole(&mut self) {
        self.with_holes_ctx(|c| c.validate_picked_hole());
    }

    pub(crate) fn picked_hole_overlay_ui(&self, ctx: &egui::Context, stage: egui::Rect) {
        crate::hole_pick::picked_hole_overlay_ui(
            &self.session.doc,
            &self.anim,
            self.explode_percent(),
            &self.camera,
            &self.picked_hole,
            ctx,
            stage,
        );
    }

    // ---------- 零件庫／組裝 ----------

    // parts/assembly adapter：App 是 composition root，負責蒸餾唯讀
    // core、借出 parts／assembly／worker／next_req_id，並依序排空
    // PartsExit。ExecThen 先 exec、再以新 core 重跑 context 做收尾，
    // 收尾排出的 exit 插回佇列最前，維持轉換前的執行順序。
    fn run_parts_once<R>(&mut self, f: impl FnOnce(&mut PartsCtx<'_>) -> R) -> (R, Vec<PartsExit>) {
        let unit = self.unit();
        let part_editing = self
            .part_editing()
            .map(|(id, name)| (id.to_owned(), name.to_owned()));
        let shared_editing = self
            .shared_hole_editing()
            .map(|(id, name)| (id.to_owned(), name.to_owned()));
        let holes_dialog_open = self.holes_dialog_open();
        let anim_suppresses_explode = self.anim.suppresses_explode();
        #[cfg(target_arch = "wasm32")]
        let last_ctx = self.last_ctx.clone();
        let mut exits: Vec<PartsExit> = Vec::new();
        let result = {
            let mut ctx = PartsCtx {
                parts: &mut self.parts,
                assembly: &mut self.assembly,
                core: PartsCore {
                    doc: &self.session.doc,
                    selection: &self.session.selection,
                    i18n: &self.i18n,
                    unit,
                    doc_rev: self.doc_rev,
                    part_editing,
                    shared_editing,
                    pending_bools: !self.pending_bools.is_empty(),
                    pending_verify: self.pending_verify.is_some(),
                    step_parsing: self.io.step_parsing,
                    holes_dialog_open,
                    sketch_active: self.sketch_session.is_some(),
                    feature_active: self.feature_session.is_some(),
                    arrange_active: self.arrange.is_some(),
                    anim_suppresses_explode,
                    #[cfg(target_arch = "wasm32")]
                    last_ctx,
                },
                exits: &mut exits,
                worker: &mut self.worker,
                next_req_id: &mut self.next_req_id,
            };
            f(&mut ctx)
        };
        (result, exits)
    }

    fn with_parts_ctx<R>(&mut self, f: impl FnOnce(&mut PartsCtx<'_>) -> R) -> R {
        let (result, exits) = self.run_parts_once(f);
        // 出口用佇列依序處理；ExecThen 執行後以新 core 回呼收尾，
        // 收尾產生的出口排在剩餘出口之前，與原遞迴版順序一致。
        let mut pending: Vec<PartsExit> = exits.into_iter().rev().collect();
        while let Some(exit) = pending.pop() {
            match exit {
                PartsExit::SetOk(msg) => self.set_ok(msg),
                PartsExit::SetErr(msg) => self.set_err(msg),
                PartsExit::Exec(cmd) => self.exec(cmd),
                PartsExit::ExecThen(cmd, after) => {
                    self.exec(cmd);
                    let rev_after = self.doc_rev;
                    let (_, finish_exits) =
                        self.run_parts_once(|c| c.parts_after(after, rev_after));
                    pending.extend(finish_exits.into_iter().rev());
                }
                PartsExit::PickDefUse {
                    assembly_id,
                    instance_id,
                    select_id,
                    focus_id,
                    label,
                    msg_key,
                    now_sec,
                } => self.pick_def_use(
                    assembly_id.as_deref(),
                    instance_id.as_deref(),
                    select_id.as_deref(),
                    focus_id.as_deref(),
                    &label,
                    msg_key,
                    now_sec,
                ),
                PartsExit::SelectOne(id) => *self.selection_mut() = vec![id],
                PartsExit::ClearSubSel => self.sub_sel = None,
                PartsExit::ClearGizmoPrompt => self.gizmo.prompt = None,
                PartsExit::ClearMatPreview => self.mat.live_preview = None,
                PartsExit::ClearTransients => {
                    self.sketch_session = None;
                    self.feature_session = None;
                    self.feature_preview = None;
                    self.arrange = None;
                    self.sub_sel = None;
                    self.hover_sub = None;
                    self.mat.live_preview = None;
                    self.gizmo.cancel();
                    self.disarm_hole_tools();
                    self.inspector.force_resync();
                }
                PartsExit::ShowExploded => self.show_exploded = true,
                PartsExit::PendingFit => self.pending_fit = true,
            }
        }
        result
    }

    pub(crate) fn parts_open(&self) -> bool {
        self.parts.open
    }

    pub(crate) fn set_parts_open(&mut self, open: bool) {
        self.parts.open = open;
    }

    pub(crate) fn selected_instance(&self) -> Option<(String, String)> {
        self.assembly.selected_instance.clone()
    }

    pub(crate) fn set_selected_instance(&mut self, value: Option<(String, String)>) {
        self.assembly.selected_instance = value;
    }

    pub(crate) fn take_selected_instance(&mut self) -> Option<(String, String)> {
        self.assembly.selected_instance.take()
    }

    pub(crate) fn parts_dialog_open(&self) -> bool {
        self.parts.dialog_open()
    }

    pub(crate) fn open_add_part_dialog(&mut self, assembly_id: String, proto_id: u32) {
        self.with_parts_ctx(|c| c.open_add_part_dialog(assembly_id, proto_id));
    }

    pub(crate) fn open_add_solid_part_dialog(&mut self, solid_id: String) {
        self.with_parts_ctx(|c| c.open_add_solid_part_dialog(solid_id));
    }

    pub(crate) fn solid_part_step_done(
        &mut self,
        request_id: u64,
        result: Result<(String, String, geom::StepAssembly), String>,
    ) {
        self.with_parts_ctx(|c| c.solid_part_step_done(request_id, result));
    }

    pub(crate) fn parts_panel_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        self.with_parts_ctx(|c| c.parts_panel_ui(ui, view));
    }

    pub(crate) fn part_reimport_parsed(
        &mut self,
        part_id: String,
        file: String,
        path: Option<String>,
        text: String,
        hash: String,
        result: Result<geom::StepAssembly, String>,
    ) {
        self.with_parts_ctx(|c| {
            c.part_reimport_parsed(part_id, file, path, text, hash, result)
        });
    }

    pub(crate) fn part_edit_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_parts_ctx(|c| c.part_edit_banner_ui(ctx, stage));
    }

    pub(crate) fn parts_dialogs_ui(&mut self, ctx: &egui::Context) {
        self.with_parts_ctx(|c| c.parts_dialogs_ui(ctx));
    }

    pub(crate) fn reimport_assembly(&mut self, id: String) {
        self.with_parts_ctx(|c| c.reimport_assembly(id));
    }

    pub(crate) fn pick_assembly_file(&mut self, target: Option<String>) {
        self.with_parts_ctx(|c| c.pick_assembly_file(target));
    }

    pub(crate) fn apply_assembly_step_bytes(
        &mut self,
        file: &str,
        bytes: &[u8],
        path: Option<String>,
        target: Option<String>,
    ) {
        self.with_parts_ctx(|c| c.apply_assembly_step_bytes(file, bytes, path, target));
    }

    pub(crate) fn assembly_import_done(
        &mut self,
        name: String,
        text: String,
        hash: String,
        result: Result<geom::StepAssembly, String>,
    ) {
        self.with_parts_ctx(|c| c.assembly_import_done(name, text, hash, result));
    }

    pub(crate) fn assembly_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_parts_ctx(|c| c.assembly_dialog_ui(ctx));
    }

    pub(crate) fn assembly_is_expanded(&self, id: &str) -> bool {
        !self.assembly.collapsed_contains(id)
    }

    pub(crate) fn toggle_assembly_expanded(&mut self, id: &str) {
        self.with_parts_ctx(|c| c.toggle_assembly_expanded(id));
    }

    pub(crate) fn expand_assembly(&mut self, id: &str) {
        self.with_parts_ctx(|c| c.expand_assembly(id));
    }

    pub(crate) fn draw_assembly_tree(&mut self, ui: &mut egui::Ui, a: &doc::AssemblyNode) {
        self.with_parts_ctx(|c| c.draw_assembly_tree(ui, a));
    }

    pub(crate) fn explode_percent(&self) -> f64 {
        if self.anim.suppresses_explode() {
            return 0.0;
        }
        self.assembly
            .explode_preview
            .unwrap_or(self.session.doc.explode_percent)
    }

    pub(crate) fn explode_controls_ui(&mut self, ui: &mut egui::Ui) {
        self.with_parts_ctx(|c| c.explode_controls_ui(ui));
    }

    pub(crate) fn explode_edit_target(&self) -> Option<(Option<String>, String)> {
        if let Some((aid, iid)) = &self.assembly.selected_instance {
            return Some((Some(aid.clone()), iid.clone()));
        }
        match self.session.selection.as_slice() {
            [id]
                if matches!(
                    self.session.doc.get(id),
                    Some(doc::SceneNode::Instance(_))
                ) =>
            {
                Some((None, id.clone()))
            }
            _ => None,
        }
    }

    pub(crate) fn select_assembly_instance(&mut self, assembly_id: String, instance_id: String) {
        self.with_parts_ctx(|c| c.select_assembly_instance(assembly_id, instance_id));
    }

    pub(crate) fn clear_selected_instance(&mut self) {
        self.with_parts_ctx(|c| c.clear_selected_instance());
    }

    pub(crate) fn validate_selected_instance(&mut self) {
        self.with_parts_ctx(|c| c.validate_selected_instance());
    }

    pub(crate) fn assembly_instance_for_pick(
        &self,
        top_id: &str,
        solid_id: &str,
    ) -> Option<String> {
        self.session
            .doc
            .assembly(top_id)
            .filter(|a| a.instances.iter().any(|i| i.id == solid_id))
            .map(|_| solid_id.to_owned())
    }

    pub(crate) fn assembly_instance_label(
        &self,
        assembly_id: &str,
        instance_id: &str,
    ) -> Option<String> {
        crate::assembly_ctrl::assembly_instance_label(
            &self.session.doc,
            &self.i18n,
            assembly_id,
            instance_id,
        )
    }
}
