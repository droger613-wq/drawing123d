//! root 領域 adapter（ai／update／analysis／modeling）：組各領域 context
//! （自己狀態＋唯讀 core＋出口佇列），段落接縫依序執行出口。
//! 領域模組不碰 App 其他欄位；狀態欄位已收緊為 app 模組內可見，
//! 邊界由編譯器強制。入口名稱/簽名與解耦前相同。

use eframe::egui;
use viewport_egui::{SketchFillOverlay, ThickLineSegment};

use super::state::App;
use crate::ai_panel::{AiCore, AiCtx, AiExit};
use crate::analysis_ui::{AnalysisCore, AnalysisCtx, AnalysisExit};
use crate::modeling_ui::{ModelingCore, ModelingCtx, ModelingExit};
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
                UpdateExit::ConfirmClose => self.close_confirmed = true,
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
                .map(|f| (f.id.to_owned(), self.display_mesh_key(f.id, &f.geom), f.world))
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
            }
        }
        result
    }

    pub(crate) fn analysis_windows_ui(&mut self, ctx: &egui::Context) {
        self.with_analysis_ctx(|c| c.analysis_windows_ui(ctx));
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

    pub(crate) fn toggle_contact_check(&mut self) {
        self.analysis.contact_open = !self.analysis.contact_open;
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
}
