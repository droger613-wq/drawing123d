//! chrome UI adapter：組 ChromeCtx（chrome 狀態＋唯讀 core＋出口佇列），
//! 段落接縫依序執行出口。chrome 模組只碰自己狀態與 core，
//! 改文件/Act 分派/顯示設定都經出口回到 App，Undo 順序不變。

use eframe::egui::{Context, Rect, Ui};
use viewport::{DisplayMode, RenderBackground};

use crate::arrange_ctrl::Arrange;
use crate::chrome::{ChromeCore, ChromeCtx, ChromeExit};
use crate::feature_ctrl::FeatureKind;
use super::state::App;
use crate::UiProfile;

impl App {
    /// 組 context 跑一段 chrome UI，結束後依序執行出口。
    pub(crate) fn with_chrome_ctx<R>(
        &mut self,
        egui_ctx: &Context,
        f: impl FnOnce(&mut ChromeCtx<'_>) -> R,
    ) -> R {
        // 先把 core 的值快照算好，再借 chrome 狀態（不相交欄位借用）。
        let available_langs = self.i18n.available_langs();
        let can_undo = self.can_undo();
        let can_redo = self.can_redo();
        let clipboard_empty = self.clipboard_empty();
        let part_editing = self.part_editing().is_some();
        let shared_hole_editing = self.shared_hole_editing().is_some();
        let feature_kind = self.feature_session.as_ref().map(|s| &s.kind);
        let anim_locked = self.anim_locks_modeling();
        let interact_scenes = self.scenes_shown();
        let mut exits: Vec<ChromeExit> = Vec::new();
        let result = {
            let mut ctx = ChromeCtx {
                state: &mut self.chrome,
                core: ChromeCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    selection: &self.session.selection,
                    camera: &self.camera,
                    available_langs,
                    profile: self.profile,
                    ai_open: self.ai.open,
                    can_undo,
                    can_redo,
                    clipboard_empty,
                    part_editing,
                    shared_hole_editing,
                    gizmo_enabled: self.gizmo.enabled,
                    gizmo_mode: self.gizmo.mode,
                    arrange_align: matches!(self.arrange, Some(Arrange::Align { .. })),
                    arrange_resize: matches!(self.arrange, Some(Arrange::Resize(_))),
                    arrange_mesh: matches!(self.arrange, Some(Arrange::Mesh(_))),
                    arrange_snap: matches!(self.arrange, Some(Arrange::Snap { .. })),
                    arrange_nurbs: match &self.arrange {
                        Some(Arrange::Nurbs(t)) => Some(t.kind),
                        _ => None,
                    },
                    arrange_pattern: match &self.arrange {
                        Some(Arrange::Pattern(t)) => Some(t.kind),
                        _ => None,
                    },
                    arrange_measure: match &self.arrange {
                        Some(Arrange::Measure(t)) => Some(t.mode),
                        _ => None,
                    },
                    placing: self.panels.place.as_ref().map(|p| p.kind),
                    sketch_tool: self.sketch_session.as_ref().map(|s| s.tool),
                    sketch_active: self.sketch_session.is_some(),
                    feature_active: self.feature_session.is_some(),
                    feat_extrude: matches!(
                        feature_kind,
                        Some(FeatureKind::ExtrudeSketch { .. } | FeatureKind::ExtrudeLines { .. })
                    ),
                    feat_revolve: matches!(
                        feature_kind,
                        Some(FeatureKind::RevolveSketch { .. })
                    ),
                    feat_face_extrude: matches!(
                        feature_kind,
                        Some(FeatureKind::FaceExtrude { .. })
                    ),
                    feat_edge_tweak: matches!(
                        feature_kind,
                        Some(FeatureKind::EdgeTweak { .. })
                    ),
                    feat_fillet: matches!(feature_kind, Some(FeatureKind::Fillet { .. })),
                    feat_chamfer: matches!(feature_kind, Some(FeatureKind::Chamfer { .. })),
                    feat_shell: matches!(feature_kind, Some(FeatureKind::Shell { .. })),
                    feat_text: matches!(feature_kind, Some(FeatureKind::TextExtrude { .. })),
                    analysis_section_open: self.analysis.section_open,
                    analysis_deviation_open: self.analysis.deviation.open,
                    sheet_open: self.sheet_ui.open,
                    armed: self.input.armed,
                    arrange_open: self.arrange.is_some(),
                    tray_open: !self.tray.collapsed,
                    mat_picker_open: self.mat.picker.open,
                    components_open: self.components.open,
                    parts_open: self.parts.open,
                    shared_open: self.shared.open,
                    holes_open: self.holes.open,
                    show_exploded: self.show_exploded,
                    anim_mode: self.anim.mode,
                    interact_open: self.interact.open,
                    interact_track: self.interact.draft.as_ref().is_some_and(|d| d.along.is_some()),
                    interact_blocks: self.blocks.open,
                    interact_camera: self.shots.open,
                    interact_scenes,
                    interact_places: self.places.open,
                    interact_guide: self.guide.open,
                    interact_figures: self.figures.open,
                    anim_locked,
                    display_mode: self.view.display_mode,
                    render_exposure: self.view.render_exposure,
                    render_env: self.view.render_env,
                    render_ssao: self.view.render_ssao,
                    show_grid: self.view.show_grid,
                    pick_filter: self.pick_filter,
                    snap_enabled: self.snap.cfg.enabled,
                    snap_geom: self.snap.cfg.geom_snap,
                    unit: self.session.doc.display_unit,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        self.apply_chrome_exits(egui_ctx, exits);
        result
    }

    /// 依排隊順序執行出口：exec/Act 順序就是原 UI 的執行順序，
    /// 顯示/吸附設定與持久化寫法與原逐行程式相同。
    fn apply_chrome_exits(&mut self, egui_ctx: &Context, exits: Vec<ChromeExit>) {
        for exit in exits {
            match exit {
                ChromeExit::Exec(cmd) => self.exec(cmd),
                ChromeExit::SetOk(msg) => self.set_ok(msg),
                ChromeExit::SetErr(msg) => self.set_err(msg),
                ChromeExit::RunAct { act, anchor } => self.run_act(act, anchor, egui_ctx),
                ChromeExit::StartUpdateCheck => self.start_update_check(egui_ctx, true),
                ChromeExit::FitAll { now } => self.fit_all(now),
                ChromeExit::ToggleGrid => {
                    self.view.show_grid = !self.view.show_grid;
                    // 渲染預覽背景跟著格線：隱藏＝全白，顯示＝環境天空地板
                    self.view.render_bg = RenderBackground::effective(
                        DisplayMode::RenderPreview,
                        self.view.show_grid,
                    );
                    crate::save_bg(self.view.render_bg);
                }
                ChromeExit::ToggleSnapEnabled => {
                    self.snap.cfg.enabled = !self.snap.cfg.enabled;
                    let msg = self
                        .tr(if self.snap.cfg.enabled {
                            "msg.snap.on"
                        } else {
                            "msg.snap.off"
                        })
                        .to_owned();
                    self.set_ok(msg);
                }
                ChromeExit::SetSnapGrid(v) => self.snap.cfg.grid_step_mm = v,
                ChromeExit::SetSnapAngle(v) => self.snap.cfg.angle_step_deg = v,
                ChromeExit::SetDisplayMode(mode) => self.view.display_mode = mode,
                ChromeExit::SetExposure(v) => {
                    self.view.render_exposure = v;
                    crate::save_exposure(v);
                }
                ChromeExit::SetRenderEnv(env) => {
                    self.view.render_env = env;
                    crate::save_env(env);
                }
                ChromeExit::SetRenderBg(bg) => {
                    // 背景與格線連動：全白＝隱藏格線，環境＝顯示格線
                    self.view.show_grid = !bg.is_white();
                    self.view.render_bg = bg;
                    crate::save_bg(bg);
                }
                ChromeExit::SetSsao(on) => {
                    self.view.render_ssao = on;
                    crate::save_ssao(on);
                }
                ChromeExit::SetPickFilter(pf) => self.pick_filter = pf,
                ChromeExit::ToggleGeomSnap => {
                    self.snap.cfg.geom_snap = !self.snap.cfg.geom_snap;
                }
                ChromeExit::SetLanguage(code) => self.set_language(&code),
                ChromeExit::SetProfile(profile) => self.set_profile(profile),
                ChromeExit::ToggleTray => self.tray.collapsed = !self.tray.collapsed,
                ChromeExit::OpenExplode => {
                    // 面板已開但托盤收著時沒有「剛打開」可偵測，直接展開
                    self.tray.collapsed = false;
                    self.anim_focus(crate::anim_ctrl::AnimSection::Explode);
                }
                ChromeExit::ReloadLangs => match self.reload_langs() {
                    Ok(n) => {
                        let msg =
                            self.tr_args("msg.lang.reloaded", &[("count", &n.to_string())]);
                        self.set_ok(msg);
                    }
                    Err(errs) => {
                        let sep = self.tr("msg.lang.error_sep").to_owned();
                        self.set_err(errs.join(&sep));
                    }
                },
            }
        }
    }

    /// 上方工具列。begin/finish 之間 flush 出口：語言切換與
    /// 更新檢查先執行，flyout 標籤同一幀就用新語言。
    pub(crate) fn toolbar_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.profile == UiProfile::Architectural {
            self.with_chrome_ctx(&ctx, |c| c.menubar_ui(ui));
            return;
        }
        let phase = self.with_chrome_ctx(&ctx, |c| c.toolbar_begin(ui));
        self.with_chrome_ctx(&ctx, |c| c.toolbar_finish(&ctx, phase));
    }

    /// 建築CAD模式的左側工具列。
    pub(crate) fn arch_toolbar_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.with_chrome_ctx(&ctx, |c| c.arch_toolbar_ui(ui));
    }

    /// 浮在 3D 畫面上的控制項：右側視角列、右下角吸附欄位、彈出選單與說明。
    /// 跨領域的 bottom/help/input 段落留在 adapter 組裝，順序與原來相同；
    /// navbar/menu 段後先 flush，後段看到的是套用後的狀態。
    pub(crate) fn overlays_ui(&mut self, ctx: &Context, stage: Rect) {
        let icons = self.chrome.icons(ctx);
        self.chrome.last_stage = Some(stage);
        if !self.chrome.capturing() {
            // 建築CAD模式的檢視工具在左側工具列與選單列
            if self.profile == UiProfile::Industrial {
                self.with_chrome_ctx(ctx, |c| c.navbar_ui(ctx, &icons, stage));
            }
            // 吸附欄位 buffer 是 App 欄位：take 出來傳入、用完放回，
            // 避免與 &mut self 的 context 組裝借用衝突。
            let mut grid_buf = std::mem::take(&mut self.snap.grid_buf);
            let mut angle_buf = std::mem::take(&mut self.snap.angle_buf);
            self.with_chrome_ctx(ctx, |c| {
                c.snap_fields_ui(ctx, stage, &mut grid_buf, &mut angle_buf)
            });
            self.snap.grid_buf = grid_buf;
            self.snap.angle_buf = angle_buf;
            self.bottom_ui(ctx, &icons, stage);
        }
        self.with_chrome_ctx(ctx, |c| c.menu_ui(ctx, &icons));
        self.help_ui(ctx, stage);
        self.input_overlays_ui(ctx, stage);
    }

    /// 截圖流程入口（解析度對話框 → 離屏擷取 → 存 PNG）。
    pub(crate) fn drive_screenshot(&mut self, ctx: &Context, stage: Rect) {
        self.with_chrome_ctx(ctx, |c| c.drive_screenshot(ctx, stage));
    }
}
