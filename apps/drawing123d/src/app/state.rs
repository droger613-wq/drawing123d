//! App 狀態與共用型別：欄位按領域分組，行為在同模組其他檔的 impl App。

use drawing123d_engine::direct::KernelWorker;
#[cfg(target_arch = "wasm32")]
use eframe::egui;
use crate::feature_ctrl::FeatureSession;
use doc::{Doc, DocData, History};
use geom::sketch_constraints::SketchConstraint;
use geom::{DisplayMesh, Geom, LengthUnit, SketchEntity, SketchRegion, Transform};
use crate::gizmo_ctrl::GizmoController;
use glam::{DMat4, Vec3};
use i18n::I18n;
use crate::inspector::InspectorState;
use session::{Command, Session};
use crate::sketch_ctrl::SketchSession;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use super::cut_through::CutThrough;
use super::file_state::FileState;
use super::material_state::MaterialState;
use super::snap_state::SnapState;
use super::anim_output_state::AnimOutputState;
use super::import_export_state::ImportExportState;
use super::view_settings::ViewSettings;
use viewport::Camera;
use crate::ai_panel;
use crate::anim_ctrl;
use crate::arrange_ctrl;
use crate::assembly_ctrl;
use crate::chrome;
use crate::core_msg;
use crate::dock;
use crate::hole_pick;
use crate::holes;
use crate::import2d_ctrl;
use crate::input;
use crate::measure_ctrl;
use crate::analysis_ui;
use crate::modeling_ui;
use crate::panels;
use crate::parts_library;
use crate::shared_holes;
use crate::side_panels;
use crate::update;
use super::profile::{ProfileHint, UiProfile};
use super::settings::{DEFAULT_LANG, save_lang, save_unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickFilter {
    Auto,
    Face,
    Edge,
    Vertex,
    Solid,
}

impl PickFilter {
    /// 拾取過濾的選單文字（已翻譯）。
    pub(crate) fn label(self, i18n: &I18n) -> &str {
        i18n.t(match self {
            Self::Auto => "menu.display.pick_auto",
            Self::Face => "menu.display.pick_face",
            Self::Edge => "menu.display.pick_edge",
            Self::Vertex => "menu.display.pick_vertex",
            Self::Solid => "menu.display.pick_solid",
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SubSelection {
    Faces {
        solid_id: String,
        faces: Vec<u32>,
        last_planar: bool,
        last_point: Vec3,
        last_normal: Vec3,
    },
    Edges {
        solid_id: String,
        top_id: String,
        edges: Vec<u32>,
        /// 每條邊的點擊位置（世界座標），只供浮動工具列定位；
        /// 不是要移動的端點，絕不可傳給 EdgeTweak 的 points
        /// （那是實體局部座標的頂點，點擊點通常不在頂點上）。
        points: Vec<geom::Vec3>,
    },
    Vertex {
        solid_id: String,
        top_id: String,
        /// 端點的世界座標（顯示／錨點用；套用時換算回實體局部座標）。
        point: Vec3,
    },
    SketchRegion {
        sketch_id: String,
        point: [f64; 2],
    },
    /// 草圖的線（圖元 id），擠出時拉成面。
    SketchLines {
        sketch_id: String,
        lines: Vec<String>,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum HoverSub {
    Face { solid_id: String, face: u32 },
    Edge { solid_id: String, edge: u32 },
    Vertex { point: Vec3 },
    SketchRegion { sketch_id: String, point: [f64; 2] },
    /// 草圖的線；`entity` 是滑鼠下的那一條。
    Sketch { sketch_id: String, entity: String },
}

/// 匯入/匯出前選單位的對話框種類。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitDialogKind {
    ImportStl,
    ExportStl,
    ExportSvg,
    ExportDxf,
}

pub(crate) struct UnitDialog {
    pub(crate) kind: UnitDialogKind,
    pub(crate) unit: LengthUnit,
    /// 統一「匯出…」已在存檔對話框選好的路徑（WASM 為建議檔名路徑）；
    /// `None` 是快捷鍵等舊入口，單位確認後再開存檔對話框。
    pub(crate) path: Option<PathBuf>,
    /// 統一「匯入…」選到的 STL（名稱、內容）：選檔後才問假設單位。
    pub(crate) pending_stl: Option<(String, Vec<u8>)>,
}

/// 統一「匯入…」依副檔名判斷的格式（0.30.6）。STEP 一般／組裝
/// 同副檔名，選檔後另開對話框分流，兩種舊流程都保留。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportKind {
    Stl,
    Step,
    Dx123,
    Vector2d,
    Glb,
    Skp,
}

pub(crate) fn import_kind_of(name: &str) -> Option<ImportKind> {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "stl" => Some(ImportKind::Stl),
        "step" | "stp" => Some(ImportKind::Step),
        "123dx" => Some(ImportKind::Dx123),
        "svg" | "dxf" => Some(ImportKind::Vector2d),
        "glb" => Some(ImportKind::Glb),
        "skp" => Some(ImportKind::Skp),
        _ => None,
    }
}

/// 統一「匯出…」依存檔副檔名判斷的格式（0.30.6）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportKind {
    Stl,
    Step,
    Svg,
    Dxf,
    ThreeMf,
    Glb,
    /// 離線動畫播放檔（0.32.0）：模型、動畫與 three.js 檢視器全部內嵌。
    Html,
    /// Bevy 遊戲專案，壓縮成一個 zip。
    Bevy,
}

impl ExportKind {
    /// WASM 無存檔對話框先行選格式時的預設檔名（沿用舊固定檔名）。
    pub(crate) fn default_file_name(self) -> &'static str {
        match self {
            Self::Stl => "model.stl",
            Self::Step => "model.step",
            Self::Svg => "view.svg",
            Self::Dxf => "view.dxf",
            Self::ThreeMf => "model.3mf",
            Self::Glb => "model.glb",
            Self::Html => "animation.html",
            Self::Bevy => "my-game.zip",
        }
    }
}

pub(crate) fn export_kind_of(name: &str) -> Option<ExportKind> {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "stl" => Some(ExportKind::Stl),
        "step" | "stp" => Some(ExportKind::Step),
        "svg" => Some(ExportKind::Svg),
        "dxf" => Some(ExportKind::Dxf),
        "3mf" => Some(ExportKind::ThreeMf),
        "glb" => Some(ExportKind::Glb),
        "html" | "htm" => Some(ExportKind::Html),
        "zip" => Some(ExportKind::Bevy),
        _ => None,
    }
}

/// STEP 選檔後的一般／組裝分流對話框狀態。
pub(crate) struct StepImportDialog {
    pub(crate) file: String,
    pub(crate) bytes: Vec<u8>,
    /// 桌面版完整路徑（組裝節點 source_path 用）；WASM 為 None。
    pub(crate) path: Option<String>,
    pub(crate) assembly: bool,
}


/// 錄製動畫的交易快照：欄位不公開，外部只能整份持有與還原，
/// 不能拆開改文件或歷程（見 App::recording_snapshot）。
pub(crate) struct SessionSnapshot {
    data: DocData,
    history: History,
    dirty: bool,
}

/// App 是全域狀態總表：各領域狀態（chrome/panels/input/anim…）以子結構掛在這裡，
/// 行為分散在同模組其他檔的 impl App。欄位 pub(crate) 是拆檔邊界的代價，
/// 解耦階段再逐模組收斂成公開介面，現在不要再新增跨模組直接存取。
pub(crate) struct App {
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_ctx: Option<egui::Context>,
    /// 文件與歷程的唯一入口：只在 app 模組內可見，外部模組一律走
    /// doc()/selection()/exec() 等介面，邊界由編譯器強制（解耦 session 批）。
    pub(super) session: Session,
    pub(crate) worker: KernelWorker,
    pub(crate) meshes: HashMap<String, DisplayMesh>,
    pub(crate) requested_meshes: HashSet<String>,
    /// 每個實體最近一次算好的網格 key：幾何改變（挖孔、布林）後新網格
    /// 還在 worker 算的時候，先用舊網格顯示與拾取，實體不會消失、
    /// 共用孔／螺孔待挖也能在同一面連打下一個（v0.21.1）。
    pub(crate) last_mesh_key: HashMap<String, String>,
    pub(crate) uploaded_gpu: HashSet<String>,
    pub(crate) camera: Camera,
    /// 顯示模式、格線與渲染預覽參數（見 view_settings.rs）。
    pub(crate) view: ViewSettings,
    /// 匯入／匯出的對話框與單位選擇（見 import_export_state.rs）。
    pub(crate) io: ImportExportState,
    pub(super) status: String,
    pub(super) status_err: bool,
    /// 目前檔案與未存提示流程（見 file_state.rs）。
    pub(crate) file: FileState,
    pub(crate) next_req_id: u64,
    pub(crate) pending_bools: HashMap<u64, (Transform, String)>,
    pub(crate) pending_fit: bool,
    /// V0.19 組裝匯入 UI 狀態（pending 模式、對話框、展開/收合、實例選取）
    pub(super) assembly: assembly_ctrl::AssemblyState,
    /// V0.19 零件庫 UI 狀態（面板開關、納入/編輯/重新匯入對話框）
    pub(super) parts: parts_library::PartsLibraryState,
    /// 螺紋孔 UI 狀態（命名規格面板、待鑽工具、規格對話框）
    pub(super) holes: holes::HoleState,
    /// 共用孔 UI 狀態（零件庫草圖外型、待挖工具、擷取對話框）
    pub(super) shared: shared_holes::SharedHoleState,
    pub(super) svg_dialog: Option<import2d_ctrl::Svg2dDialog>,
    pub(super) fit_sketch_box: Option<geom::BBox>,
    /// 爆炸圖視窗（滑桿＋場景物件樹與屬性）是否開著
    pub(crate) show_exploded: bool,
    /// 建築CAD模式的右側托盤。
    pub(crate) tray: super::tray_ui::TrayState,
    /// 橡皮擦拖到一半劃過的東西。
    pub(super) erase_stroke: Option<super::brush_tools::EraseStroke>,
    pub(super) face_work: super::face_sketch::FaceWork,
    pub(super) tags_edit: super::marks_ui::TagsEdit,
    pub(super) storeys_edit: super::storeys_ui::StoreysEdit,
    pub(super) schedule_ui: super::schedule_ui::ScheduleUiState,
    pub(super) build: super::build_ui::BuildState,
    /// 單面材質：顏料桶的選項與拆開的網格。
    pub(super) faces: super::face_paint::FacePaintState,
    pub(crate) last_vp_aspect: f32,
    pub(crate) doc_rev: u64,
    pub(crate) gizmo: GizmoController,
    pub(crate) hovered_top_id: Option<String>,
    /// 吸附設定與輸入欄暫存（見 snap_state.rs）。
    pub(crate) snap: SnapState,
    pub(crate) inspector: InspectorState,
    /// 材質選擇器、材質庫、即時預覽與貼圖快取（見 material_state.rs）。
    pub(crate) mat: MaterialState,
    pub(crate) pick_filter: PickFilter,
    pub(crate) sub_sel: Option<SubSelection>,
    /// 3D 點選的螺紋孔（宿主同時是唯一選取，見 hole_pick.rs）。
    pub(super) picked_hole: Option<hole_pick::PickedHole>,
    pub(super) hole_props: side_panels::HolePropsState,
    pub(crate) hover_sub: Option<HoverSub>,
    /// 打孔／共用孔／面貼齊時游標下的面特徵吸附點（0.24.1，見 face_snap.rs）。
    pub(super) face_snap_hover: Option<viewport::facesnap::FaceSnapPoint>,
    /// 草圖畫在實體面上時的實體特徵點快取：鍵為（草圖 id、文件版次、網格數、爆炸百分比）。
    pub(super) sketch_solid_snap_cache: Option<(
        (String, u64, usize, u64),
        Vec<geom::sketch::SketchSnapPoint>,
    )>,
    /// 左右停靠面板狀態（0.24.1，見 dock.rs）。
    pub(super) dock: dock::DockState,
    pub(crate) sketch_regions: HashMap<String, Vec<SketchRegion>>,
    pub(crate) requested_regions: HashSet<String>,
    pub(crate) sketch_session: Option<SketchSession>,
    pub(crate) feature_session: Option<FeatureSession>,
    pub(crate) feature_preview: Option<(String, DisplayMesh, DMat4)>,
    /// 進行中特徵預覽的世界矩陣（session 回的 host 座標系，送 worker 時存下，
    /// 結果回來時配對使用；不可再用草圖矩陣推算）
    pub(crate) pending_preview_world: DMat4,
    /// 差集預覽時一起切到的其他實體：（現在畫面上的, 還在算的）。
    pub(crate) preview_through: (CutThrough, CutThrough),
    pub(crate) pending_verify: Option<(u64, Command)>,
    pub(crate) chrome: chrome::ChromeState,
    pub(crate) panels: panels::PanelState,
    pub(crate) input: input::InputState,
    /// 剛做完、還能改份數的移動複製。
    pub(crate) copy_series: Option<super::copy_series::CopySeries>,
    pub(crate) arrange: Option<arrange_ctrl::Arrange>,
    pub(crate) annotation_prefs: measure_ctrl::AnnotationPrefs,
    /// 介面語系。預設 zh-TW；啟動時 `main` 再套用使用者上次的選擇。
    pub(super) i18n: I18n,
    /// 新文件的預設顯示單位（0.26.0）：狀態列切換單位時同步更新並持久化；
    /// 已開啟文件以其 `doc.display_unit` 為準，不受此值影響。
    pub(super) default_unit: LengthUnit,
    /// 介面模式與第一次啟動的提示（見 profile.rs）。
    pub(crate) profile: UiProfile,
    pub(super) profile_hint: ProfileHint,
    /// 動畫匯出與連續圖輸出的對話框與進行中工作（見 anim_output_state.rs）。
    pub(crate) anim_output: AnimOutputState,
    /// 上一幀視口的實際像素尺寸（連續圖預設尺寸）。
    pub(crate) vp_px: (u32, u32),
    /// 單位切換計數：各面板 buffer 同步條件納入此值，切換後強制重填顯示字串，
    /// 避免舊數值被新單位誤讀。
    pub(super) unit_rev: u64,
    /// 內建 AI 面板狀態（0.28.0，見 ai_panel.rs）。
    pub(super) ai: ai_panel::AiState,
    pub(super) modeling: modeling_ui::ModelingState,
    pub(super) analysis: analysis_ui::AnalysisState,
    pub(super) sheet_ui: crate::sheet_ui::SheetUiState,
    /// 動畫分頁、錄製與播放預覽（0.32.0，見 anim_ctrl.rs）。
    pub(crate) anim: anim_ctrl::AnimState,
    /// 互動節點：放置、自由度與拖拉預覽（見 app/interact_ui.rs）。
    pub(crate) interact: crate::interact::InteractState,
    /// 互動鏡頭（見 app/interact_camera_ui.rs）。
    pub(crate) shots: crate::interact::camera_panel::ShotsState,
    /// 互動積木編輯器（見 app/blocks_ui.rs）。
    pub(crate) blocks: crate::blocks::BlocksState,
    /// 場景分頁列（見 app/scenes_ui.rs）。
    pub(super) scenes: super::scenes_ui::ScenesState,
    pub(crate) places: crate::interact::places_panel::PlacesState,
    /// 人物與動作的清單（見 app/figure_ui.rs）。
    pub(crate) figures: crate::interact::figure_panel::FigureState,
    /// 人物擺成某個姿勢時的網格。
    pub(super) figure_shown: super::figure_show_ui::Shown,
    /// 解說步驟的表格（見 app/guide_ui.rs）。
    pub(crate) guide: crate::interact::guide_panel::GuideState,
    /// 內建元件庫（門窗與家具，見 app/components_ui.rs）。
    pub(crate) components: super::components_ui::ComponentsUiState,
    /// 自動更新（0.33.8，見 update.rs）。
    pub(super) update: update::UpdateState,
}

impl App {
    pub(crate) fn new() -> Self {
        let i18n = I18n::new(DEFAULT_LANG);
        Self {
            #[cfg(target_arch = "wasm32")]
            last_ctx: None,
            session: Session::default(),
            worker: KernelWorker::spawn(),
            meshes: HashMap::new(),
            requested_meshes: HashSet::new(),
            last_mesh_key: HashMap::new(),
            uploaded_gpu: HashSet::new(),
            camera: Camera::default(),
            view: ViewSettings::default(),
            io: ImportExportState::default(),
            status: i18n.t("msg.status.ready_engine").to_owned(),
            status_err: false,
            file: FileState::default(),
            next_req_id: 1,
            pending_bools: HashMap::new(),
            pending_fit: false,
            assembly: Default::default(),
            parts: Default::default(),
            holes: Default::default(),
            shared: Default::default(),
            svg_dialog: None,
            fit_sketch_box: None,
            show_exploded: false,
            tray: Default::default(),
            erase_stroke: None,
            face_work: Default::default(),
            tags_edit: Default::default(),
            storeys_edit: Default::default(),
            schedule_ui: Default::default(),
            build: Default::default(),
            faces: Default::default(),
            last_vp_aspect: 16.0 / 9.0,
            doc_rev: 0,
            gizmo: GizmoController::new(),
            hovered_top_id: None,
            snap: SnapState::default(),
            inspector: InspectorState::default(),
            mat: MaterialState::default(),
            pick_filter: PickFilter::Auto,
            sub_sel: None,
            picked_hole: None,
            hole_props: Default::default(),
            hover_sub: None,
            face_snap_hover: None,
            sketch_solid_snap_cache: None,
            dock: dock::DockState::default(),
            sketch_regions: HashMap::new(),
            requested_regions: HashSet::new(),
            sketch_session: None,
            feature_session: None,
            feature_preview: None,
            pending_preview_world: DMat4::IDENTITY,
            preview_through: Default::default(),
            pending_verify: None,
            chrome: Default::default(),
            panels: Default::default(),
            input: Default::default(),
            copy_series: None,
            arrange: None,
            annotation_prefs: Default::default(),
            i18n,
            default_unit: LengthUnit::Mm,
            profile: UiProfile::default(),
            profile_hint: ProfileHint::default(),
            anim_output: AnimOutputState::default(),
            vp_px: (0, 0),
            unit_rev: 0,
            ai: ai_panel::AiState::default(),
            modeling: modeling_ui::ModelingState::default(),
            analysis: analysis_ui::AnalysisState::default(),
            sheet_ui: Default::default(),
            anim: anim_ctrl::AnimState::default(),
            interact: Default::default(),
            shots: Default::default(),
            blocks: Default::default(),
            scenes: Default::default(),
            places: Default::default(),
            figures: Default::default(),
            figure_shown: Default::default(),
            guide: Default::default(),
            components: Default::default(),
            update: update::UpdateState::default(),
        }
    }

    pub(crate) fn set_ok(&mut self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.status = core_msg::localize_all(&self.i18n, &msg);
        self.status_err = false;
        self.panels.toast(&self.status, false);
    }

    pub(crate) fn set_err(&mut self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.status = core_msg::localize_all(&self.i18n, &msg);
        self.status_err = true;
        self.panels.toast(&self.status, true);
    }

    /// 取字：找不到 key 時回傳 key 本身。
    pub(crate) fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.i18n.t(key)
    }

    /// 取字並替換 `{name}` 佔位符。
    pub(crate) fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.t_args(key, args)
    }

    /// 切換語系並記住選擇。只有實際切換成功才寫設定檔，不進專案檔。
    pub(crate) fn set_language(&mut self, lang: &str) {
        self.i18n.set_lang(lang);
        if self.i18n.current_lang() == lang {
            save_lang(lang);
        }
    }


    // ---- i18n/status/unit 邊界介面 ----
    // 外部模組不直接碰 i18n/status/unit 欄位：取字走 tr/tr_args/lang，
    // 狀態列走 status/status_is_err/set_ok/set_err，單位走 unit/unit_rev，
    // 邊界由欄位可見性（pub(super)）強制，不靠慣例。

    /// 目前語系代碼（唯讀）。切換語系走 set_language()。
    pub(crate) fn lang(&self) -> &str {
        self.i18n.current_lang()
    }

    /// 所有可用語系代碼（字母排序）。
    pub(crate) fn available_langs(&self) -> Vec<String> {
        self.i18n.available_langs()
    }

    /// 重讀外部語系檔（debug 選單用）。回傳成功載入的外部檔數。
    pub(crate) fn reload_langs(&mut self) -> Result<usize, Vec<String>> {
        self.i18n.reload_external()
    }

    /// 語系庫唯讀參照：給吃 &I18n 的自由函式/工具型別（node_label、
    /// prompt、matrices 等）用。取字本身走 tr/tr_args，不要繞回來。
    pub(crate) fn i18n(&self) -> &I18n {
        &self.i18n
    }

    /// 草圖 session 與語系庫同時借用：i18n() 借整個 self，與
    /// &mut sketch_session 不能在外部模組交錯；在 app 模組內用
    /// 不相交欄位借用一次給齊。
    pub(crate) fn with_sketch_session_i18n<R>(
        &mut self,
        f: impl FnOnce(&mut SketchSession, &I18n) -> R,
    ) -> Option<R> {
        let ss = self.sketch_session.as_mut()?;
        Some(f(ss, &self.i18n))
    }

    /// 面板唯讀 core 快照（context 模式試點，見 panels::PanelCore）。
    pub(crate) fn panel_core(&self) -> panels::PanelCore<'_> {
        panels::PanelCore::new(
            &self.i18n,
            &self.session.selection,
            self.session.doc.display_unit,
            self.unit_rev,
            self.doc_rev,
            self.gizmo.enabled,
            self.gizmo.mode,
            self.sketch_session.is_some(),
            self.feature_session.is_some(),
            &self.sub_sel,
            &self.camera,
        )
    }

    /// 面板狀態＋唯讀 core 同時借用：在 app 模組內用不相交欄位借用，
    /// 面板函式拿到 &mut PanelState 與 &PanelCore，碰不到其他 App 欄位。
    pub(crate) fn with_panels<R>(
        &mut self,
        f: impl FnOnce(&mut panels::PanelState, &panels::PanelCore) -> R,
    ) -> R {
        let core = panels::PanelCore::new(
            &self.i18n,
            &self.session.selection,
            self.session.doc.display_unit,
            self.unit_rev,
            self.doc_rev,
            self.gizmo.enabled,
            self.gizmo.mode,
            self.sketch_session.is_some(),
            self.feature_session.is_some(),
            &self.sub_sel,
            &self.camera,
        );
        f(&mut self.panels, &core)
    }

    /// 啟動時套用已儲存語系並刷新狀態列就緒訊息（不寫設定檔，
    /// 與 set_language 的差別：這是讀回上次選擇，不是新選擇）。
    pub(crate) fn apply_saved_language(&mut self, lang: &str) {
        self.i18n.set_lang(lang);
        self.status = self.i18n.t("msg.status.ready_engine").to_owned();
    }

    /// 狀態列目前文字（唯讀）。寫入走 set_ok/set_err（會本地化＋toast）。
    pub(crate) fn status(&self) -> &str {
        &self.status
    }

    /// 狀態列目前是否為錯誤訊息。
    pub(crate) fn status_is_err(&self) -> bool {
        self.status_err
    }

    /// 清掉狀態列文字（不動 toast）。測試重置與明確清除用。
    pub(crate) fn clear_status(&mut self) {
        self.status.clear();
    }

    /// 單位修訂號：切換顯示單位時遞增，各面板 buffer 靠它偵測重填。
    pub(crate) fn unit_rev(&self) -> u64 {
        self.unit_rev
    }

    /// 啟動時套用已儲存的預設單位（設預設＋套用到初始文件）。
    pub(crate) fn init_default_unit(&mut self, unit: LengthUnit) {
        self.default_unit = unit;
        self.apply_default_unit();
    }

    /// 測試 fixture 換語系庫用（外部語系檔測試）；正式程式不編譯此入口。
    #[cfg(test)]
    pub(crate) fn replace_i18n_for_tests(&mut self, i18n: I18n) {
        self.i18n = i18n;
    }

    /// 測試直接切語系用（不寫設定檔）；正式程式走 set_language()。
    #[cfg(test)]
    pub(crate) fn set_lang_for_tests(&mut self, lang: &str) {
        self.i18n.set_lang(lang);
    }

    /// 屬性面板同步：inspector 要 &mut、doc/selection 要唯讀，
    /// 在邊界內以欄位不相交借用完成，外部不用碰 session。
    pub(crate) fn inspector_sync(&mut self, bbox: Option<geom::BBox>) {
        self.inspector.sync_if_needed(
            &self.session.doc,
            &self.session.selection,
            bbox,
            self.doc_rev,
        );
    }

    /// 屬性面板繪製：同上，doc/selection/i18n/mat_picker 都在邊界內借。
    pub(crate) fn inspector_ui(
        &mut self,
        ui: &mut eframe::egui::Ui,
        bbox: Option<geom::BBox>,
        volume: Option<f64>,
    ) -> (Option<Command>, crate::inspector::SketchQuickAction) {
        self.inspector.ui(
            ui,
            &self.i18n,
            &self.session.doc,
            &self.session.selection,
            bbox,
            volume,
            &mut self.mat.picker.open,
            &self.sketch_regions,
        )
    }

    /// 目前文件的顯示單位（內部幾何永遠是 mm，切換只改顯示與輸入解讀）。
    pub(crate) fn unit(&self) -> LengthUnit {
        self.session.doc.display_unit
    }

    /// 切換顯示單位：改文件單位（標記 dirty 讓存檔記住，不進 Undo）、
    /// 同步 App 預設並持久化、遞增 unit_rev 使各面板 buffer 重填。
    pub(crate) fn set_display_unit(&mut self, unit: LengthUnit) {
        self.session.doc.display_unit = unit;
        self.default_unit = unit;
        self.session.dirty = true;
        self.unit_rev = self.unit_rev.wrapping_add(1);
        self.snap.grid_buf = unit.format_mm(self.snap.cfg.grid_step_mm);
        self.inspector.force_resync();
        if let Some(fs) = &mut self.feature_session {
            fs.sync_unit(unit);
        }
        if let Some(ss) = &mut self.sketch_session {
            ss.sync_unit(unit);
        }
        save_unit(self.profile, unit);
    }

    /// 新文件／初始文件套用 App 預設單位（開檔不走這裡，以檔案單位為準）。
    pub(crate) fn apply_default_unit(&mut self) {
        self.session.doc.display_unit = self.default_unit;
        self.unit_rev = self.unit_rev.wrapping_add(1);
        self.snap.grid_buf = self.default_unit.format_mm(self.snap.cfg.grid_step_mm);
        self.inspector.force_resync();
    }


    // ---- session 邊界介面 ----
    // 外部模組不直接碰 session 欄位：讀文件/選取走這裡，改文件走 exec()，
    // 邊界由欄位可見性（pub(super)）強制，不靠慣例。

    /// 目前文件（唯讀）。改文件一律送 Command 走 exec()。
    pub(crate) fn doc(&self) -> &Doc {
        &self.session.doc
    }

    /// 測試 fixture 直接組文件用（繞過 Undo 刻意為之）；
    /// 正式程式不編譯此入口，改文件仍只能走 exec()。
    #[cfg(test)]
    pub(crate) fn doc_mut_for_tests(&mut self) -> &mut Doc {
        &mut self.session.doc
    }

    /// 目前選取的實體 id 清單（唯讀）。
    pub(crate) fn selection(&self) -> &Vec<String> {
        &self.session.selection
    }

    /// 選取清單的可變參照：選取是 UI 狀態不進 Undo，允許直接改；
    /// 但入口收在這裡，之後要加不變量檢查只有一個地方。
    pub(crate) fn selection_mut(&mut self) -> &mut Vec<String> {
        &mut self.session.selection
    }

    /// 文件是否有未存檔變更。
    pub(crate) fn dirty(&self) -> bool {
        self.session.dirty
    }

    /// 標記未存檔狀態（存檔成功清掉、開檔修正 id 時設起）。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_dirty(&mut self, dirty: bool) {
        self.session.dirty = dirty;
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.session.history.can_undo()
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.session.history.can_redo()
    }

    /// 歷程累計步數：錄製動畫用來偵測「這一步有沒有真的改文件」。
    pub(crate) fn history_pushes(&self) -> u64 {
        self.session.history.pushes()
    }

    pub(crate) fn history_undo_len(&self) -> usize {
        self.session.history.undo_len()
    }

    pub(crate) fn clipboard_empty(&self) -> bool {
        self.session.clipboard.is_empty()
    }

    /// 零件編輯進行中時回傳 `(part_id, 零件名稱)`。
    pub(crate) fn part_editing(&self) -> Option<(&str, &str)> {
        self.session.part_editing()
    }

    /// 共用孔草圖編輯進行中時回傳 `(shared_id, 名稱)`。
    pub(crate) fn shared_hole_editing(&self) -> Option<(&str, &str)> {
        self.session.shared_hole_editing()
    }

    /// 指令的預覽幾何（不改文件）：特徵預覽與智慧尺寸用。
    pub(crate) fn preview_geoms_for(&self, cmd: &Command) -> Result<Vec<Geom>, String> {
        self.session.preview_geoms_for(cmd)
    }

    /// 執行指令但不發狀態訊息，回傳結果給呼叫端自己組訊息。
    /// 記帳比照 exec() 的成功路徑（doc_rev、清 gizmo 提示）；
    /// 不走 anim_guard——呼叫端（草圖逐條約束、123dx 匯入）本來就
    /// 需要逐條收錯誤或自訂後續訊息，行為與收斂前一致。
    pub(crate) fn exec_collect(&mut self, cmd: Command) -> Result<String, String> {
        let msg = self.session.execute(self.with_face_outline(cmd))?;
        self.doc_rev = self.doc_rev.wrapping_add(1);
        self.gizmo.prompt = None;
        Ok(msg)
    }

    /// 草圖圖元＋自動約束的共用落點（視埠點擊與 Enter 完成鏈共用，
    /// 原本兩份相同記帳）：先寫圖元，再逐條發 AddConstraint 逐條收錯誤，
    /// 全部成功才顯示 msg，任一條失敗顯示第一個錯誤。
    pub(crate) fn exec_sketch_entities_with_constraints(
        &mut self,
        sketch_id: String,
        entities: Vec<SketchEntity>,
        constraints: Vec<SketchConstraint>,
        msg: String,
    ) {
        match self.exec_collect(Command::SetSketchEntities {
            id: sketch_id.clone(),
            entities,
        }) {
            Ok(_) => {
                let mut failed: Option<String> = None;
                // 面的輪廓不能被約束拉走
                let free = |c: &SketchConstraint| !c.entity_ids().iter().any(|e| self.is_face_outline(&sketch_id, e));
                let constraints: Vec<_> = constraints.into_iter().filter(free).collect();
                for c in constraints {
                    if let Err(e) = self.exec_collect(Command::AddConstraint {
                        sketch_id: sketch_id.clone(),
                        constraint: c,
                    }) && failed.is_none()
                    {
                        failed = Some(e);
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

    /// 經幾何核心驗證後執行（無頭測試用；UI 走 worker 非同步路徑）。
    pub(crate) fn exec_checked(
        &mut self,
        kernel: &mut dyn kernel_api::GeometryKernel,
        cmd: Command,
    ) -> Result<String, String> {
        self.session.execute_checked(kernel, cmd)
    }

    /// AI 面板套用預覽批次：整批一筆 Undo（automation 白名單）。
    /// session 不外借，批次在邊界內跑，錯誤只回訊息字串。
    pub(crate) fn apply_ai_ops(&mut self, ops: &[serde_json::Value]) -> Result<(), String> {
        let mut api = automation::Api::new(automation::Paths::unrestricted());
        api.run_batch(
            &mut self.session,
            ops,
            &automation::BatchOptions::panel_apply(),
        )
        .map(|_| ())
        .map_err(|e| e.message)
    }

    /// 開檔載入文件資料，回傳被修正的 id 數。
    /// 不進 Undo（開檔是換一份文件，不是編輯），歷程/選取/未存檔
    /// 旗標由呼叫端依情境處理。
    pub(crate) fn load_doc_data(&mut self, data: DocData) -> usize {
        self.travel_stop();
        self.session.doc.load_data(data)
    }

    /// 錄製動畫開始前的整份快照（文件＋歷程＋未存檔旗標）。
    pub(crate) fn recording_snapshot(&self) -> SessionSnapshot {
        SessionSnapshot {
            data: self.session.doc.to_data(),
            history: self.session.history.clone(),
            dirty: self.session.dirty,
        }
    }

    /// 錄製停止/取消時還原快照：顯示單位保留目前值（錄製中切單位
    /// 不該被還原掉），選取只留還存在且未隱藏的實體。
    /// 不走 Command——這是交易還原，進 Undo 會污染歷程。
    pub(crate) fn restore_recording_snapshot(&mut self, snap: &SessionSnapshot) {
        let unit = self.session.doc.display_unit;
        self.session.doc.load_data(snap.data.clone());
        self.session.doc.display_unit = unit;
        self.session.history = snap.history.clone();
        self.session.dirty = snap.dirty;
        let doc = &self.session.doc;
        self.session
            .selection
            .retain(|id| doc.get(id).is_some_and(|n| !n.hidden()));
    }

    /// 接續錄製時把模型擺到段落某時刻的姿態：不進歷程，
    /// 停止或取消時由快照整份還原。
    pub(crate) fn apply_anim_pose_at(&mut self, clip_id: &str, t: f64) {
        if let Some((_, poses, _)) = self.session.doc.anim_pose(clip_id, t) {
            self.session.doc.apply_anim_pose(&poses);
        }
    }

    /// UI 改文件一律走這裡送 Command（AGENTS.md 耦合規則），
    /// Undo 粒度由 session 的交易邊界決定，不要繞過直接改 doc。
    pub(crate) fn exec(&mut self, cmd: Command) {
        // 錄製動畫中只允許擺放類指令（見 anim_ctrl.rs）
        let cmd = match self.anim_guard(self.with_face_outline(cmd)) {
            Ok(cmd) => cmd,
            Err(err) => {
                self.inspector.force_resync();
                self.set_err(err);
                return;
            }
        };
        let rec_kind = match &cmd {
            Command::Undo => anim_ctrl::RecKind::Undo,
            Command::Redo => anim_ctrl::RecKind::Redo,
            _ => anim_ctrl::RecKind::Other,
        };
        let ends_preview = anim_ctrl::ends_preview(&cmd);
        let edits_clip = anim_ctrl::edits_clip(&cmd);
        match self.session.execute(cmd) {
            Ok(msg) => {
                self.doc_rev = self.doc_rev.wrapping_add(1);
                self.gizmo.prompt = None;
                if ends_preview {
                    self.anim.stop_preview_pub();
                    self.act_drop();
                } else if edits_clip {
                    self.anim.physics_preview = None;
                }
                self.anim_after_exec(rec_kind);
                self.scene_sync();
                self.set_ok(msg);
            }
            Err(err) => {
                self.anim_exec_failed();
                self.inspector.force_resync();
                self.set_err(err);
            }
        }
    }

}
