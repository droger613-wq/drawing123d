#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Drawing123D V17 純 Rust 桌面主程式（egui + wgpu + 直連 OCCT 8.0.1 / manifold-rust）。

mod ai_panel;
mod anim_ctrl;
mod anim_export_ui;
mod anim_frames;
mod anim_panel;
mod anim_path;
mod arrange_ctrl;
mod assembly_ctrl;
mod chrome;
mod core_msg;
mod dock;
mod face_snap;
mod feature_ctrl;
mod gizmo_ctrl;
mod hole_pick;
mod holes;
mod import2d_ctrl;
mod input;
mod inspector;
mod library_panel;
mod mat_import_preview;
mod material_library;
mod measure_ctrl;
mod analysis_ui;
mod modeling_ui;
mod mesh_ctrl;
mod mesh_msg;
mod nurbs_ctrl;
mod nurbs_msg;
mod panels;
mod parts_library;
mod pattern_ctrl;
mod platform;
mod project_files;
mod resize_ctrl;
mod shared_holes;
mod side_panels;
mod sketch_ctrl;
mod sketch_dim;
mod update;
#[cfg(target_arch = "wasm32")]
mod web;

use doc::{Doc, SceneNode, mat_to_t, t_to_mat};
use drawing123d_engine::direct::{KernelWorker, WorkerDone, WorkerTask};
use eframe::egui;
use feature_ctrl::{FeatureKind, FeaturePanelAction, FeatureSession, RevolveAxisMode};
use geom::import2d::in_face;
use geom::sketch::{sample_entity, sorted_unique_u32, tangent_edge_chain, tangent_face_chain};
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{
    BBox, BoolOp, DisplayMesh, ExportItem, Geom, LengthUnit, MaterialSpec, SketchEntity,
    SketchRegion, Transform, WeldedMesh, encode_mesh_b64, export_pairs, geom_key, hash_bytes,
    hash_text, sketch_entities_sig,
};
use gizmo_ctrl::GizmoController;
use glam::{DMat4, DVec3, Vec3};
use i18n::I18n;
use inspector::InspectorState;
use project_files::{SaveNameDialog, UnsavedPrompt};
use session::{Command, Session};
use sketch_ctrl::{
    SketchClickAction, SketchSession, SketchTool, SketchUiAction, constraint_badges,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use ui_kit::configure_style_and_fonts;
use ui_kit::material_ui::{
    BuiltinTextureItem, CustomMaterialItem, MaterialNames, MaterialPickerAction,
    MaterialPickerState, MaterialTexts, material_window_ui,
};
use viewport::gizmo::gizmo_scale;
use viewport::snap::SnapConfig;
use viewport::subpick::{
    SketchPickKind, SketchPickTarget, SolidPickTarget, edge_world_ends, edge_world_segments,
    face_triangle_positions, frame_from_face, pick_edge, pick_scene_solid, pick_sketch,
    pick_vertex, selection_anchor,
};
use viewport::{Camera, DisplayMode, GRID_SIZE, RenderBackground, RenderEnvironment};
use viewport_egui::{
    DimOverlay, FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment, ViewportEvent,
    ViewportParams, init_gpu_viewport, show_viewport,
};
use viewport_gpu::{GizmoDrawState, RenderInstance};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickFilter {
    Auto,
    Face,
    Edge,
    Vertex,
    Solid,
}

impl PickFilter {
    /// 拾取過濾的選單文字（已翻譯）。
    fn label(self, i18n: &I18n) -> &str {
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
enum SubSelection {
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
}

#[derive(Clone, Debug)]
enum HoverSub {
    Face { solid_id: String, face: u32 },
    Edge { solid_id: String, edge: u32 },
    Vertex { point: Vec3 },
    SketchRegion { sketch_id: String, point: [f64; 2] },
    Sketch { sketch_id: String },
}

/// 匯入/匯出前選單位的對話框種類。
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitDialogKind {
    ImportStl,
    ExportStl,
    ExportSvg,
    ExportDxf,
}

struct UnitDialog {
    kind: UnitDialogKind,
    unit: LengthUnit,
    /// 統一「匯出…」已在存檔對話框選好的路徑（WASM 為建議檔名路徑）；
    /// `None` 是快捷鍵等舊入口，單位確認後再開存檔對話框。
    path: Option<PathBuf>,
    /// 統一「匯入…」選到的 STL（名稱、內容）：選檔後才問假設單位。
    pending_stl: Option<(String, Vec<u8>)>,
}

/// 統一「匯入…」依副檔名判斷的格式（0.30.6）。STEP 一般／組裝
/// 同副檔名，選檔後另開對話框分流，兩種舊流程都保留。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImportKind {
    Stl,
    Step,
    Dx123,
    Vector2d,
    Glb,
}

fn import_kind_of(name: &str) -> Option<ImportKind> {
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
        _ => None,
    }
}

/// 統一「匯出…」依存檔副檔名判斷的格式（0.30.6）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportKind {
    Stl,
    Step,
    Svg,
    Dxf,
    ThreeMf,
    Glb,
    /// 離線動畫播放檔（0.32.0）：模型、動畫與 three.js 檢視器全部內嵌。
    Html,
}

impl ExportKind {
    /// WASM 無存檔對話框先行選格式時的預設檔名（沿用舊固定檔名）。
    fn default_file_name(self) -> &'static str {
        match self {
            Self::Stl => "model.stl",
            Self::Step => "model.step",
            Self::Svg => "view.svg",
            Self::Dxf => "view.dxf",
            Self::ThreeMf => "model.3mf",
            Self::Glb => "model.glb",
            Self::Html => "animation.html",
        }
    }
}

fn export_kind_of(name: &str) -> Option<ExportKind> {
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
        _ => None,
    }
}

/// STEP 選檔後的一般／組裝分流對話框狀態。
struct StepImportDialog {
    file: String,
    bytes: Vec<u8>,
    /// 桌面版完整路徑（組裝節點 source_path 用）；WASM 為 None。
    path: Option<String>,
    assembly: bool,
}

struct App {
    #[cfg(target_arch = "wasm32")]
    last_ctx: Option<egui::Context>,
    session: Session,
    worker: KernelWorker,
    meshes: HashMap<String, DisplayMesh>,
    requested_meshes: HashSet<String>,
    /// 每個實體最近一次算好的網格 key：幾何改變（挖孔、布林）後新網格
    /// 還在 worker 算的時候，先用舊網格顯示與拾取，實體不會消失、
    /// 共用孔／螺孔待挖也能在同一面連打下一個（v0.21.1）。
    last_mesh_key: HashMap<String, String>,
    uploaded_gpu: HashSet<String>,
    camera: Camera,
    display_mode: DisplayMode,
    show_grid: bool,
    /// 渲染預覽曝光（0.3，D-R10 設定滑桿，持久化）。
    render_exposure: f32,
    /// 渲染預覽環境（0.3 階段 B，持久化）。
    render_env: RenderEnvironment,
    /// 渲染預覽背景（環境／全白，持久化）。
    render_bg: RenderBackground,
    /// SSAO 開關（0.3 階段 B，持久化；WASM 預設關保效能）。
    render_ssao: bool,
    status: String,
    status_err: bool,
    current_file: Option<PathBuf>,
    unsaved_prompt: Option<UnsavedPrompt>,
    /// WASM 命名對話框（不支援 showSaveFilePicker 時先命名再下載）
    save_name_dialog: Option<SaveNameDialog>,
    /// WASM 未存提示存檔完成後要接著做的動作（存檔是非同步的）
    #[allow(dead_code)]
    pending_after_save: Option<project_files::DocumentAction>,
    close_confirmed: bool,
    next_req_id: u64,
    pending_bools: HashMap<u64, (Transform, String)>,
    pending_fit: bool,
    /// V0.19 組裝匯入 UI 狀態（pending 模式、對話框、展開/收合、實例選取）
    assembly: assembly_ctrl::AssemblyState,
    /// V0.19 零件庫 UI 狀態（面板開關、納入/編輯/重新匯入對話框）
    parts: parts_library::PartsLibraryState,
    /// 螺紋孔 UI 狀態（命名規格面板、待鑽工具、規格對話框）
    holes: holes::HoleState,
    /// 共用孔 UI 狀態（零件庫草圖外型、待挖工具、擷取對話框）
    shared: shared_holes::SharedHoleState,
    /// 一般 STEP 匯入解析中（與組裝 pending 互斥，避免結果分流錯置）
    step_parsing: bool,
    svg_dialog: Option<import2d_ctrl::Svg2dDialog>,
    fit_sketch_box: Option<geom::BBox>,
    /// 爆炸圖視窗（滑桿＋場景物件樹與屬性）是否開著
    show_exploded: bool,
    last_vp_aspect: f32,
    doc_rev: u64,
    gizmo: GizmoController,
    hovered_top_id: Option<String>,
    snap_cfg: SnapConfig,
    snap_grid_buf: String,
    snap_angle_buf: String,
    inspector: InspectorState,
    mat_picker: MaterialPickerState,
    /// 個人材質庫（0.31.0）。
    matlib: material_library::MaterialLibraryState,
    mat_live_preview: Option<(Vec<String>, MaterialSpec, String)>,
    /// 已解碼材質貼圖快取（0.3 階段 C）：key → 槽位組，build 時查表。
    mat_tex_cache:
        std::cell::RefCell<HashMap<String, std::sync::Arc<(String, geom::texture::TextureSlots)>>>,
    mat_names: MaterialNames,
    mat_names_lang: String,
    pick_filter: PickFilter,
    sub_sel: Option<SubSelection>,
    /// 3D 點選的螺紋孔（宿主同時是唯一選取，見 hole_pick.rs）。
    picked_hole: Option<hole_pick::PickedHole>,
    hole_props: side_panels::HolePropsState,
    hover_sub: Option<HoverSub>,
    /// 打孔／共用孔／面貼齊時游標下的面特徵吸附點（0.24.1，見 face_snap.rs）。
    face_snap_hover: Option<viewport::facesnap::FaceSnapPoint>,
    /// 草圖畫在實體面上時的實體特徵點快取：鍵為（草圖 id、文件版次、網格數、爆炸百分比）。
    sketch_solid_snap_cache: Option<(
        (String, u64, usize, u64),
        Vec<geom::sketch::SketchSnapPoint>,
    )>,
    /// 左右停靠面板狀態（0.24.1，見 dock.rs）。
    dock: dock::DockState,
    sketch_regions: HashMap<String, Vec<SketchRegion>>,
    requested_regions: HashSet<String>,
    sketch_session: Option<SketchSession>,
    feature_session: Option<FeatureSession>,
    feature_preview: Option<(String, DisplayMesh, DMat4)>,
    /// 進行中特徵預覽的世界矩陣（session 回的 host 座標系，送 worker 時存下，
    /// 結果回來時配對使用；不可再用草圖矩陣推算）
    pending_preview_world: DMat4,
    pending_verify: Option<(u64, Command)>,
    chrome: chrome::ChromeState,
    panels: panels::PanelState,
    input: input::InputState,
    arrange: Option<arrange_ctrl::Arrange>,
    annotation_prefs: measure_ctrl::AnnotationPrefs,
    /// 介面語系。預設 zh-TW；啟動時 `main` 再套用使用者上次的選擇。
    i18n: I18n,
    /// 新文件的預設顯示單位（0.26.0）：狀態列切換單位時同步更新並持久化；
    /// 已開啟文件以其 `doc.display_unit` 為準，不受此值影響。
    default_unit: LengthUnit,
    /// 匯入/匯出單位對話框（選檔前先選單位，桌面與 WASM 共用）。
    unit_dialog: Option<UnitDialog>,
    /// STEP 匯入分流對話框（一般／組裝）。
    step_import_dialog: Option<StepImportDialog>,
    /// WASM 統一匯出的格式選擇對話框（桌面版在存檔對話框下拉選）；
    /// 值為目前選的格式，同時記住上次選擇。
    export_format_dialog: Option<ExportKind>,
    last_export_kind: ExportKind,
    /// 動畫 GLB／HTML 匯出對話框（選段落、播放器語言）。
    anim_export_dialog: Option<anim_export_ui::AnimExportDialog>,
    /// PNG 連續圖輸出的設定對話框與進行中的工作（0.32.0）。
    frames_dialog: Option<anim_frames::FramesDialog>,
    frames_job: Option<anim_frames::FramesJob>,
    /// 上一幀視口的實際像素尺寸（連續圖預設尺寸）。
    vp_px: (u32, u32),
    /// 上次選的 STL 匯入假設單位／匯出單位（預設 mm；拖放匯入也用假設單位）。
    stl_import_unit: LengthUnit,
    stl_export_unit: LengthUnit,
    /// 單位切換計數：各面板 buffer 同步條件納入此值，切換後強制重填顯示字串，
    /// 避免舊數值被新單位誤讀。
    unit_rev: u64,
    /// 內建 AI 面板狀態（0.28.0，見 ai_panel.rs）。
    ai: ai_panel::AiState,
    modeling: modeling_ui::ModelingState,
    analysis: analysis_ui::AnalysisState,
    /// 動畫分頁、錄製與播放預覽（0.32.0，見 anim_ctrl.rs）。
    anim: anim_ctrl::AnimState,
    /// 自動更新（0.33.8，見 update.rs）。
    update: update::UpdateState,
}

impl App {
    fn new() -> Self {
        let snap_cfg = SnapConfig::default();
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
            display_mode: DisplayMode::ShadedEdges,
            show_grid: true,
            render_exposure: 1.0,
            render_env: RenderEnvironment::Studio,
            render_bg: RenderBackground::Environment,
            render_ssao: !cfg!(target_arch = "wasm32"),
            status: i18n.t("msg.status.ready_engine").to_owned(),
            status_err: false,
            current_file: None,
            unsaved_prompt: None,
            save_name_dialog: None,
            pending_after_save: None,
            close_confirmed: false,
            next_req_id: 1,
            pending_bools: HashMap::new(),
            pending_fit: false,
            assembly: Default::default(),
            parts: Default::default(),
            holes: Default::default(),
            shared: Default::default(),
            step_parsing: false,
            svg_dialog: None,
            fit_sketch_box: None,
            show_exploded: false,
            last_vp_aspect: 16.0 / 9.0,
            doc_rev: 0,
            gizmo: GizmoController::new(),
            hovered_top_id: None,
            snap_grid_buf: format!("{}", snap_cfg.grid_step_mm),
            snap_angle_buf: format!("{}", snap_cfg.angle_step_deg),
            snap_cfg,
            inspector: InspectorState::default(),
            mat_picker: MaterialPickerState::default(),
            matlib: material_library::MaterialLibraryState::default(),
            mat_live_preview: None,
            mat_tex_cache: std::cell::RefCell::new(HashMap::new()),
            mat_names: MaterialNames::default(),
            mat_names_lang: String::new(),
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
            pending_verify: None,
            chrome: Default::default(),
            panels: Default::default(),
            input: Default::default(),
            arrange: None,
            annotation_prefs: Default::default(),
            i18n,
            default_unit: LengthUnit::Mm,
            unit_dialog: None,
            step_import_dialog: None,
            export_format_dialog: None,
            anim_export_dialog: None,
            frames_dialog: None,
            frames_job: None,
            vp_px: (0, 0),
            last_export_kind: ExportKind::Stl,
            stl_import_unit: LengthUnit::Mm,
            stl_export_unit: LengthUnit::Mm,
            unit_rev: 0,
            ai: ai_panel::AiState::default(),
            modeling: modeling_ui::ModelingState::default(),
            analysis: analysis_ui::AnalysisState::default(),
            anim: anim_ctrl::AnimState::default(),
            update: update::UpdateState::default(),
        }
    }

    fn set_ok(&mut self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.status = core_msg::localize_all(&self.i18n, &msg);
        self.status_err = false;
        self.panels.toast(&self.status, false);
    }

    fn set_err(&mut self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.status = core_msg::localize_all(&self.i18n, &msg);
        self.status_err = true;
        self.panels.toast(&self.status, true);
    }

    /// 取字：找不到 key 時回傳 key 本身。
    fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.i18n.t(key)
    }

    /// 取字並替換 `{name}` 佔位符。
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.t_args(key, args)
    }

    /// 切換語系並記住選擇。只有實際切換成功才寫設定檔，不進專案檔。
    fn set_language(&mut self, lang: &str) {
        self.i18n.set_lang(lang);
        if self.i18n.current_lang() == lang {
            save_lang(lang);
        }
    }

    /// 目前文件的顯示單位（內部幾何永遠是 mm，切換只改顯示與輸入解讀）。
    pub(crate) fn unit(&self) -> LengthUnit {
        self.session.doc.display_unit
    }

    /// 切換顯示單位：改文件單位（標記 dirty 讓存檔記住，不進 Undo）、
    /// 同步 App 預設並持久化、遞增 unit_rev 使各面板 buffer 重填。
    fn set_display_unit(&mut self, unit: LengthUnit) {
        self.session.doc.display_unit = unit;
        self.default_unit = unit;
        self.session.dirty = true;
        self.unit_rev = self.unit_rev.wrapping_add(1);
        self.snap_grid_buf = unit.format_mm(self.snap_cfg.grid_step_mm);
        self.inspector.force_resync();
        if let Some(fs) = &mut self.feature_session {
            fs.sync_unit(unit);
        }
        if let Some(ss) = &mut self.sketch_session {
            ss.sync_unit(unit);
        }
        save_unit(unit);
    }

    /// 新文件／初始文件套用 App 預設單位（開檔不走這裡，以檔案單位為準）。
    fn apply_default_unit(&mut self) {
        self.session.doc.display_unit = self.default_unit;
        self.unit_rev = self.unit_rev.wrapping_add(1);
        self.snap_grid_buf = self.default_unit.format_mm(self.snap_cfg.grid_step_mm);
        self.inspector.force_resync();
    }

    fn exec(&mut self, cmd: Command) {
        // 錄製動畫中只允許擺放類指令（見 anim_ctrl.rs）
        let cmd = match self.anim_guard(cmd) {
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
        match self.session.execute(cmd) {
            Ok(msg) => {
                self.doc_rev = self.doc_rev.wrapping_add(1);
                self.gizmo.prompt = None;
                if ends_preview {
                    self.anim.previewing = false;
                    self.anim.playing = false;
                }
                self.anim_after_exec(rec_kind);
                self.set_ok(msg);
            }
            Err(err) => {
                self.anim_exec_failed();
                self.inspector.force_resync();
                self.set_err(err);
            }
        }
    }

    fn ensure_sketch_regions(&mut self) {
        let missing: Vec<(String, Vec<SketchEntity>)> = self
            .session
            .doc
            .sketches(false)
            .into_iter()
            .filter(|sk| !sk.node.entities.is_empty())
            .filter_map(|sk| {
                let sig = sketch_entities_sig(&sk.node.entities);
                if !self.sketch_regions.contains_key(&sig)
                    && self.requested_regions.insert(sig.clone())
                {
                    Some((sig, sk.node.entities.clone()))
                } else {
                    None
                }
            })
            .collect();
        for (sig, entities) in missing {
            self.worker
                .submit(WorkerTask::SketchRegions { sig, entities });
        }
    }

    fn sync_feature_preview(&mut self) {
        let Some(fs) = self.feature_session.as_mut() else {
            self.feature_preview = None;
            return;
        };
        let sig = fs.preview_signature();
        if fs.preview_sig == sig {
            return;
        }
        // 上一個預覽還在 worker 算：先不送新的（拖拉每幀送一支布林
        // 預覽會在佇列裡堆積、永遠追不上最新距離）。sig 不更新，
        // 結果回來後下一幀自然送出最新參數。
        if fs.preview_req_id.is_some() {
            return;
        }
        fs.preview_sig = sig;
        fs.err_msg = None;
        match fs.preview_request_geom(&self.session, &self.i18n) {
            Ok((geom, world)) => {
                let req_id = self.next_req_id;
                self.next_req_id += 1;
                fs.preview_req_id = Some(req_id);
                self.pending_preview_world = world;
                self.worker.submit(WorkerTask::FeaturePreview {
                    request_id: req_id,
                    geom,
                });
            }
            Err(e) => {
                fs.err_msg = Some(e);
                self.feature_preview = None;
            }
        }
    }

    /// 顯示／拾取用的網格 key：目前幾何的網格還沒算好時退回該實體
    /// 上一次的網格（見 `last_mesh_key`），都沒有才回目前 key。
    fn display_mesh_key(&self, flat_id: &str, geom: &Geom) -> String {
        let k = geom_key(geom);
        if self.meshes.contains_key(&k) {
            return k;
        }
        match self.last_mesh_key.get(flat_id) {
            Some(prev) if self.meshes.contains_key(prev) => prev.clone(),
            _ => k,
        }
    }

    fn ensure_meshes(&mut self) {
        let mut missing: Vec<(String, Geom)> = Vec::new();
        for flat in self.session.doc.flatten(false) {
            let k = geom_key(&flat.geom);
            if self.meshes.contains_key(&k) {
                self.last_mesh_key.insert(flat.id.to_owned(), k);
            } else if self.requested_meshes.insert(k.clone()) {
                missing.push((k, flat.geom.clone().into_owned()));
            }
        }
        for (key, geom) in missing {
            self.worker.submit(WorkerTask::Mesh { key, geom });
        }
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Some(done) = self.worker.try_recv() {
            match done {
                WorkerDone::Mesh { key, result } => {
                    self.requested_meshes.remove(&key);
                    match result {
                        Ok(out) => {
                            self.meshes.insert(key, out.mesh);
                        }
                        Err(e) => {
                            self.set_err(self.tr_args("err.mesh.failed", &[("e", &e.to_string())]))
                        }
                    }
                }
                WorkerDone::OcctBoolean {
                    request_id: _,
                    op,
                    ids,
                    geom,
                    t,
                    color,
                    result,
                } => match result {
                    // 嚴格布林（0.37.0）：結果非實體／有壞面／空體積就回滾不提交。
                    Ok(out) if out.solids == 0 || out.bad_faces > 0 || out.mesh.volume.abs() <= 1e-9 => {
                        self.set_err(self.tr("err.boolean.strict_rollback").to_owned());
                    }
                    Ok(out) => {
                        let k = geom_key(&geom);
                        self.meshes.insert(k, out.mesh);
                        self.exec(Command::CommitBooleanMesh {
                            op,
                            ids,
                            t,
                            geom,
                            color,
                        });
                    }
                    Err(e) => self.set_err(self.tr_args(
                        "err.op.failed",
                        &[("op", self.tr(bool_op_label(op))), ("e", &e.to_string())],
                    )),
                },
                WorkerDone::MeshBoolean {
                    request_id,
                    op,
                    ids,
                    result,
                } => {
                    let meta = self.pending_bools.remove(&request_id);
                    match result {
                        Ok(res) if !res.volume.is_finite() || res.volume <= 1e-9 => {
                            self.set_err(self.tr("err.boolean.strict_rollback").to_owned());
                        }
                        Ok(res) => {
                            let (t, color) =
                                meta.unwrap_or((Transform::default(), "#5897d6".into()));
                            let data = encode_mesh_b64(&WeldedMesh {
                                positions: res.positions,
                                indices: res.indices,
                            });
                            let hash = hash_text(&data);
                            let geom = Geom::Mesh {
                                data,
                                hash,
                                name: Some(op.display_name().into()),
                                uv: None,
                            };
                            self.exec(Command::CommitBooleanMesh {
                                op,
                                ids,
                                t,
                                geom,
                                color,
                            });
                        }
                        Err(e) => self.set_err(self.tr_args(
                            "err.mesh.op_failed",
                            &[("op", self.tr(bool_op_label(op))), ("e", &e.to_string())],
                        )),
                    }
                }
                WorkerDone::ImportStep {
                    name,
                    text,
                    hash,
                    result,
                } => {
                    self.step_parsing = false;
                    // 組裝匯入（pending 有值）先預覽/比對，不直接 exec；一般匯入維持舊行為
                    if self.assembly.pending.is_some() {
                        self.assembly_import_done(name, text, hash, result);
                        continue;
                    }
                    match result {
                        Ok(asm) => {
                            if asm.instances.len() > 1 {
                                self.exec(Command::ImportStepAssembly {
                                    data: text,
                                    hash,
                                    name,
                                    asm,
                                });
                            } else {
                                let color = asm.instances.first().and_then(|i| i.color.clone());
                                self.exec(Command::ImportStepSingle {
                                    data: text,
                                    hash,
                                    name,
                                    color,
                                });
                            }
                            self.pending_fit = true;
                        }
                        Err(e) => self.set_err(e),
                    }
                }
                WorkerDone::Import123dx { file, result } => match result {
                    Ok(imp) => {
                        for (k, dm) in imp.meshes {
                            self.meshes.insert(k, dm);
                        }
                        match self.session.execute(Command::Import123dx {
                            file,
                            parts: imp.parts,
                        }) {
                            Ok(msg) => {
                                // 先翻譯再接後面的提示：接完才翻的話整句對不到表
                                let mut msg = core_msg::localize_all(&self.i18n, &msg);
                                self.doc_rev = self.doc_rev.wrapping_add(1);
                                self.gizmo.prompt = None;
                                self.pending_fit = true;
                                if imp.bad_faces > 0 {
                                    msg.push_str(&self.tr_args(
                                        "msg.mesh.holes_warning",
                                        &[("count", &imp.bad_faces.to_string())],
                                    ));
                                }
                                if !imp.skipped.is_empty() {
                                    let sep = self.tr("msg.list_sep");
                                    let skipped: Vec<String> = imp
                                        .skipped
                                        .iter()
                                        .map(|s| core_msg::localize_all(&self.i18n, s))
                                        .collect();
                                    msg.push_str(&self.tr_args(
                                        "msg.import.skipped",
                                        &[("items", &skipped.join(sep))],
                                    ));
                                }
                                if imp.bad_faces > 0 || !imp.skipped.is_empty() {
                                    self.set_err(msg);
                                } else {
                                    self.set_ok(msg);
                                }
                            }
                            Err(e) => {
                                self.inspector.force_resync();
                                self.set_err(
                                    self.tr_args("err.import.failed", &[("e", &e.to_string())]),
                                );
                            }
                        }
                    }
                    Err(e) => {
                        self.set_err(self.tr_args("err.import.failed", &[("e", &e.to_string())]))
                    }
                },
                WorkerDone::ExportFinished { message } => match message {
                    Ok(m) => self.set_ok(m),
                    Err(e) => self.set_err(e),
                },
                #[cfg(target_arch = "wasm32")]
                WorkerDone::ExportBytes {
                    filename,
                    bytes,
                    message,
                } => {
                    // 先開儲存視窗命名（不支援的瀏覽器跳命名對話框），
                    // 完成後經 WebAction::SaveFinished 顯示訊息
                    web::save_bytes(ctx.clone(), filename, bytes, false, Some(message));
                }
                WorkerDone::SolidPartStep { request_id, result } => {
                    self.solid_part_step_done(request_id, result);
                }
                WorkerDone::SketchRegions { sig, result } => {
                    self.requested_regions.remove(&sig);
                    match result {
                        Ok(regs) => {
                            self.sketch_regions.insert(sig, regs);
                        }
                        Err(e) => {
                            self.sketch_regions.insert(sig, Vec::new());
                            self.set_err(
                                self.tr_args("err.sketch.region_failed", &[("e", &e.to_string())]),
                            );
                        }
                    }
                }
                WorkerDone::FeaturePreview {
                    request_id,
                    geom: _,
                    result,
                } => {
                    if let Some(fs) = &mut self.feature_session
                        && fs.preview_req_id == Some(request_id)
                    {
                        fs.preview_req_id = None;
                        let world = self.pending_preview_world;
                        match result {
                            Ok(out) => {
                                let pkey = format!("__preview_{request_id}");
                                self.meshes.insert(pkey.clone(), out.mesh.clone());
                                self.feature_preview = Some((pkey, out.mesh, world));
                                fs.err_msg = None;
                            }
                            Err(e) => {
                                fs.err_msg = Some(e);
                                self.feature_preview = None;
                            }
                        }
                    }
                }
                WorkerDone::VerifiedGeoms { request_id, result } => {
                    if let Some((pid, cmd)) = self.pending_verify.take() {
                        if pid == request_id {
                            if let Some(fs) = &mut self.feature_session {
                                fs.verify_req_id = None;
                            }
                            match result {
                                Ok(pairs) => {
                                    for (k, dm) in pairs {
                                        self.meshes.insert(k, dm);
                                    }
                                    self.feature_session = None;
                                    self.feature_preview = None;
                                    self.sub_sel = None;
                                    self.exec(cmd);
                                    // 編輯控制點若套用失敗，畫面要回到文件裡的曲面
                                    if self.status_err {
                                        self.nurbs_edit_reload();
                                    }
                                }
                                Err(e) => {
                                    if let Some(fs) = &mut self.feature_session {
                                        fs.err_msg = Some(e.clone());
                                    }
                                    self.set_err(self.tr_args(
                                        "err.feature.verify_failed",
                                        &[("e", &e.to_string())],
                                    ));
                                    // 驗證失敗時，編輯中的曲面要回到文件裡的版本
                                    self.nurbs_edit_reload();
                                }
                            }
                        } else {
                            self.pending_verify = Some((pid, cmd));
                        }
                    }
                }
                WorkerDone::ProjectFace { sketch_id, result } => match result {
                    Ok(proj_ents) => {
                        if proj_ents.is_empty() {
                            self.set_err(self.tr("err.project.no_edges").to_owned());
                        } else if let Some(SceneNode::Sketch(sk)) =
                            self.session.doc.find(&sketch_id)
                        {
                            let mut next = sk.entities.clone();
                            let existing: HashSet<String> = next
                                .iter()
                                .map(|e| geom::sketch::entity_id(e).to_owned())
                                .collect();
                            let mut seq = next.len() as u64 + 100;
                            let mut added = 0usize;
                            for mut pe in proj_ents {
                                while existing.contains(geom::sketch::entity_id(&pe)) {
                                    seq += 1;
                                    let nid = format!("proj_{seq}");
                                    match &mut pe {
                                        SketchEntity::Line { id, .. }
                                        | SketchEntity::Circle { id, .. }
                                        | SketchEntity::Arc { id, .. }
                                        | SketchEntity::Ellipse { id, .. }
                                        | SketchEntity::Spline { id, .. } => *id = nid,
                                    }
                                }
                                next.push(pe);
                                added += 1;
                            }
                            self.exec(Command::SetSketchEntities {
                                id: sketch_id,
                                entities: next,
                            });
                            self.set_ok(
                                self.tr_args("msg.project.done", &[("count", &added.to_string())]),
                            );
                        }
                    }
                    Err(e) => {
                        self.set_err(self.tr_args("err.project.failed", &[("e", &e.to_string())]))
                    }
                },
            }
        }

        if self.pending_fit {
            let solids = self.session.doc.flatten(false);
            let all_ready = !solids.is_empty()
                && solids
                    .iter()
                    .all(|s| self.meshes.contains_key(&geom_key(&s.geom)));
            if all_ready {
                self.pending_fit = false;
                self.fit_all(ctx.input(|i| i.time));
            }
        }

        if self.worker.is_busy() {
            ctx.request_repaint();
        }
    }

    pub(crate) fn bbox_for_ids(&self, only_ids: Option<&[String]>) -> Option<BBox> {
        let mut has_any = false;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
        {
            if let Some(filter) = only_ids
                && !filter.iter().any(|id| id == flat.top_id || id == flat.id)
            {
                continue;
            }
            let k = geom_key(&flat.geom);
            if let Some(dm) = self.meshes.get(&k) {
                has_any = true;
                let cols = flat.world.to_cols_array_2d();
                let mut axis_aligned = true;
                for c in 0..3 {
                    let mut nz = 0;
                    for r in 0..3 {
                        if cols[c][r].abs() > 1e-7 {
                            nz += 1;
                        }
                    }
                    if nz != 1 {
                        axis_aligned = false;
                        break;
                    }
                }
                if axis_aligned {
                    let pts = [
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.min[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.min[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.min[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.min[0], dm.bbox.max[1], dm.bbox.max[2]),
                        glam::DVec3::new(dm.bbox.max[0], dm.bbox.max[1], dm.bbox.max[2]),
                    ];
                    for p in pts {
                        let wp = flat.world.transform_point3(p);
                        min[0] = min[0].min(wp.x);
                        min[1] = min[1].min(wp.y);
                        min[2] = min[2].min(wp.z);
                        max[0] = max[0].max(wp.x);
                        max[1] = max[1].max(wp.y);
                        max[2] = max[2].max(wp.z);
                    }
                } else {
                    for p in dm.positions.chunks_exact(3) {
                        let wp = flat.world.transform_point3(DVec3::new(
                            p[0] as f64,
                            p[1] as f64,
                            p[2] as f64,
                        ));
                        min[0] = min[0].min(wp.x);
                        min[1] = min[1].min(wp.y);
                        min[2] = min[2].min(wp.z);
                        max[0] = max[0].max(wp.x);
                        max[1] = max[1].max(wp.y);
                        max[2] = max[2].max(wp.z);
                    }
                }
            }
        }
        has_any.then_some(BBox { min, max })
    }

    fn selection_volume(&self, ids: &[String]) -> Option<f64> {
        if ids.is_empty() {
            return None;
        }
        let mut vol = 0.0;
        let mut any = false;
        for flat in self.session.doc.flatten(false) {
            if !ids.iter().any(|id| id == flat.top_id || id == flat.id) {
                continue;
            }
            if let Some(dm) = self.meshes.get(&geom_key(&flat.geom)) {
                let det = flat.world.determinant().abs();
                vol += dm.volume * det;
                any = true;
            }
        }
        any.then_some(vol)
    }

    /// Gizmo 的中心：使用者拖中心球指定過就用那個點，否則是選取物體的外框中心。
    fn gizmo_base_center(&self) -> glam::Vec3 {
        match self
            .gizmo
            .custom_pivot_for(&self.session.selection, self.doc_rev)
        {
            Some(p) => p.as_vec3(),
            None => self.selection_center(),
        }
    }

    /// 選取物體的外框中心（和使用者指定的 Gizmo 中心無關）。
    fn selection_center(&self) -> glam::Vec3 {
        // 錄製動畫時在組裝裡選了單一零件：Gizmo 放在那個零件中心
        let inst = self.anim_rec_instance().map(|(_, iid)| vec![iid]);
        let ids = inst.as_deref().unwrap_or(&self.session.selection);
        if let Some(b) = self.bbox_for_ids(Some(ids)) {
            glam::Vec3::new(
                ((b.min[0] + b.max[0]) * 0.5) as f32,
                ((b.min[1] + b.max[1]) * 0.5) as f32,
                ((b.min[2] + b.max[2]) * 0.5) as f32,
            )
        } else if let Some(id) = self.session.selection.first()
            && let Some(n) = self.session.doc.get(id)
        {
            let p = n.transform().p;
            glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
        } else {
            glam::Vec3::ZERO
        }
    }

    fn fit_all(&mut self, now_sec: f64) {
        let target_box = if !self.session.selection.is_empty() {
            self.bbox_for_ids(Some(&self.session.selection))
        } else {
            None
        }
        .or_else(|| self.bbox_for_ids(None));

        if let Some(bbox) = target_box {
            self.camera
                .animate_fit_bbox(&bbox, self.last_vp_aspect, now_sec);
        } else {
            self.camera.animate_home(now_sec);
        }
    }

    /// 視角移向單一實體（管理樹點選定位用）：`flat_id` 是 flatten 的
    /// `FlatSolid::id`（一般實體／零件節點 id，或組裝實例 id），
    /// `bbox_for_ids` 以 flat.id 篩選，所以組裝實例也能只框住那一顆，
    /// 不必框住整個組裝。網格還沒算好（bbox 為 None）回 `false`，
    /// 呼叫端維持選取並以狀態列提示，不亂動視角。
    pub(crate) fn focus_on_flat(&mut self, flat_id: &str, now_sec: f64) -> bool {
        let ids = [flat_id.to_owned()];
        match self.bbox_for_ids(Some(&ids)) {
            Some(bbox) => {
                self.camera
                    .animate_fit_bbox(&bbox, self.last_vp_aspect, now_sec);
                true
            }
            None => false,
        }
    }

    fn start_boolean(&mut self, op: BoolOp) {
        let ids = self.session.selection.clone();
        match self.session.doc.make_boolean(op, &ids) {
            Ok((geom, t, color, _mat)) => {
                let req_id = self.next_req_id;
                self.next_req_id += 1;
                if geom.has_mesh() {
                    if let Geom::Bool { groups, .. } = geom {
                        let wire_groups: Vec<Vec<([f64; 16], Geom)>> = groups
                            .into_iter()
                            .map(|g| g.into_iter().map(|o| (o.m, o.geom)).collect())
                            .collect();
                        self.pending_bools.insert(req_id, (t, color));
                        self.worker.submit(WorkerTask::MeshBoolean {
                            request_id: req_id,
                            op,
                            groups: wire_groups,
                            ids,
                        });
                        self.set_ok(
                            self.tr_args("msg.mesh.running", &[("op", self.tr(bool_op_label(op)))]),
                        );
                    }
                } else {
                    self.worker.submit(WorkerTask::OcctBoolean {
                        request_id: req_id,
                        op,
                        ids,
                        geom,
                        t,
                        color,
                    });
                    self.set_ok(
                        self.tr_args("msg.op.running", &[("op", self.tr(bool_op_label(op)))]),
                    );
                }
            }
            Err(e) => self.set_err(e),
        }
    }

    fn open_d123(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.project").to_owned(),
                    &["d123", "json"],
                )
                .pick_file()
            else {
                return;
            };
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
            let shown = path.display().to_string();
            self.apply_open_d123_text(text, Some(path), &shown);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filter = self.tr("dialog.filter.project").to_owned();
            web::pick_file(ctx, filter, vec!["d123", "json"], |name, bytes| {
                web::WebAction::OpenD123 { name, bytes }
            });
        }
    }

    fn apply_open_d123_text(
        &mut self,
        text: Result<String, String>,
        path: Option<PathBuf>,
        shown: &str,
    ) {
        // 零件編輯中原文件收起來了，開檔會把新文件載進編輯場景，先擋下
        // （選檔是非同步的，可能在進入編輯後才回來）
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        match text.and_then(|s| Doc::parse_project_json(&s)) {
            Ok(data) => {
                let fixed = self.session.doc.load_data(data);
                self.session.history.clear();
                self.session.selection.clear();
                // 有換號就視為未存檔，讓使用者能把修正寫回去
                self.session.dirty = fixed > 0;
                self.current_file = path;
                self.pending_fit = true;
                self.doc_rev = self.doc_rev.wrapping_add(1);
                // 開檔以檔案內的 display_unit 為準；遞增 unit_rev 讓各面板
                // buffer 以該單位重填，不被 App 預設覆蓋。
                self.unit_rev = self.unit_rev.wrapping_add(1);
                self.snap_grid_buf = self.unit().format_mm(self.snap_cfg.grid_step_mm);
                self.gizmo.cancel();
                let note = if fixed > 0 {
                    self.tr_args("msg.file.fixed_ids", &[("count", &fixed.to_string())])
                } else {
                    String::new()
                };
                self.set_ok(self.tr_args("msg.file.opened", &[("path", shown), ("note", &note)]));
            }
            Err(e) => self.set_err(self.tr_args("err.file.open_failed", &[("e", &e.to_string())])),
        }
    }

    fn save_d123(&mut self, save_as: bool) -> Result<bool, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = save_as;
            let file_name = self
                .current_file
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("untitled.d123")
                .to_owned();
            let json = self
                .session
                .doc
                .to_project_json()
                .map_err(|e| self.tr_args("err.file.save_failed", &[("e", &e.to_string())]))?;
            // 先開儲存視窗命名再寫入（不支援的瀏覽器跳命名對話框
            // 後下載）；非同步完成經 WebAction 回報，Ok(false) 表示
            // 已啟動存檔、尚未完成（未存提示靠 pending_after_save 接續）
            match self.last_ctx.clone() {
                Some(ctx) => {
                    web::save_bytes(ctx, file_name, json.into_bytes(), true, None);
                    return Ok(false);
                }
                None => {
                    web::download_bytes(&file_name, json.as_bytes());
                    self.session.dirty = false;
                    self.set_ok(self.tr_args("msg.file.saved", &[("path", &file_name)]));
                    return Ok(true);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = if let Some(path) = self.current_file.as_ref().filter(|_| !save_as) {
                path.clone()
            } else {
                let file_name = self
                    .current_file
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("untitled.d123");
                let Some(p) = rfd::FileDialog::new()
                    .add_filter(self.tr("dialog.filter.project").to_owned(), &["d123"])
                    .set_file_name(file_name)
                    .save_file()
                else {
                    return Ok(false);
                };
                p
            };
            self.session
                .doc
                .to_project_json()
                .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()))
                .map_err(|e| self.tr_args("err.file.save_failed", &[("e", &e.to_string())]))?;
            self.session.dirty = false;
            self.set_ok(self.tr_args("msg.file.saved", &[("path", &path.display().to_string())]));
            self.current_file = Some(path);
            Ok(true)
        }
    }

    /// 統一「匯入…」（0.30.6）：一個選檔對話框，格式下拉選或直接選檔，
    /// 依副檔名自動走既有流程（STL 問單位、STEP 分流一般／組裝、
    /// .123dx、2D SVG／DXF、GLB）。rfd 不回傳所選 filter，故一律以
    /// 副檔名判斷；STEP 兩種模式同副檔名，選檔後開分流對話框。
    pub(crate) fn import_any(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.all_import").to_owned(),
                    &["stl", "step", "stp", "123dx", "svg", "dxf", "glb"],
                )
                .add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                .add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                .add_filter(self.tr("dialog.filter.dx123").to_owned(), &["123dx"])
                .add_filter(
                    self.tr("dialog.import2d.filter").to_owned(),
                    &["svg", "dxf"],
                )
                .add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                .pick_file()
            else {
                return;
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.set_err(self.tr_args("err.import.read_failed", &[("e", &e.to_string())]));
                    return;
                }
            };
            let file = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("import")
                .to_owned();
            let shown = path.display().to_string();
            self.apply_import_any_bytes(&file, &bytes, Some(shown));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filters = vec![
                (
                    self.tr("dialog.filter.all_import").to_owned(),
                    vec!["stl", "step", "stp", "123dx", "svg", "dxf", "glb"],
                ),
                (self.tr("dialog.filter.stl").to_owned(), vec!["stl"]),
                (
                    self.tr("dialog.filter.step").to_owned(),
                    vec!["step", "stp"],
                ),
                (self.tr("dialog.filter.dx123").to_owned(), vec!["123dx"]),
                (
                    self.tr("dialog.import2d.filter").to_owned(),
                    vec!["svg", "dxf"],
                ),
                (self.tr("dialog.filter.glb").to_owned(), vec!["glb"]),
            ];
            web::pick_file_multi(ctx, filters, |name, bytes| web::WebAction::ImportAny {
                name,
                bytes,
            });
        }
    }

    /// 統一匯入選到的檔案進來：依副檔名分流到既有流程。
    /// `path` 桌面版為完整路徑（STEP 組裝 source_path 用），WASM 為 None。
    pub(crate) fn apply_import_any_bytes(
        &mut self,
        file: &str,
        bytes: &[u8],
        path: Option<String>,
    ) {
        let stem = std::path::Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file)
            .to_owned();
        match import_kind_of(file) {
            Some(ImportKind::Stl) => {
                // STL 不宣告單位：選檔後先選假設單位（預設上次選擇）
                self.unit_dialog = Some(UnitDialog {
                    kind: UnitDialogKind::ImportStl,
                    unit: self.stl_import_unit,
                    path: None,
                    pending_stl: Some((stem, bytes.to_vec())),
                });
            }
            Some(ImportKind::Step) => {
                self.step_import_dialog = Some(StepImportDialog {
                    file: file.to_owned(),
                    bytes: bytes.to_vec(),
                    path,
                    assembly: false,
                });
            }
            Some(ImportKind::Dx123) => {
                self.worker.submit(WorkerTask::Import123dx {
                    file: file.to_owned(),
                    base: stem,
                    bytes: bytes.to_vec(),
                });
                self.set_ok(self.tr("msg.import.dx123_running").to_owned());
            }
            Some(ImportKind::Vector2d) => self.apply_import_2d_bytes(file, bytes),
            Some(ImportKind::Glb) => self.apply_import_glb_bytes(&stem, bytes),
            None => {
                self.set_err(self.tr_args("err.import.unsupported", &[("file", file)]));
            }
        }
    }

    /// STEP 一般／組裝分流對話框（Enter 確定、Esc 取消）。
    fn step_import_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.step_import_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("step_import_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.step_import.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t_args("dialog.step_import.prompt", &[("file", &d.file)]))
                    .size(12.0),
            );
            ui.add_space(4.0);
            ui.radio_value(&mut d.assembly, false, i18n.t("dialog.step_import.general"));
            ui.indent("step_general", |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.step_import.general_sub"))
                        .size(11.0)
                        .color(ui_kit::LIGHT_CAD.muted),
                );
            });
            ui.radio_value(&mut d.assembly, true, i18n.t("dialog.step_import.assembly"));
            ui.indent("step_assembly", |ui| {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.step_import.assembly_sub"))
                        .size(11.0)
                        .color(ui_kit::LIGHT_CAD.muted),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.step_import_dialog = None;
        } else if confirm && let Some(d) = self.step_import_dialog.take() {
            if d.assembly {
                self.apply_assembly_step_bytes(&d.file, &d.bytes, d.path, None);
            } else {
                let stem = std::path::Path::new(&d.file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&d.file)
                    .to_owned();
                self.apply_import_step_bytes(&stem, &d.bytes);
            }
        }
    }

    fn apply_import_stl_bytes(&mut self, name: &str, bytes: &[u8]) {
        let mut tris = match parse_stl_any(bytes) {
            Ok(t) => t,
            Err(e) => {
                self.set_err(e);
                return;
            }
        };
        // 假設單位換算成 mm 後再焊接
        geom::stl::scale_tris_to_mm(&mut tris, self.stl_import_unit);
        let welded = weld_mesh(&tris, 1e-4);
        let data = encode_mesh_b64(&welded);
        let hash = hash_bytes(bytes);
        self.exec(Command::AddMesh {
            data,
            hash,
            name: name.to_owned(),
        });
        self.pending_fit = true;
    }

    fn apply_import_step_bytes(&mut self, name: &str, bytes: &[u8]) {
        if self.assembly.pending.is_some() || self.step_parsing {
            self.set_ok(self.tr("msg.import.step_parsing").to_owned());
            return;
        }
        self.step_parsing = true;
        let text = String::from_utf8_lossy(bytes).into_owned();
        let hash = hash_text(&text);
        self.worker.submit(WorkerTask::ImportStep {
            name: name.to_owned(),
            text,
            hash,
        });
        self.set_ok(self.tr("msg.import.step_parsing").to_owned());
    }

    fn apply_import_glb_bytes(&mut self, name: &str, bytes: &[u8]) {
        match geom::glb::parse_glb(bytes, name) {
            Ok(import) => {
                self.exec(Command::ImportGlb { import });
                self.pending_fit = true;
            }
            Err(e) => self.set_err(self.tr_args("err.import.glb_failed", &[("e", &e)])),
        }
    }

    /// 匯出物件清單（0.29.0）：帶名稱／顏色／材質，供 3MF/GLB；
    /// 選取非空時只匯出選取，隱藏物件由 flatten(false) 排除。
    fn export_items(&self) -> Vec<ExportItem> {
        let sel = &self.session.selection;
        self.session
            .doc
            .flatten(false)
            .into_iter()
            .filter(|s| sel.is_empty() || sel.iter().any(|id| id == s.top_id || id == s.id))
            .map(|s| {
                let custom = self.session.doc.resolve_custom(s.mat).cloned();
                let textures =
                    geom::referenced_textures(&self.session.doc.textures, custom.as_ref());
                ExportItem {
                    name: s.name.clone().into_owned(),
                    world: s.world.to_cols_array(),
                    geom: s.geom.clone().into_owned(),
                    color: s.color.clone().into_owned(),
                    mat: s.mat.cloned(),
                    custom,
                    textures,
                }
            })
            .collect()
    }

    fn export_2d_view_with_unit(&mut self, dxf: bool, unit: LengthUnit, path: Option<PathBuf>) {
        let kind = if dxf { "DXF" } else { "SVG" };
        let sel = &self.session.selection;
        let picked =
            |top: &str, id: &str| sel.is_empty() || sel.iter().any(|s| s == top || s == id);
        let solids = export_pairs(&self.export_items());
        let sketches: Vec<geom::view2d::ViewSketch> = self
            .session
            .doc
            .sketches(false)
            .into_iter()
            .filter(|s| picked(s.top_id, &s.node.id))
            .filter_map(|s| {
                let polylines: Vec<Vec<geom::Vec2>> = match &s.node.face_contours {
                    Some(cs) => cs
                        .iter()
                        .filter(|c| c.len() >= 2)
                        .map(|c| c.iter().copied().chain(std::iter::once(c[0])).collect())
                        .collect(),
                    None => s
                        .node
                        .entities
                        .iter()
                        .map(|e| sample_entity(e, 64))
                        .filter(|p| p.len() >= 2)
                        .collect(),
                };
                (!polylines.is_empty()).then(|| geom::view2d::ViewSketch {
                    polylines,
                    world: s.world.to_cols_array(),
                })
            })
            .collect();
        if solids.is_empty() && sketches.is_empty() {
            self.set_err(self.tr("err.export.no_2d").to_owned());
            return;
        }
        let Some(path) = self.export_path(
            path,
            if dxf {
                ExportKind::Dxf
            } else {
                ExportKind::Svg
            },
        ) else {
            return;
        };
        // 與 view_matrix 相同的相機座標：前向、右、上
        let (pos, target) = (self.camera.pos, self.camera.target);
        let f = (target - pos).normalize_or(Vec3::Y);
        let r = if f.z.abs() > 0.9999 {
            Vec3::X
        } else {
            f.cross(Vec3::Z).normalize_or(Vec3::X)
        };
        let u = r.cross(f);
        let v = |p: Vec3| [f64::from(p.x), f64::from(p.y), f64::from(p.z)];
        let cam = (v(pos), v(target), v(u));
        self.worker.submit(WorkerTask::Export2dView {
            path,
            dxf,
            unit,
            solids,
            sketches,
            cam,
        });
        self.set_ok(self.tr_args("msg.export.view_2d_running", &[("kind", &kind.to_string())]));
    }

    /// 統一「匯出…」（0.30.6）：桌面版在存檔對話框下拉選格式，依所選
    /// 副檔名走既有流程（STL／STEP／2D SVG／DXF／3MF／GLB，選取物件
    /// 語意與單位對話框不變）；WASM 沒有先行存檔對話框，先開格式
    /// 選擇對話框，產生後再走既有儲存視窗命名。
    pub(crate) fn export_any(&mut self) {
        if self.export_items().is_empty() && self.session.doc.sketches(false).is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                .add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                .add_filter(self.tr("dialog.filter.3mf").to_owned(), &["3mf"])
                .add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                .add_filter(self.tr("dialog.filter.html").to_owned(), &["html", "htm"])
                .add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "SVG")]),
                    &["svg"],
                )
                .add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "DXF")]),
                    &["dxf"],
                )
                .set_file_name("model.stl")
                .save_file()
            else {
                return;
            };
            let file = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            match export_kind_of(&file) {
                Some(kind) => self.export_as(kind, Some(path)),
                None => {
                    self.set_err(self.tr_args("err.export.bad_ext", &[("file", &file)]));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.export_format_dialog = Some(self.last_export_kind);
        }
    }

    /// 依格式走既有匯出流程。`path` 為統一匯出已選好的路徑；
    /// `None` 是快捷鍵／情境列舊入口，之後再開單格式存檔對話框
    /// （WASM 用預設檔名，儲存視窗再命名）。
    fn export_as(&mut self, kind: ExportKind, path: Option<PathBuf>) {
        self.last_export_kind = kind;
        match kind {
            ExportKind::Stl => {
                // STL 不宣告單位：匯出前選單位（預設 mm 給切片軟體）
                self.unit_dialog = Some(UnitDialog {
                    kind: UnitDialogKind::ExportStl,
                    unit: self.stl_export_unit,
                    path,
                    pending_stl: None,
                });
            }
            ExportKind::Svg | ExportKind::Dxf => {
                let dxf = kind == ExportKind::Dxf;
                // 預設跟隨文件顯示單位；SVG 只支援 mm/cm/in，不支援時預選 mm
                let display = self.unit();
                let unit = if !dxf && !display.svg_supported() {
                    LengthUnit::Mm
                } else {
                    display
                };
                self.unit_dialog = Some(UnitDialog {
                    kind: if dxf {
                        UnitDialogKind::ExportDxf
                    } else {
                        UnitDialogKind::ExportSvg
                    },
                    unit,
                    path,
                    pending_stl: None,
                });
            }
            ExportKind::Step => self.export_step_to(path),
            ExportKind::ThreeMf => self.export_3mf_to(path),
            ExportKind::Glb => self.export_glb_to(path),
            ExportKind::Html => self.open_anim_export(true, path),
        }
    }

    /// WASM 統一匯出的格式選擇對話框（Enter 確定、Esc 取消）。
    fn export_format_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(kind) = &mut self.export_format_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("export_format_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.export_format.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t("dialog.export_format.note"))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            for (k, label) in [
                (ExportKind::Stl, "dialog.export_format.stl"),
                (ExportKind::Step, "dialog.export_format.step"),
                (ExportKind::ThreeMf, "dialog.export_format.3mf"),
                (ExportKind::Glb, "dialog.export_format.glb"),
                (ExportKind::Html, "dialog.export_format.html"),
                (ExportKind::Svg, "dialog.export_format.svg"),
                (ExportKind::Dxf, "dialog.export_format.dxf"),
            ] {
                ui.radio_value(kind, k, i18n.t(label));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.export_format_dialog = None;
        } else if confirm && let Some(kind) = self.export_format_dialog.take() {
            self.export_as(kind, None);
        }
    }

    /// 快捷鍵 Ctrl/Cmd+E：直接匯出 STL（舊入口保留）。
    fn export_stl(&mut self) {
        self.export_as(ExportKind::Stl, None);
    }

    fn export_stl_with_unit(&mut self, unit: LengthUnit, path: Option<PathBuf>) {
        self.stl_export_unit = unit;
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Stl) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportStl {
            path,
            items: export_pairs(&items),
            linear: 0.1,
            unit,
        });
        self.set_ok(self.tr("msg.export.stl_running").to_owned());
    }

    fn export_step_to(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Step) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportStep {
            path,
            items: export_pairs(&items),
        });
        self.set_ok(self.tr("msg.export.step_running").to_owned());
    }

    /// 情境列「匯出 3MF」直接入口（舊功能保留）。
    pub(crate) fn export_3mf(&mut self) {
        self.export_as(ExportKind::ThreeMf, None);
    }

    /// 匯出 3MF（0.29.0，取代舊「3D 列印」）：多物件＋名稱＋顏色，
    /// mm 已宣告故無單位對話框；精度沿用列印的 0.05（比 STL 匯出細）。
    fn export_3mf_to(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::ThreeMf) else {
            return;
        };
        self.worker.submit(WorkerTask::Export3mf {
            path,
            items,
            linear: 0.05,
        });
        self.set_ok(self.tr("msg.export.3mf_running").to_owned());
    }

    /// 匯出 GLB：文件有動畫段落時先問要放哪些段落（全部取消＝靜態）。
    fn export_glb_to(&mut self, path: Option<PathBuf>) {
        if self.session.doc.anim_clips.is_empty() {
            self.export_glb_static(path);
        } else {
            self.open_anim_export(false, path);
        }
    }

    /// 匯出靜態 GLB（0.29.0）：多物件＋名稱＋PBR 材質，glTF 固定公尺 Y-up
    /// 故無單位對話框；精度 0.1（比照 STL 匯出）。
    pub(crate) fn export_glb_static(&mut self, path: Option<PathBuf>) {
        let items = self.export_items();
        if items.is_empty() {
            self.set_err(self.tr("err.export.no_solid").to_owned());
            return;
        }
        let Some(path) = self.export_path(path, ExportKind::Glb) else {
            return;
        };
        self.worker.submit(WorkerTask::ExportGlb {
            path,
            items,
            linear: 0.1,
        });
        self.set_ok(self.tr("msg.export.glb_running").to_owned());
    }

    /// 決定匯出路徑：統一匯出已選好就用它；舊入口桌面版開單格式
    /// 存檔對話框，WASM 用預設檔名（完成後儲存視窗再命名）。
    pub(crate) fn export_path(&mut self, path: Option<PathBuf>, kind: ExportKind) -> Option<PathBuf> {
        if let Some(path) = path {
            return Some(path);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut dialog = rfd::FileDialog::new().set_file_name(kind.default_file_name());
            dialog = match kind {
                ExportKind::Stl => {
                    dialog.add_filter(self.tr("dialog.filter.stl").to_owned(), &["stl"])
                }
                ExportKind::Step => {
                    dialog.add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                }
                ExportKind::ThreeMf => {
                    dialog.add_filter(self.tr("dialog.filter.3mf").to_owned(), &["3mf"])
                }
                ExportKind::Glb => {
                    dialog.add_filter(self.tr("dialog.filter.glb").to_owned(), &["glb"])
                }
                ExportKind::Html => {
                    dialog.add_filter(self.tr("dialog.filter.html").to_owned(), &["html", "htm"])
                }
                ExportKind::Svg => dialog.add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "SVG")]),
                    &["svg"],
                ),
                ExportKind::Dxf => dialog.add_filter(
                    self.tr_args("dialog.filter.vector_2d", &[("kind", "DXF")]),
                    &["dxf"],
                ),
            };
            dialog.save_file()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Some(PathBuf::from(kind.default_file_name()))
        }
    }

    fn unit_dialog_ui(&mut self, ctx: &egui::Context) {
        let display = self.unit();
        let Some(d) = &mut self.unit_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let (title_key, note_key) = match d.kind {
            UnitDialogKind::ImportStl => {
                ("dialog.unit.import_stl_title", "dialog.unit.import_note")
            }
            UnitDialogKind::ExportStl => {
                ("dialog.unit.export_stl_title", "dialog.unit.export_note")
            }
            UnitDialogKind::ExportSvg => ("dialog.unit.export_svg_title", "dialog.unit.svg_note"),
            UnitDialogKind::ExportDxf => {
                ("dialog.unit.export_dxf_title", "dialog.unit.export_note")
            }
        };
        // 選項：STL 匯出給 mm／顯示單位／m（Web）／in；SVG 只給 mm/cm/in；其餘全給
        let options: Vec<LengthUnit> = match d.kind {
            UnitDialogKind::ExportStl => {
                let mut v: Vec<LengthUnit> = Vec::new();
                for u in [LengthUnit::Mm, display, LengthUnit::M, LengthUnit::In] {
                    if !v.contains(&u) {
                        v.push(u);
                    }
                }
                v
            }
            UnitDialogKind::ExportSvg => vec![LengthUnit::Mm, LengthUnit::Cm, LengthUnit::In],
            _ => LengthUnit::ALL.to_vec(),
        };
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("unit_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(egui::RichText::new(i18n.t(title_key)).strong().size(15.0));
            ui.label(
                egui::RichText::new(i18n.t(note_key))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            for unit in &options {
                let mut label = unit.code().to_owned();
                if *unit == display && d.kind != UnitDialogKind::ImportStl {
                    label.push_str(i18n.t("dialog.unit.display_suffix"));
                }
                if *unit == LengthUnit::M && d.kind == UnitDialogKind::ExportStl {
                    label.push_str(i18n.t("dialog.unit.web_suffix"));
                }
                ui.radio_value(&mut d.unit, *unit, label);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui.button(i18n.t("dialog.confirm.ok")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.unit_dialog = None;
        } else if confirm {
            if let Some(d) = self.unit_dialog.take() {
                match d.kind {
                    UnitDialogKind::ImportStl => {
                        self.stl_import_unit = d.unit;
                        if let Some((name, bytes)) = d.pending_stl {
                            self.apply_import_stl_bytes(&name, &bytes);
                        }
                    }
                    UnitDialogKind::ExportStl => self.export_stl_with_unit(d.unit, d.path),
                    UnitDialogKind::ExportSvg => {
                        self.export_2d_view_with_unit(false, d.unit, d.path)
                    }
                    UnitDialogKind::ExportDxf => {
                        self.export_2d_view_with_unit(true, d.unit, d.path)
                    }
                }
            }
        }
    }

    fn enter_sketch_by_id(&mut self, sketch_id: &str, now_sec: f64) {
        if self.anim.recording() {
            self.set_err(self.tr("err.anim.rec_blocked").to_owned());
            return;
        }
        let Some(world) = self.session.doc.world_of(sketch_id) else {
            return;
        };
        self.feature_session = None;
        self.feature_preview = None;
        self.gizmo.cancel();
        self.sub_sel = None;
        self.session.selection = vec![sketch_id.to_owned()];
        // 已有圖元：預設選取工具（拖端點／拖邊、選線段輸入邊長），
        // 進入訊息也直接講修改方式；空草圖預設矩形工具。
        let has_entities = matches!(
            self.session.doc.find(sketch_id),
            Some(SceneNode::Sketch(sk)) if !sk.entities.is_empty()
        );
        let mut ss = SketchSession::enter(
            sketch_id.to_owned(),
            self.snap_cfg.grid_step_mm,
            has_entities,
        );
        ss.sync_unit(self.unit());
        self.sketch_session = Some(ss);
        let origin = world.transform_point3(DVec3::ZERO).as_vec3();
        let normal = world
            .transform_vector3(DVec3::Z)
            .as_vec3()
            .normalize_or(Vec3::Z);
        self.camera.animate_to_plane(origin, normal, 110.0, now_sec);
        let key = if has_entities {
            "msg.sketch.entered_edit"
        } else {
            "msg.sketch.entered"
        };
        self.set_ok(self.tr(key).to_owned());
    }

    /// 沒有選面時的預設草圖平面：水平面（Z = 0）。
    fn default_sketch_transform() -> Transform {
        Transform {
            p: [GRID_SIZE as f64 * 0.5, GRID_SIZE as f64 * 0.5, 0.0],
            q: [0.0, 0.0, 0.0, 1.0],
            s: [1.0, 1.0, 1.0],
        }
    }

    /// 預設平面的草圖矩陣：水平面（XY）、正面（XZ，法向朝前）、側面（YZ，法向朝右）。
    /// 起點位置和水平面一致，落在網格範圍內。
    fn default_sketch_transform_for(choice: input::SketchPlaneChoice) -> Transform {
        let half = GRID_SIZE as f32 * 0.5;
        let (origin, normal) = match choice {
            input::SketchPlaneChoice::Ground => return Self::default_sketch_transform(),
            input::SketchPlaneChoice::Front => (Vec3::new(half, 0.0, 0.0), Vec3::NEG_Y),
            input::SketchPlaneChoice::Side => (Vec3::new(0.0, half, 0.0), Vec3::X),
        };
        mat_to_t(DMat4::from_cols_array(&frame_from_face(origin, normal)))
    }

    fn start_new_sketch(&mut self, now_sec: f64) {
        let (t, host_id) = match &self.sub_sel {
            Some(SubSelection::Faces {
                solid_id,
                last_planar: true,
                last_point,
                last_normal,
                ..
            }) => {
                let m = DMat4::from_cols_array(&frame_from_face(*last_point, *last_normal));
                (mat_to_t(m), Some(solid_id.clone()))
            }
            _ => (Self::default_sketch_transform(), None),
        };
        self.start_sketch_at(t, host_id, now_sec);
    }

    /// 在指定平面新增草圖並進入。
    fn start_sketch_at(&mut self, t: Transform, host_id: Option<String>, now_sec: f64) {
        self.exec(Command::AddSketch {
            t,
            host_id,
            name: None,
            entities: Vec::new(),
        });
        if !self.status_err
            && let Some(id) = self.session.selection.first().cloned()
            && matches!(self.session.doc.find(&id), Some(SceneNode::Sketch(_)))
        {
            self.enter_sketch_by_id(&id, now_sec);
        }
    }

    fn start_extrude_action(&mut self) {
        if let Some(SubSelection::SketchRegion { sketch_id, point }) = self.sub_sel.clone() {
            if let Some(world) = self.session.doc.world_of(&sketch_id) {
                let anchor = world
                    .transform_point3(DVec3::new(point[0], point[1], 0.0))
                    .as_vec3();
                let normal = world
                    .transform_vector3(DVec3::Z)
                    .as_vec3()
                    .normalize_or(Vec3::Z);
                self.sketch_session = None;
                self.feature_session = Some(FeatureSession::new(FeatureKind::ExtrudeSketch {
                    sketch_id,
                    point,
                    anchor_world: anchor,
                    normal_world: normal,
                }));
                self.feature_preview = None;
                return;
            }
        }
        if let Some(SubSelection::Faces {
            solid_id,
            faces,
            last_planar,
            last_point,
            last_normal,
            ..
        }) = &self.sub_sel
        {
            if let Some(&f) = faces.first() {
                if !*last_planar {
                    self.set_err(self.tr("err.pushpull.plane_only").to_owned());
                    return;
                }
                self.sketch_session = None;
                self.feature_session = Some(FeatureSession::new(FeatureKind::FaceExtrude {
                    solid_id: solid_id.clone(),
                    face: f,
                    anchor_world: *last_point,
                    normal_world: *last_normal,
                }));
                self.feature_preview = None;
                return;
            }
        }
        // 若目前選中的是草圖，自動抓取第一個封閉區域
        let sel_sketch = self
            .session
            .selection
            .first()
            .cloned()
            .filter(|id| matches!(self.session.doc.find(id), Some(SceneNode::Sketch(_))));
        if let Some(sk_id) = sel_sketch
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&sk_id)
            && let Some(point) = self
                .sketch_regions
                .get(&sketch_entities_sig(&sk.entities))
                .and_then(|regs| {
                    regs.iter().find(|r| {
                        sk.face_contours
                            .as_ref()
                            .is_none_or(|c| in_face(c, r.point))
                    })
                })
                .map(|r| r.point)
                // 「2D 面」整組拉伸，不需要挑區域
                .or_else(|| {
                    sk.face_contours
                        .as_ref()
                        .and_then(|c| c.first()?.first().copied())
                })
            && let Some(world) = self.session.doc.world_of(&sk_id)
        {
            let anchor = world
                .transform_point3(DVec3::new(point[0], point[1], 0.0))
                .as_vec3();
            let normal = world
                .transform_vector3(DVec3::Z)
                .as_vec3()
                .normalize_or(Vec3::Z);
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::ExtrudeSketch {
                sketch_id: sk_id,
                point,
                anchor_world: anchor,
                normal_world: normal,
            }));
            self.feature_preview = None;
            return;
        }
        self.set_err(self.tr("err.extrude.need_target").to_owned());
    }

    fn start_revolve_action(&mut self) {
        let mut target: Option<(String, [f64; 2])> = None;
        if let Some(SubSelection::SketchRegion { sketch_id, point }) = &self.sub_sel {
            target = Some((sketch_id.clone(), *point));
        } else if let Some(sk_id) = self.session.selection.first().cloned()
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&sk_id)
            && let Some(regs) = self.sketch_regions.get(&sketch_entities_sig(&sk.entities))
            && let Some(r0) = regs.first()
        {
            target = Some((sk_id, r0.point));
        }
        let Some((sketch_id, point)) = target else {
            self.set_err(self.tr("err.revolve.need_region").to_owned());
            return;
        };
        let Some(sketch_world) = self.session.doc.world_of(&sketch_id) else {
            return;
        };
        // 預設草圖 Y 軸；之後可在場景中點直線改用自訂軸
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(FeatureKind::RevolveSketch {
            sketch_id,
            point,
            sketch_world,
            custom_axis: None,
        }));
        self.feature_preview = None;
    }

    fn start_edge_feature(&mut self, is_chamfer: bool) {
        let Some(SubSelection::Edges {
            solid_id, edges, ..
        }) = self.sub_sel.clone()
        else {
            self.set_err(
                self.tr(if is_chamfer {
                    "err.chamfer.need_edges"
                } else {
                    "err.fillet.need_edges"
                })
                .to_owned(),
            );
            return;
        };
        if edges.is_empty() {
            self.set_err(self.tr("err.edge_feature.need_solid_edges").to_owned());
            return;
        }
        if !self.check_feature_target(&solid_id) {
            return;
        }
        let anchor_world = self.sub_anchor_world(&solid_id, &[], &edges);
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(if is_chamfer {
            FeatureKind::Chamfer {
                solid_id,
                edges,
                anchor_world,
            }
        } else {
            FeatureKind::Fillet {
                solid_id,
                edges,
                anchor_world,
            }
        }));
        self.feature_preview = None;
    }

    /// 目標是否為可直接套用 B-rep 特徵的一般實體；組裝／零件庫 Instance
    /// 的幾何是共用定義，不能在單一 Instance 上直接改，明確提示走零件庫編輯。
    fn check_feature_target(&mut self, solid_id: &str) -> bool {
        if matches!(self.session.doc.find(solid_id), Some(SceneNode::Solid(_))) {
            return true;
        }
        self.set_err(self.tr("err.edgetweak.instance").to_owned());
        false
    }

    fn start_edge_tweak(&mut self) {
        // 邊選取：只傳邊編號，核心會移動這些邊的全部端點；
        // 端點選取：傳該頂點（換算回實體局部座標，核心以局部座標比對頂點）。
        // ΔX/ΔY/ΔZ 是世界座標位移，FeatureKind 帶 world 矩陣供換算回局部。
        let sub_sel = self.sub_sel.clone();
        let (solid_id, edges, points, anchor_world) = match &sub_sel {
            Some(SubSelection::Edges {
                solid_id, edges, ..
            }) if !edges.is_empty() => {
                let anchor_world = self.sub_anchor_world(solid_id, &[], edges);
                (solid_id.clone(), edges.clone(), Vec::new(), anchor_world)
            }
            Some(SubSelection::Vertex {
                solid_id, point, ..
            }) => {
                let Some(world) = self.session.doc.world_of(solid_id) else {
                    self.set_err(self.tr("err.edgetweak.need_edges").to_owned());
                    return;
                };
                let local = world.inverse().transform_point3(DVec3::new(
                    point.x as f64,
                    point.y as f64,
                    point.z as f64,
                ));
                (solid_id.clone(), Vec::new(), vec![local.to_array()], *point)
            }
            _ => {
                self.set_err(self.tr("err.edgetweak.need_edges").to_owned());
                return;
            }
        };
        if !self.check_feature_target(&solid_id) {
            return;
        }
        let world = self
            .session
            .doc
            .world_of(&solid_id)
            .unwrap_or(DMat4::IDENTITY);
        self.sketch_session = None;
        self.feature_session = Some(FeatureSession::new(FeatureKind::EdgeTweak {
            solid_id,
            edges,
            points,
            anchor_world,
            world,
        }));
        self.feature_preview = None;
    }

    fn start_shell(&mut self) {
        if let Some(SubSelection::Faces {
            solid_id,
            faces,
            last_point,
            last_normal,
            ..
        }) = &self.sub_sel
        {
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::Shell {
                solid_id: solid_id.clone(),
                faces: faces.clone(),
                anchor_world: *last_point,
                normal_world: *last_normal,
            }));
            self.feature_preview = None;
            return;
        }
        if self.session.selection.len() == 1
            && let Some(SceneNode::Solid(sol)) = self.session.doc.get(&self.session.selection[0])
        {
            let center = self.selection_center();
            self.sketch_session = None;
            self.feature_session = Some(FeatureSession::new(FeatureKind::Shell {
                solid_id: sol.id.clone(),
                faces: Vec::new(),
                anchor_world: center,
                normal_world: Vec3::Z,
            }));
            self.feature_preview = None;
            return;
        }
        self.set_err(self.tr("err.shell.need_target").to_owned());
    }

    /// 載入使用者字型檔（.ttf／.otf／.ttc）：桌面 rfd 選檔、WASM web picker，
    /// 內容只存記憶體加入字型清單，不寫入 .d123。
    fn load_text_font(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    self.tr("dialog.filter.font").to_owned(),
                    &["ttf", "otf", "ttc"],
                )
                .pick_file()
            else {
                return;
            };
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("font.ttf")
                .to_owned();
            match std::fs::read(&path) {
                Ok(bytes) => self.apply_loaded_font(name, bytes),
                Err(e) => {
                    let msg =
                        self.tr_args("err.feature.font_load_failed", &[("e", &e.to_string())]);
                    self.set_err(msg);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            let filter = self.tr("dialog.filter.font").to_owned();
            web::pick_file(ctx, filter, vec!["ttf", "otf", "ttc"], |name, bytes| {
                web::WebAction::LoadFont { name, bytes }
            });
        }
    }

    /// 驗證並加入載入的字型，選為目前文字字型並強制重算預覽
    /// （同檔名更新時索引不變，簽名相同也要重算）。
    fn apply_loaded_font(&mut self, name: String, bytes: Vec<u8>) {
        if !geom::text::font_parseable(&bytes) {
            self.set_err(self.tr("err.feature.font_invalid").to_owned());
            return;
        }
        let idx = platform::add_uploaded_font(name.clone(), bytes);
        if let Some(fs) = &mut self.feature_session
            && matches!(fs.kind, FeatureKind::TextExtrude { .. })
        {
            fs.text_font = idx;
            fs.preview_sig = String::new();
        }
        self.set_ok(self.tr_args("msg.feature.font_loaded", &[("name", &name)]));
    }

    fn sub_anchor_world(&self, solid_id: &str, faces: &[u32], edges: &[u32]) -> Vec3 {
        if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
            && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
            && let Some(world) = self.session.doc.world_of(solid_id)
            && let Some((p, _)) = selection_anchor(dm, world.as_mat4(), faces, edges)
        {
            return p;
        }
        self.selection_center()
    }

    fn commit_feature_session(&mut self) {
        let Some(fs) = self.feature_session.as_mut() else {
            return;
        };
        let cmd = match fs.build_command(&self.i18n) {
            Ok(c) => c,
            Err(e) => {
                fs.err_msg = Some(e);
                return;
            }
        };
        let geoms = match self.session.preview_geoms_for(&cmd) {
            Ok(g) => g,
            Err(e) => {
                fs.err_msg = Some(e);
                return;
            }
        };
        let req_id = self.next_req_id;
        self.next_req_id += 1;
        fs.verify_req_id = Some(req_id);
        fs.err_msg = None;
        self.pending_verify = Some((req_id, cmd));
        self.worker.submit(WorkerTask::VerifyGeoms {
            request_id: req_id,
            geoms,
        });
        self.set_ok(self.tr("msg.feature.applying").to_owned());
    }

    fn build_overlays(
        &self,
        vp_h: f32,
    ) -> (
        Vec<FaceHighlight>,
        Vec<SketchFillOverlay>,
        Vec<ThickLineSegment>,
        Vec<PointMarker>,
        Vec<DimOverlay>,
    ) {
        let mut face_highlights = Vec::new();
        let mut sketch_fills = Vec::new();
        let mut thick_lines = Vec::new();
        let mut point_markers = Vec::new();
        let mut dim_overlays = Vec::new();

        // 1. 選中／懸停面的高亮三角面
        let mut push_face_hi = |solid_id: &str, faces: &[u32], color: [f32; 4]| {
            if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
                && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
                && let Some(world) = self.session.doc.world_of(solid_id)
            {
                let tris = face_triangle_positions(dm, faces, world.as_mat4());
                if !tris.is_empty() {
                    face_highlights.push(FaceHighlight { tris, color });
                }
            }
        };
        if let Some(HoverSub::Face { solid_id, face }) = &self.hover_sub {
            push_face_hi(solid_id, &[*face], [0.22, 0.65, 1.0, 0.24]);
        }
        if let Some(SubSelection::Faces {
            solid_id, faces, ..
        }) = &self.sub_sel
        {
            push_face_hi(solid_id, faces, [0.10, 0.50, 0.98, 0.36]);
        }

        // 2. 選中／懸停邊線與端點
        let mut push_edge_hi =
            |solid_id: &str, edges: &[u32], color: [f32; 4], width_px: f32, depth_test: bool| {
                if let Some(SceneNode::Solid(sol)) = self.session.doc.find(solid_id)
                    && let Some(dm) = self.meshes.get(&geom_key(&sol.geom))
                    && let Some(world) = self.session.doc.world_of(solid_id)
                {
                    let m = world.as_mat4();
                    for &ei in edges {
                        for (a, b) in edge_world_segments(dm, ei, m) {
                            thick_lines.push(ThickLineSegment {
                                a,
                                b,
                                color,
                                width_px,
                                depth_test,
                            });
                        }
                    }
                }
            };
        if let Some(HoverSub::Edge { solid_id, edge }) = &self.hover_sub {
            push_edge_hi(solid_id, &[*edge], [1.0, 0.56, 0.08, 0.95], 3.4, true);
        }
        if let Some(SubSelection::Edges {
            solid_id, edges, ..
        }) = &self.sub_sel
        {
            push_edge_hi(solid_id, edges, [0.05, 0.45, 0.98, 0.98], 4.0, false);
        }
        point_markers.extend(self.face_snap_marker());
        if let Some(HoverSub::Vertex { point }) = &self.hover_sub {
            point_markers.push(PointMarker {
                pos: *point,
                color: [1.0, 0.56, 0.08, 1.0],
                size_px: 10.0,
                depth_test: false,
            });
        }
        if let Some(SubSelection::Vertex { point, .. }) = &self.sub_sel {
            point_markers.push(PointMarker {
                pos: *point,
                color: [0.08, 0.72, 0.34, 1.0],
                size_px: 11.0,
                depth_test: false,
            });
        }

        // 3. 場景中所有可見草圖的封閉填色區與線條繪製
        let align_preview = self.arrange_preview();
        for mut sk in crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
        {
            if let Some(d) = self.input.drag_delta(sk.top_id) {
                sk.world = DMat4::from_translation(d) * sk.world;
            }
            // 對齊預覽：草圖與 2D 面也跟著懸停的對齊方式移動
            if let Some((_, d)) = align_preview.iter().find(|(id, _)| id == sk.top_id) {
                sk.world = DMat4::from_translation(*d) * sk.world;
            }
            if let Some((id, m)) = self.resize_preview()
                && id == sk.top_id
            {
                sk.world = m * sk.world;
            }
            let editing = self
                .sketch_session
                .as_ref()
                .is_some_and(|s| s.sketch_id == sk.node.id);
            let selected_sk = self
                .session
                .selection
                .iter()
                .any(|s| s == sk.top_id || s == &sk.node.id);
            let sig = sketch_entities_sig(&sk.node.entities);
            if let Some(regs) = self.sketch_regions.get(&sig) {
                let face = sk.node.face_contours.as_ref();
                // 「2D 面」的內孔不填色
                for reg in regs
                    .iter()
                    .filter(|r| face.is_none_or(|c| in_face(c, r.point)))
                {
                    let is_sel = matches!(
                        &self.sub_sel,
                        Some(SubSelection::SketchRegion { sketch_id, point })
                            if sketch_id == &sk.node.id
                                && (point[0] - reg.point[0]).abs() < 1e-4
                                && (point[1] - reg.point[1]).abs() < 1e-4
                    );
                    let is_hov = matches!(
                        &self.hover_sub,
                        Some(HoverSub::SketchRegion { sketch_id, point })
                            if sketch_id == &sk.node.id
                                && (point[0] - reg.point[0]).abs() < 1e-4
                                && (point[1] - reg.point[1]).abs() < 1e-4
                    );
                    let color = if is_sel {
                        [0.08, 0.48, 0.98, 0.38]
                    } else if is_hov {
                        [0.18, 0.62, 0.98, 0.30]
                    } else if face.is_some() {
                        [0.14, 0.54, 0.92, 0.38]
                    } else {
                        [0.14, 0.54, 0.92, 0.16]
                    };
                    let mut tris = Vec::with_capacity(reg.tris.len() / 2);
                    for xy in reg.tris.chunks_exact(2) {
                        let wp = sk
                            .world
                            .transform_point3(DVec3::new(xy[0] as f64, xy[1] as f64, 0.0))
                            .as_vec3();
                        tris.push([wp.x, wp.y, wp.z]);
                    }
                    if !tris.is_empty() {
                        sketch_fills.push(SketchFillOverlay { tris, color });
                    }
                }
            }

            let to_w = |p: [f64; 2]| -> Vec3 {
                sk.world
                    .transform_point3(DVec3::new(p[0], p[1], 0.0))
                    .as_vec3()
            };
            // v0.18 Stage 5：拖曳預覽中的圖元（只存在 SketchSession.drag 裡，
            // 不進 doc、不進 undo），在這裡取代 doc 圖元顯示；封閉填色仍用
            // doc 的區域（拖曳中不重算，填色落後一步是可接受的）。
            let preview = self
                .sketch_session
                .as_ref()
                .filter(|s| s.sketch_id == sk.node.id)
                .and_then(|s| s.drag_preview());
            let shown = preview.unwrap_or(&sk.node.entities);
            // v0.24：編輯中依約束診斷著色（黑＝已固定、藍＝還能動、紅＝衝突、橘＝選取）。
            let states = self
                .sketch_session
                .as_ref()
                .filter(|s| editing && s.sketch_id == sk.node.id)
                .map(|s| s.entity_states(&sk.node.constraints))
                .unwrap_or_default();
            let rgba = |c: egui::Color32, a: f32| {
                [
                    c.r() as f32 / 255.0,
                    c.g() as f32 / 255.0,
                    c.b() as f32 / 255.0,
                    a,
                ]
            };
            for ent in shown {
                let eid = geom::sketch::entity_id(ent);
                let ent_sel = self
                    .sketch_session
                    .as_ref()
                    .is_some_and(|s| s.selected_entity_ids.iter().any(|id| id == eid));
                let ent_hov = self
                    .sketch_session
                    .as_ref()
                    .is_some_and(|s| s.hovered_entity_id.as_deref() == Some(eid));
                let sk_hov = matches!(&self.hover_sub, Some(HoverSub::Sketch { sketch_id }) if sketch_id == &sk.node.id);
                let state = states.get(eid).copied();
                let (col, wpx) = if ent_sel && editing {
                    (rgba(sketch_dim::COLOR_SELECTED, 1.0), 3.4)
                } else if ent_sel {
                    ([0.05, 0.52, 0.98, 1.0], 3.4)
                } else if ent_hov || (sk_hov && !editing) {
                    ([0.96, 0.62, 0.20, 0.96], 3.0)
                } else if let Some(st) = state {
                    let c = match st {
                        sketch_dim::EntityState::Fixed => sketch_dim::COLOR_FIXED,
                        sketch_dim::EntityState::Free => sketch_dim::COLOR_FREE,
                        sketch_dim::EntityState::Conflict => sketch_dim::COLOR_CONFLICT,
                    };
                    (
                        rgba(c, 0.96),
                        if st == sketch_dim::EntityState::Conflict {
                            3.0
                        } else {
                            2.4
                        },
                    )
                } else if editing || selected_sk {
                    ([0.08, 0.38, 0.86, 0.96], 2.4)
                } else {
                    ([0.16, 0.44, 0.78, 0.88], 1.8)
                };
                let pts = sample_entity(ent, 64);
                for w in pts.windows(2) {
                    thick_lines.push(ThickLineSegment {
                        a: to_w(w[0]),
                        b: to_w(w[1]),
                        color: col,
                        width_px: wpx,
                        depth_test: !editing,
                    });
                }
            }

            if editing {
                // 繪製草圖局部座標軸提示線（紅 X / 綠 Y）
                let o = to_w([0.0, 0.0]);
                thick_lines.push(ThickLineSegment {
                    a: o,
                    b: to_w([22.0, 0.0]),
                    color: [0.90, 0.24, 0.18, 0.9],
                    width_px: 2.0,
                    depth_test: false,
                });
                thick_lines.push(ThickLineSegment {
                    a: o,
                    b: to_w([0.0, 22.0]),
                    color: [0.18, 0.68, 0.25, 0.9],
                    width_px: 2.0,
                    depth_test: false,
                });
                point_markers.push(PointMarker {
                    pos: o,
                    color: [0.15, 0.25, 0.40, 0.9],
                    size_px: 6.5,
                    depth_test: false,
                });
            }
        }

        // 4. 草圖工具預覽橡皮筋 + 尺寸標籤
        if let Some(ss) = &self.sketch_session
            && let Some(world) = self.session.doc.world_of(&ss.sketch_id)
        {
            let empty: &[SketchEntity] = &[];
            let doc_ents: &[SketchEntity] = match self.session.doc.find(&ss.sketch_id) {
                Some(SceneNode::Sketch(sk)) => &sk.entities,
                _ => empty,
            };
            let shown = ss.drag_preview().unwrap_or(doc_ents);
            ss.build_preview(
                world,
                shown,
                &mut thick_lines,
                &mut point_markers,
                &mut dim_overlays,
                &self.i18n,
            );
        }

        // 5. 參數特徵操作箭頭尺寸標籤與旋轉軸提示
        if let Some(fs) = &self.feature_session {
            dim_overlays.extend(fs.arrow_dim_overlays(&self.camera, vp_h, &self.i18n));
            if let FeatureKind::RevolveSketch { sketch_world, .. } = &fs.kind {
                let (p, d) = match (fs.axis_mode, &fs.kind) {
                    (
                        RevolveAxisMode::CustomEdge,
                        FeatureKind::RevolveSketch {
                            custom_axis: Some(ax),
                            ..
                        },
                    ) => (DVec3::from_array(ax.p), DVec3::from_array(ax.d)),
                    (RevolveAxisMode::SketchX, _) => (DVec3::ZERO, DVec3::X),
                    _ => (DVec3::ZERO, DVec3::Y),
                };
                // 自訂軸以所選線段中點為中心延伸
                let mid = if fs.axis_mode == RevolveAxisMode::CustomEdge {
                    p + d * 0.5
                } else {
                    p
                };
                let half = d.normalize_or(DVec3::Y) * 60.0_f64.max(d.length() * 0.75);
                let a = sketch_world.transform_point3(mid - half).as_vec3();
                let b = sketch_world.transform_point3(mid + half).as_vec3();
                if let Some((a, b)) = fs.axis_hover {
                    thick_lines.push(ThickLineSegment {
                        a,
                        b,
                        color: [1.0, 0.56, 0.08, 0.95],
                        width_px: 4.0,
                        depth_test: false,
                    });
                }
                thick_lines.push(ThickLineSegment {
                    a,
                    b,
                    color: [0.85, 0.22, 0.22, 0.92],
                    width_px: 2.4,
                    depth_test: false,
                });
            }
        }

        self.section_overlay(&mut sketch_fills, &mut thick_lines);
        self.place_face_overlays(&mut sketch_fills, &mut thick_lines, &mut point_markers);
        self.annotation_overlays(&mut thick_lines, &mut point_markers);
        self.arrange_overlays(
            vp_h,
            &mut face_highlights,
            &mut sketch_fills,
            &mut thick_lines,
            &mut point_markers,
        );

        (
            face_highlights,
            sketch_fills,
            thick_lines,
            point_markers,
            dim_overlays,
        )
    }

    fn draw_tree_node(&mut self, ui: &mut egui::Ui, node: &SceneNode, top_id: &str, is_top: bool) {
        let selected = self
            .session
            .selection
            .iter()
            .any(|s| s == node.id() || s == top_id);
        let (icon, hidden) = match node {
            SceneNode::Solid(s) => ("◆", s.hidden),
            SceneNode::Group(g) => ("▣", g.hidden),
            SceneNode::Sketch(sk) => (
                if sk.face_contours.is_some() {
                    "■"
                } else {
                    "✎"
                },
                sk.hidden,
            ),
            SceneNode::Assembly(a) => ("▦", a.hidden),
            SceneNode::Instance(i) => ("◇", i.hidden),
        };
        let mut label = panels::node_label(node, &self.i18n);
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
        let text = if hidden {
            self.tr_args(
                "panel.tree.item_hidden",
                &[("icon", icon), ("label", label.as_str())],
            )
        } else {
            format!("{icon} {label}")
        };
        ui.horizontal_wrapped(|ui| {
            if let SceneNode::Assembly(a) = node {
                let expanded = self.assembly_is_expanded(&a.id);
                if ui
                    .small_button(if expanded { "▾" } else { "▸" })
                    .on_hover_text(if expanded {
                        self.tr("panel.assembly.collapse")
                    } else {
                        self.tr("panel.assembly.expand")
                    })
                    .clicked()
                {
                    self.toggle_assembly_expanded(&a.id);
                }
            }
            if is_top {
                let eye = if hidden { "◌" } else { "👁" };
                if ui
                    .small_button(eye)
                    .on_hover_text(if hidden {
                        self.tr("panel.tree.show_item")
                    } else {
                        self.tr("panel.tree.hide_item")
                    })
                    .clicked()
                {
                    self.exec(Command::SetHidden {
                        ids: vec![node.id().to_owned()],
                        hidden: !hidden,
                    });
                }
            }
            if ui.selectable_label(selected, text).clicked() {
                let shift = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if matches!(node, SceneNode::Sketch(_))
                    && !shift
                    && self.session.selection.first().map(String::as_str) == Some(node.id())
                {
                    // 再次點擊已選中草圖也可保留選取；雙擊進入編輯見下
                }
                self.sub_sel = None;
                // 點節點列是整組選取，清掉實例選取（實例列點擊才設實例選取）
                self.clear_selected_instance();
                self.toggle_select(top_id, shift);
            }
            if let SceneNode::Sketch(sk) = node
                && ui
                    .small_button(self.tr("panel.tree.edit"))
                    .on_hover_text(self.tr("panel.tree.edit_sketch_hover"))
                    .clicked()
            {
                let sid = sk.id.clone();
                let now = ui.input(|i| i.time);
                self.enter_sketch_by_id(&sid, now);
            }
            if let SceneNode::Assembly(a) = node
                && ui
                    .small_button(self.tr("panel.assembly.reimport"))
                    .on_hover_text(self.tr("panel.assembly.reimport_hover"))
                    .clicked()
            {
                let aid = a.id.clone();
                self.reimport_assembly(aid);
            }
            // 一般實體「變零件」不在樹列放按鈕：0.20.5 起選取實體後在
            // 下方情境工具列按「變零件」（panels::context_items）。
            // 組裝 proto 列的「納入零件庫」仍在組裝樹（assembly_ctrl），
            // proto 不是可選取節點、情境列無法指明哪一個 proto。
        });
        // 實體與零件節點底下列出各自的螺紋孔與共用孔（0.24.1 停靠面板的完整物件樹）
        let (own_holes, own_shared) = match node {
            SceneNode::Solid(s) => (Some(&s.holes), Some(&s.shared_holes)),
            SceneNode::Instance(i) => (Some(&i.holes), Some(&i.shared_holes)),
            _ => (None, None),
        };
        let mut hole_rows: Vec<String> = Vec::new();
        if let Some(holes) = own_holes {
            let prefix = self.tr("panel.dock.holes_prefix").to_owned();
            for (n, h) in holes.iter().enumerate() {
                let spec = self
                    .session
                    .doc
                    .hole_specs
                    .iter()
                    .find(|s| s.id == h.spec_id)
                    .map(|s| s.name.as_str())
                    .unwrap_or("?");
                hole_rows.push(format!("◦ {prefix} {}（{spec}）", n + 1));
            }
        }
        if let Some(shared) = own_shared {
            let prefix = self.tr("panel.dock.shared_prefix").to_owned();
            for (n, h) in shared.iter().enumerate() {
                let def = self
                    .session
                    .doc
                    .part_library
                    .shared_holes
                    .iter()
                    .find(|s| s.id == h.shared_id)
                    .map(|s| s.name.as_str())
                    .unwrap_or("?");
                hole_rows.push(format!("◦ {prefix} {}（{def}）", n + 1));
            }
        }
        if !hole_rows.is_empty() {
            ui.indent(format!("holes_{}", node.id()), |ui| {
                for row in &hole_rows {
                    ui.label(
                        egui::RichText::new(row)
                            .size(12.0)
                            .color(ui_kit::LIGHT_CAD.muted),
                    );
                }
            });
        }
        if let SceneNode::Assembly(a) = node
            && self.assembly_is_expanded(&a.id)
        {
            self.draw_assembly_tree(ui, a);
        }
        if let SceneNode::Group(g) = node {
            ui.indent(g.id.clone(), |ui| {
                for ch in &g.children {
                    self.draw_tree_node(ui, ch, top_id, false);
                }
            });
        }
    }

    fn toggle_select(&mut self, top_id: &str, multi: bool) {
        self.gizmo.prompt = None;
        self.mat_live_preview = None;
        if multi {
            if let Some(pos) = self.session.selection.iter().position(|s| s == top_id) {
                self.session.selection.remove(pos);
            } else {
                self.session.selection.push(top_id.to_owned());
            }
        } else {
            self.session.selection = vec![top_id.to_owned()];
        }
    }

    /// 點到實體（網格也算）時的選取。Shift 或 Ctrl 是加選／取消另一個物體，才能和方塊一起做布林；
    /// 只有 Shift 點在「同一個實體已有的面選取」上時，才是加減面。
    fn click_solid_hit(
        &mut self,
        so: viewport::PickHit,
        pick_filter: PickFilter,
        shift: bool,
        ctrl: bool,
    ) {
        // 組裝實例的 solid_id 就是 instance id（flat.id），top_id 是組裝 id
        let instance_id = self.assembly_instance_for_pick(&so.top_id, &so.solid_id);
        if pick_filter == PickFilter::Solid {
            self.sub_sel = None;
            if let Some(iid) = instance_id.filter(|_| !shift && !ctrl) {
                self.select_assembly_instance(so.top_id.clone(), iid);
            } else {
                self.clear_selected_instance();
                self.toggle_select(&so.top_id, shift || ctrl);
            }
        } else if shift
            && let Some(SubSelection::Faces {
                solid_id,
                faces,
                last_planar,
                last_point,
                last_normal,
                ..
            }) = &mut self.sub_sel
            && *solid_id == so.solid_id
        {
            if let Some(pos) = faces.iter().position(|f| *f == so.face_index) {
                faces.remove(pos);
            } else {
                faces.push(so.face_index);
                *last_planar = so.planar;
                *last_point = so.face_center;
                *last_normal = so.normal;
            }
            self.assembly.selected_instance = instance_id.map(|iid| (so.top_id.clone(), iid));
            let msg = self
                .i18n
                .t_args("msg.select.faces", &[("count", &faces.len().to_string())]);
            self.set_ok(msg);
        } else if shift || ctrl {
            // 面選取只在單選時有意義，加選物體時清掉；多選也不保留單一實例選取
            self.sub_sel = None;
            self.clear_selected_instance();
            self.toggle_select(&so.top_id, true);
            let n = self.session.selection.len();
            if n > 0 {
                self.set_ok(self.tr_args("msg.select.count", &[("count", &n.to_string())]));
            }
        } else {
            self.toggle_select(&so.top_id, false);
            // 點中組裝實例：記下實例選取並確保組裝樹展開；一般實體則清除
            let instance_label = instance_id
                .as_ref()
                .and_then(|iid| self.assembly_instance_label(&so.top_id, iid));
            match instance_id {
                Some(iid) => {
                    self.expand_assembly(&so.top_id);
                    self.assembly.selected_instance = Some((so.top_id.clone(), iid));
                }
                None => self.clear_selected_instance(),
            }
            self.sub_sel = Some(SubSelection::Faces {
                solid_id: so.solid_id,
                faces: vec![so.face_index],
                last_planar: so.planar,
                last_point: so.face_center,
                last_normal: so.normal,
            });
            if let Some(label) = instance_label {
                self.set_ok(self.tr_args("msg.assembly.instance_selected", &[("name", &label)]));
            } else {
                self.set_ok(if so.planar {
                    self.tr_args("msg.select.plane", &[("index", &so.face_index.to_string())])
                } else {
                    self.tr_args(
                        "msg.select.surface",
                        &[("index", &so.face_index.to_string())],
                    )
                });
            }
        }
    }

    /// 套用內建程序貼圖（0.3 階段 C）：建/更新自訂材質定義並套用到選取。
    fn apply_builtin_texture(&mut self, builtin_id: &str) {
        let Some(def) = geom::texture::builtin_texture(builtin_id) else {
            return;
        };
        if self.session.selection.is_empty() {
            return;
        }
        let id = format!("cm_builtin_{builtin_id}");
        let existing = self.session.doc.custom_material(&id).cloned();
        let material = geom::CustomMaterial {
            id,
            name: self
                .i18n
                .t(&format!("panel.material.builtin.{builtin_id}"))
                .to_owned(),
            base_color: existing.as_ref().map_or(def.base_color, |m| m.base_color),
            metallic: existing.as_ref().map_or(def.metallic, |m| m.metallic),
            roughness: existing.as_ref().map_or(def.roughness, |m| m.roughness),
            clearcoat: existing.as_ref().map_or(0.0, |m| m.clearcoat),
            builtin_texture: Some(builtin_id.to_owned()),
            texture_scale_mm: existing
                .as_ref()
                .map_or(def.scale_mm, |m| m.texture_scale_mm),
            ..Default::default()
        };
        let ids = self.session.selection.clone();
        self.exec(Command::UpsertCustomMaterial {
            material,
            textures: Vec::new(),
            apply_ids: ids,
        });
    }

    /// 自訂材質的貼圖槽位組（0.3 階段 C）：內建程序生成＋保留貼圖解碼，
    /// 快取避免每幀解碼。無貼圖回 None。
    fn texture_set_for(
        &self,
        custom: Option<&geom::CustomMaterial>,
    ) -> Option<std::sync::Arc<(String, geom::texture::TextureSlots)>> {
        let c = custom?;
        let slot_ids = [
            c.textures.base_color.as_ref().map(|r| r.texture.as_str()),
            c.textures
                .metallic_roughness
                .as_ref()
                .map(|r| r.texture.as_str()),
            c.textures.normal.as_ref().map(|r| r.texture.as_str()),
            c.textures.emissive.as_ref().map(|r| r.texture.as_str()),
            c.textures.occlusion.as_ref().map(|r| r.texture.as_str()),
        ];
        if c.builtin_texture.is_none() && slot_ids.iter().all(|i| i.is_none()) {
            return None;
        }
        let mut key = format!("{}|{:?}", c.id, c.builtin_texture);
        for id in slot_ids.iter().flatten() {
            key.push('|');
            key.push_str(id);
            if let Some(t) = self.session.doc.textures.iter().find(|t| &t.id == id) {
                key.push_str(&geom::hash_text(&t.data));
            }
        }
        if let Some(hit) = self.mat_tex_cache.borrow().get(&key) {
            return Some(hit.clone());
        }
        let mut slots = c
            .builtin_texture
            .as_deref()
            .map(geom::texture::builtin_texture_slots)
            .unwrap_or_default();
        let decode = |r: Option<&geom::TextureRef>| {
            let r = r?;
            let stored = self
                .session
                .doc
                .textures
                .iter()
                .find(|t| t.id == r.texture)?;
            let bytes = geom::b64::decode(&stored.data).ok()?;
            geom::texture::decode_image_bytes(&bytes).ok()
        };
        if let Some(t) = decode(c.textures.base_color.as_ref()) {
            slots.base_color = Some(t);
        }
        if let Some(t) = decode(c.textures.metallic_roughness.as_ref()) {
            slots.metallic_roughness = Some(t);
        }
        if let Some(t) = decode(c.textures.normal.as_ref()) {
            slots.normal = Some(t);
        }
        if let Some(t) = decode(c.textures.emissive.as_ref()) {
            slots.emissive = Some(t);
        }
        if let Some(t) = decode(c.textures.occlusion.as_ref()) {
            slots.occlusion = Some(t);
        }
        if slots.is_empty() {
            return None;
        }
        let arc = std::sync::Arc::new((key.clone(), slots));
        self.mat_tex_cache.borrow_mut().insert(key, arc.clone());
        Some(arc)
    }

    fn build_render_instances(&self) -> Vec<RenderInstance> {
        let mut preview_top_deltas: HashMap<String, DMat4> = HashMap::new();
        let dragging = self.gizmo.drag.as_ref().is_some_and(|d| d.moved);
        if dragging {
            for n in &self.session.doc.nodes {
                if let Some(new_top) = self.gizmo.preview_top_matrix(n) {
                    let old_top = t_to_mat(n.transform());
                    preview_top_deltas.insert(n.id().to_owned(), new_top * old_top.inverse());
                }
            }
        }

        // 預覽取代原實體時隱藏原實體：in-place 特徵（圓角等）與布林
        // 擠出（差集預覽是 host 子集，不隱藏會被原實體完全遮住）。
        let hide_target_solid_id = self
            .feature_session
            .as_ref()
            .filter(|_| self.feature_preview.is_some())
            .and_then(|fs| {
                if fs.is_in_place_solid_feature() {
                    fs.target_solid_id().map(str::to_owned)
                } else {
                    fs.preview_host_id(&self.session)
                }
            });

        for n in &self.session.doc.nodes {
            if let Some(d) = self.input.drag_delta(n.id()) {
                preview_top_deltas.insert(n.id().to_owned(), DMat4::from_translation(d));
            }
        }
        for (id, d) in self.arrange_preview() {
            preview_top_deltas.insert(id, DMat4::from_translation(d));
        }

        let resize = self.resize_preview();
        let pattern_copies = self.pattern_preview();
        let mut instances = Vec::new();
        let import_live = self.import_preview_live();
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
        {
            for m in pattern_copies
                .iter()
                .filter(|(id, _)| id == flat.top_id)
                .flat_map(|(_, m)| m)
            {
                let mut copy = RenderInstance::from_material(
                    geom_key(&flat.geom),
                    (*m * flat.world).as_mat4(),
                    &flat.color,
                    flat.mat,
                    self.session.doc.resolve_custom(flat.mat),
                    false,
                    false,
                );
                copy.opacity = 0.6;
                copy.texture_set = self.texture_set_for(self.session.doc.resolve_custom(flat.mat));
                copy.use_uv = flat.geom.has_uv();
                instances.push(copy);
            }
            if hide_target_solid_id.as_deref() == Some(flat.id) {
                continue;
            }
            let top_selected = self
                .session
                .selection
                .iter()
                .any(|s| s == flat.top_id || s == flat.id);
            // 有實例選取時只有該實例反白；否則整組（top_id）反白維持既有行為
            let selected = match &self.assembly.selected_instance {
                Some((aid, iid)) if aid == flat.top_id => flat.instance_id == Some(iid.as_str()),
                _ => top_selected,
            };
            let hovered = !selected && self.hovered_top_id.as_deref() == Some(flat.top_id);
            let preview_key = self
                .mesh_preview_key(flat.id)
                .or_else(|| self.nurbs_edit_preview_key(flat.id));
            // 檢視轉換結果時不套選取色，才看得清楚新的面與邊線
            let selected = selected && preview_key.is_none();
            let k = preview_key.unwrap_or_else(|| self.display_mesh_key(flat.id, &flat.geom));

            let (eff_color, eff_mat) = if let Some((ids, mat, col)) = &self.mat_live_preview
                && ids.iter().any(|id| id == flat.top_id || id == flat.id)
            {
                (col.as_str(), Some(mat))
            } else {
                (&*flat.color, flat.mat)
            };
            // 0.31.2 匯入對話框的即時預覽：選取的物體換成預覽材質
            let (custom, tex_set) = match &import_live {
                Some((m, t)) if top_selected => (Some(*m), t.clone()),
                _ => {
                    let c = self.session.doc.resolve_custom(eff_mat);
                    (c, self.texture_set_for(c))
                }
            };

            // 剖面顯示（0.38.1）：裁切網格已在世界座標，模型矩陣用單位矩陣
            if self.analysis.section_view
                && let Some(ck) = self.analysis.clipped.get(flat.id)
            {
                let mut inst = RenderInstance::from_material(
                    ck.clone(),
                    DMat4::IDENTITY.as_mat4(),
                    eff_color,
                    eff_mat,
                    custom,
                    selected,
                    hovered,
                );
                inst.texture_set = tex_set.clone();
                inst.use_uv = flat.geom.has_uv();
                instances.push(inst);
                continue;
            }
            // 錄製動畫移動組裝裡的單一零件：拖拉預覽只套在那個零件上
            let rec_inst = self.anim_rec_instance();
            let delta_for_flat = preview_top_deltas.get(flat.top_id).filter(|_| match &rec_inst {
                Some((aid, iid)) if aid == flat.top_id => flat.instance_id == Some(iid.as_str()),
                _ => true,
            });
            if let Some(delta_m) = delta_for_flat {
                // 拖拉中：原位置繪製淡灰殘影，預覽位置繪製完整材質實體
                instances.push(RenderInstance {
                    geom_key: k.clone(),
                    model: flat.world.as_mat4(),
                    color: [0.55, 0.60, 0.66],
                    selected: false,
                    hovered: false,
                    metalness: 0.0,
                    roughness: 0.9,
                    opacity: 0.24,
                    clearcoat: 0.0,
                    texture_kind: 0,
                    emissive: [0.0; 3],
                    texture_set: None,
                    texture_scale_mm: 100.0,
                    use_uv: false,
                    alpha_cutoff: 0.0,
                });
                let moved_world = *delta_m * flat.world;
                let mut inst = RenderInstance::from_material(
                    k,
                    moved_world.as_mat4(),
                    eff_color,
                    eff_mat,
                    custom,
                    selected,
                    false,
                );
                inst.texture_set = tex_set.clone();
                inst.use_uv = flat.geom.has_uv();
                instances.push(inst);
            } else {
                let world = match resize {
                    Some((id, m)) if id == flat.top_id => m * flat.world,
                    _ => flat.world,
                };
                let mut inst = RenderInstance::from_material(
                    k,
                    world.as_mat4(),
                    eff_color,
                    eff_mat,
                    custom,
                    selected,
                    hovered,
                );
                inst.texture_set = tex_set.clone();
                inst.use_uv = flat.geom.has_uv();
                instances.push(inst);
            }
        }
        // 自由曲面工具的預覽網格已在座標系內，模型矩陣用單位矩陣
        if let Some(arrange_ctrl::Arrange::Nurbs(t)) = &self.arrange
            && t.kind != nurbs_ctrl::NurbsKind::Edit
            && let Some(pkey) = &t.preview_key
        {
            instances.push(RenderInstance {
                geom_key: pkey.clone(),
                model: DMat4::IDENTITY.as_mat4(),
                color: [0.18, 0.60, 0.96],
                selected: true,
                hovered: false,
                metalness: 0.12,
                roughness: 0.42,
                opacity: 0.82,
                clearcoat: 0.0,
                texture_kind: 0,
                emissive: [0.0; 3],
                texture_set: None,
                texture_scale_mm: 100.0,
                use_uv: false,
                alpha_cutoff: 0.0,
            });
        }
        if let Some((pkey, _, world)) = &self.feature_preview {
            instances.push(RenderInstance {
                geom_key: pkey.clone(),
                model: world.as_mat4(),
                color: [0.18, 0.60, 0.96],
                selected: true,
                hovered: false,
                metalness: 0.12,
                roughness: 0.42,
                opacity: 0.82,
                clearcoat: 0.0,
                texture_kind: 0,
                emissive: [0.0; 3],
                texture_set: None,
                texture_scale_mm: 100.0,
                use_uv: false,
                alpha_cutoff: 0.0,
            });
        }
        instances
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.guard_window_close(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(target_arch = "wasm32")]
        {
            self.last_ctx = Some(ctx.clone());
            for action in web::drain_actions() {
                match action {
                    web::WebAction::OpenD123 { name, bytes } => {
                        let text = String::from_utf8(bytes).map_err(|e| e.to_string());
                        self.apply_open_d123_text(text, Some(PathBuf::from(&name)), &name);
                    }
                    web::WebAction::ImportAny { name, bytes } => {
                        self.apply_import_any_bytes(&name, &bytes, None);
                    }
                    web::WebAction::ImportStepAssembly {
                        name,
                        bytes,
                        target,
                    } => {
                        self.apply_assembly_step_bytes(&name, &bytes, None, target);
                    }
                    web::WebAction::LoadFont { name, bytes } => self.apply_loaded_font(name, bytes),
                    web::WebAction::SaveFinished {
                        name,
                        project,
                        message,
                    } => {
                        self.web_save_finished(name, project, message, &ctx);
                    }
                    web::WebAction::SaveNeedsName {
                        name,
                        bytes,
                        project,
                        message,
                    } => {
                        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                        self.save_name_dialog = Some(SaveNameDialog {
                            name,
                            ext,
                            bytes,
                            project,
                            message,
                            focus: true,
                        });
                    }
                    web::WebAction::SaveCancelled { project } => {
                        self.web_save_cancelled(project);
                    }
                    web::WebAction::ImportMaterialFiles { files } => {
                        self.start_material_import(files);
                    }
                    web::WebAction::MergeMaterialLibrary { bytes, .. } => {
                        self.merge_material_library_bytes(&bytes);
                    }
                    web::WebAction::MaterialLibraryLoaded { result } => {
                        self.material_library_loaded(result);
                    }
                    web::WebAction::MaterialLibrarySaveFailed { error } => {
                        self.set_err(self.tr_args("err.matlib.save", &[("error", &error)]));
                    }
                    web::WebAction::UpdateChecked { result } => {
                        self.update_checked_web(result);
                    }
                }
            }
        }
        self.update_startup_tick(&ctx);
        self.update_poll(&ctx);
        self.poll_worker(&ctx);
        self.ai_poll(&ctx);
        self.validate_selected_instance();
        self.frames_tick(&ctx);
        self.anim_tick(&ctx);
        self.validate_picked_hole();
        self.validate_hole_state();
        self.validate_shared_hole_state();
        self.ensure_meshes();
        self.ensure_sketch_regions();
        self.sync_feature_preview();
        if self.unsaved_prompt.is_none()
            && self.assembly.dialog.is_none()
            && !self.parts_dialog_open()
            && !self.holes_dialog_open()
            && !self.shared_dialog_open()
            && self.frames_job.is_none()
            && self.frames_dialog.is_none()
        {
            self.handle_shortcuts(&ctx);
        }
        self.sync_arrange();
        self.poll_mesh_job(&ctx);
        if self.unsaved_prompt.is_none() {
            self.svg_dialog_ui(&ctx);
            self.unit_dialog_ui(&ctx);
            self.step_import_dialog_ui(&ctx);
            self.export_format_dialog_ui(&ctx);
            self.anim_export_dialog_ui(&ctx);
            self.frames_dialog_ui(&ctx);
            self.frames_progress_ui(&ctx);
            self.assembly_dialog_ui(&ctx);
            self.parts_dialogs_ui(&ctx);
            self.hole_spec_dialog_ui(&ctx);
            self.shared_dialog_ui(&ctx);
            self.update_dialog_ui(&ctx);
        }

        // 同步材質面板狀態
        if !self.session.selection.is_empty()
            && let Some(flat) = self
                .session
                .doc
                .flatten(false)
                .into_iter()
                .find(|f| self.session.selection.iter().any(|s| s == f.top_id))
        {
            self.mat_picker.sync_from(flat.mat, &flat.color);
        }

        self.dock_sync();
        self.toolbar_ui(ui);

        self.status_bar_ui(ui);
        // 左右停靠面板要在 CentralPanel 之前加入，視口才會讓出位置
        self.dock_ui(ui);
        self.ai_panel_ui(ui);
        self.anim_rec_bar_ui(&ctx);

        // 浮動材質與顏色視窗
        // 語系改變時重建材質名稱表（與 inspector 各自一份，只在語系不同時重建）
        if self.mat_names_lang != self.i18n.current_lang() {
            self.mat_names = inspector::material_names(&self.i18n);
            self.mat_names_lang = self.i18n.current_lang().to_owned();
        }
        // 材質視窗文字每幀由 i18n 借出（&str，不配置字串）
        // 個人材質庫顯示在材質球清單的「預設」下方（0.31.0）
        if self.mat_picker.open {
            self.ensure_material_library();
            self.mat_picker.library = self.material_library_items(&ctx);
        }
        let mat_texts = MaterialTexts {
            window_title: self.i18n.t("dialog.material.title"),
            need_selection: self.i18n.t("dialog.material.need_selection"),
            hex_label: self.i18n.t("panel.inspector.hex"),
            overlay_label: self.i18n.t("panel.material.overlay"),
            overlay_hint: self.i18n.t("panel.material.overlay_hint"),
            palette_label: self.i18n.t("panel.material.palette"),
            current_fmt: self.i18n.t("panel.material.current"),
            preset_hover_fmt: self.i18n.t("panel.material.preset_hover"),
            custom_title: self.i18n.t("panel.material.custom_title"),
            custom_delete: self.i18n.t("panel.material.custom_delete"),
            builtin_title: self.i18n.t("panel.material.builtin_title"),
            open_library: self.i18n.t("panel.material.open_library"),
            library_title: self.i18n.t("panel.material.library_title"),
            import_material: self.i18n.t("panel.material.import_material"),
            metallic_label: self.i18n.t("panel.material.metallic"),
            roughness_label: self.i18n.t("panel.material.roughness"),
            clearcoat_label: self.i18n.t("panel.material.clearcoat"),
            texture_scale_label: self.i18n.t("panel.material.texture_scale"),
        };
        // 自訂材質清單（0.29.0）：名稱＋色票＋使用中標記，供套用/刪除
        let custom_items: Vec<CustomMaterialItem> = self
            .session
            .doc
            .custom_materials
            .iter()
            .map(|m| CustomMaterialItem {
                id: m.id.clone(),
                name: m.name.clone(),
                hex: m.display_hex(),
                metallic: m.metallic,
                roughness: m.roughness,
                clearcoat: m.clearcoat,
                texture_scale_mm: m.texture_scale_mm,
                used: self.session.doc.custom_material_ref_count(&m.id) > 0,
            })
            .collect();
        let builtin_items: Vec<BuiltinTextureItem> = geom::texture::BUILTIN_TEXTURES
            .iter()
            .map(|b| BuiltinTextureItem {
                id: b.id.to_owned(),
                name: self
                    .i18n
                    .t(&format!("panel.material.builtin.{}", b.id))
                    .to_owned(),
                hex: geom::CustomMaterial {
                    base_color: b.base_color,
                    ..Default::default()
                }
                .display_hex(),
            })
            .collect();
        match material_window_ui(
            &ctx,
            &mut self.mat_picker,
            !self.session.selection.is_empty(),
            &mat_texts,
            &self.mat_names,
            &custom_items,
            &builtin_items,
        ) {
            MaterialPickerAction::Preview { mat, color } => {
                if !self.session.selection.is_empty() {
                    self.mat_live_preview = Some((self.session.selection.clone(), mat, color));
                }
            }
            MaterialPickerAction::Commit { mat, color } => {
                self.mat_live_preview = None;
                if !self.session.selection.is_empty() {
                    let ids = self.session.selection.clone();
                    self.exec(Command::SetMaterial {
                        ids,
                        mat,
                        color: Some(color),
                    });
                }
            }
            MaterialPickerAction::DeleteCustom { id } => {
                self.mat_live_preview = None;
                self.exec(Command::DeleteCustomMaterial { id });
            }
            MaterialPickerAction::ApplyBuiltin { builtin_id } => {
                self.mat_live_preview = None;
                self.apply_builtin_texture(&builtin_id);
            }
            MaterialPickerAction::OpenLibrary => {
                self.mat_live_preview = None;
                self.matlib.open = true;
            }
            MaterialPickerAction::ApplyLibrary { id } => {
                self.mat_live_preview = None;
                self.apply_library_material(&id, true);
            }
            MaterialPickerAction::ImportMaterial => {
                self.mat_live_preview = None;
                self.pick_material_import_files();
            }
            MaterialPickerAction::EditCustom {
                id,
                metallic,
                roughness,
                clearcoat,
                texture_scale_mm,
            } => {
                if let Some(mut def) = self.session.doc.custom_material(&id).cloned() {
                    def.metallic = metallic;
                    def.roughness = roughness;
                    def.clearcoat = clearcoat;
                    def.texture_scale_mm = texture_scale_mm;
                    self.exec(Command::UpsertCustomMaterial {
                        material: def,
                        textures: Vec::new(),
                        apply_ids: Vec::new(),
                    });
                }
            }
            MaterialPickerAction::None => {}
        }
        // 個人材質庫視窗與匯入對話框（0.31.0）
        self.material_library_ui(&ctx);

        let mut vp_rect_for_prompt = None;
        let mut gizmo_draw_info = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                vp_rect_for_prompt = Some(rect);
                self.last_vp_aspect = (rect.width() / rect.height().max(1.0)).max(0.01);

                let gizmo_visible = self.gizmo.enabled
                    && self.arrange.is_none()
                    && !self.input.moving_objects()
                    && !self.session.selection.is_empty()
                    && self.sketch_session.is_none()
                    && self.feature_session.is_none()
                    && !self.anim.previewing;
                let base_center = self.gizmo_base_center();
                let gizmo_center = self.gizmo.gizmo_center_with_drag(base_center);
                let g_scale = gizmo_scale(&self.camera, gizmo_center, rect.height());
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

                let ppp = ui.ctx().pixels_per_point();
                self.vp_px = (
                    (rect.width() * ppp).round().max(0.0) as u32,
                    (rect.height() * ppp).round().max(0.0) as u32,
                );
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
                self.draw_face_snap_label(ui, rect);
                self.draw_sketch_plane_chooser(ui, rect);

                for ev in events {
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
                        ViewportEvent::GizmoHover(h) => {
                            self.gizmo.hover = h;
                            if h.is_some() {
                                self.hovered_top_id = None;
                            }
                        }
                        ViewportEvent::GizmoPress {
                            handle,
                            local_x,
                            local_y,
                            width,
                            height,
                        } => {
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
                        ViewportEvent::GizmoDragMove {
                            local_x,
                            local_y,
                            width,
                            height,
                            alt,
                        } => {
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
                        ViewportEvent::GizmoDragEnd => {
                            self.face_snap_hover = None;
                            if let Some(cmd) = self.gizmo.end_drag(self.doc_rev) {
                                self.exec_gizmo(cmd);
                            }
                        }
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
                        ViewportEvent::HoverMove {
                            local_x,
                            local_y,
                            width,
                            height,
                        } => {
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
                                let (next_top, next_sub) = {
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
                                    } else {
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
                                };
                                self.hovered_top_id = next_top;
                                self.hover_sub = next_sub;
                            }
                        }
                        ViewportEvent::HoverLeave => {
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
                        ViewportEvent::DoubleClicked { .. }
                            if self.panels.place.is_some() || self.arrange.is_some() => {}
                        ViewportEvent::DoubleClicked {
                            local_x,
                            local_y,
                            width,
                            height,
                        } => {
                            let pick_filter = self.effective_pick_filter();
                            let now_sec = ctx.input(|i| i.time);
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
                            } else {
                                let (orig, dir) =
                                    self.camera.ray_from_screen(local_x, local_y, width, height);
                                let solids = self.collect_solid_pick_targets();
                                let sketches = self.collect_sketch_pick_targets();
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
                                } else if let Some(sh) = pick_sketch(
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
                        ViewportEvent::Clicked {
                            local_x,
                            local_y,
                            width,
                            height,
                            shift,
                        } => {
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
                            } else if let Some(ss) = &mut self.sketch_session {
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
                                    match ss.on_click(&sk, wpp, &self.i18n, shift || ctrl) {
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
                                } else {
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
                                    } else if let Some(ep) = e_hit
                                        && (pick_filter == PickFilter::Edge
                                            || solid_hit.as_ref().is_none_or(|so| {
                                                (ep.point - orig).length() <= so.distance + 2.5
                                            }))
                                    {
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
                                self.fire_armed();
                            }
                        }
                    }
                }
            });

        // 若使用者正在 2D 草圖模式，於畫布上方顯示草圖繪製工具條
        if let Some(stage) = vp_rect_for_prompt {
            self.picked_hole_overlay_ui(&ctx, stage);
            self.anim_collision_overlay_ui(&ctx, stage);
            self.explode_arrows_overlay_ui(&ctx, stage);
            self.physics_bounce_overlay_ui(&ctx, stage);
            self.modeling_window_ui(&ctx);
            self.analysis_windows_ui(&ctx);
            self.anim_path_overlay_ui(&ctx, stage);
            self.overlays_ui(&ctx, stage);
            self.hole_props_ui(&ctx, stage);
            // 物件樹、屬性、零件庫、共用孔、螺紋孔都在左右停靠面板（dock.rs），
            // 工具列「物件樹」分類的按鈕切換右側分頁。
            self.part_edit_banner_ui(&ctx, stage);
            self.shared_hole_edit_banner_ui(&ctx, stage);
            self.drive_screenshot(&ctx, stage);
        }

        let unit = self.unit();
        if let Some(vp_rect) = vp_rect_for_prompt
            && let Some(ss) = &mut self.sketch_session
        {
            let (ent_cnt, reg_cnt, sel_ents, cons, all_ents) =
                match self.session.doc.find(&ss.sketch_id) {
                    Some(SceneNode::Sketch(sk)) => {
                        let sig = sketch_entities_sig(&sk.entities);
                        let sel: Vec<geom::SketchEntity> = ss
                            .selected_entity_ids
                            .iter()
                            .filter_map(|id| {
                                sk.entities
                                    .iter()
                                    .find(|e| geom::sketch::entity_id(e) == id)
                            })
                            .cloned()
                            .collect();
                        (
                            sk.entities.len(),
                            self.sketch_regions.get(&sig).map(Vec::len).unwrap_or(0),
                            sel,
                            sk.constraints.clone(),
                            sk.entities.clone(),
                        )
                    }
                    _ => (0, 0, Vec::new(), Vec::new(), Vec::new()),
                };
            // v0.24：約束診斷（自由度、衝突）每幀更新快取，圖元著色與狀態列都讀它。
            ss.refresh_diag(&all_ents, &cons);
            let conflict_ids = ss.conflict_constraint_ids();
            // v0.20.5：已有約束標在圖元旁的小符號（IronCAD 式），點符號開
            // 工具列裡的小窗（停用／啟用／刪除／改尺寸）。符號錯開在錨點
            // 右上方，不擋端點拖曳；同錨點多個符號依 stack 橫向排開。
            // 按鈕至少 32×30，手機觸控點得到。
            if let Some(world) = self.session.doc.world_of(&ss.sketch_id) {
                for badge in constraint_badges(&all_ents, &cons, &self.i18n, unit) {
                    if !sketch_dim::badge_visible(
                        ss.symbol_mode,
                        &badge,
                        &ss.selected_entity_ids,
                        &conflict_ids,
                        ss.constraint_popup.as_deref(),
                    ) {
                        continue;
                    }
                    let in_conflict = conflict_ids.contains(&badge.constraint_id);
                    let wp = world
                        .transform_point3(DVec3::new(badge.local[0], badge.local[1], 0.0))
                        .as_vec3();
                    let Some(screen) =
                        self.camera
                            .world_to_screen(wp, vp_rect.width(), vp_rect.height())
                    else {
                        continue;
                    };
                    let pos = vp_rect.min
                        + egui::vec2(
                            screen[0] + 10.0 + badge.stack as f32 * 36.0,
                            screen[1] - 38.0,
                        );
                    let mut text = egui::RichText::new(&badge.text).size(14.0);
                    let edge = if !badge.enabled {
                        text = text.strikethrough().weak();
                        egui::Color32::from_rgb(148, 163, 184)
                    } else if in_conflict {
                        text = text.color(sketch_dim::COLOR_CONFLICT);
                        sketch_dim::COLOR_CONFLICT
                    } else if badge.reference {
                        text = text.color(egui::Color32::from_rgb(100, 116, 139));
                        egui::Color32::from_rgb(148, 163, 184)
                    } else {
                        text = text.color(egui::Color32::from_rgb(29, 78, 216));
                        egui::Color32::from_rgb(37, 99, 235)
                    };
                    let mut clicked = false;
                    egui::Area::new(egui::Id::unique((
                        "constraint_badge",
                        &badge.constraint_id,
                        badge.stack,
                        badge.local[0].to_bits(),
                        badge.local[1].to_bits(),
                    )))
                    .fixed_pos(pos)
                    .constrain_to(vp_rect)
                    .show(&ctx, |ui| {
                        let btn = egui::Button::new(text)
                            .min_size(egui::vec2(32.0, 30.0))
                            .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 225))
                            .stroke(egui::Stroke::new(1.0, edge));
                        clicked = ui.add(btn).on_hover_text(&badge.summary).clicked();
                    });
                    if clicked {
                        ss.constraint_popup = Some(badge.constraint_id.clone());
                    }
                }
            }
            let mut ui_act = SketchUiAction::None;
            // v0.24 智慧尺寸：等輸入的尺寸在圖上開輸入框（含過度約束三選一）。
            if let Some(anchor) = ss.pending_dim.as_ref().map(|pd| pd.anchor)
                && let Some(world) = self.session.doc.world_of(&ss.sketch_id)
            {
                let wp = world
                    .transform_point3(DVec3::new(anchor[0], anchor[1], 0.0))
                    .as_vec3();
                if let Some(screen) =
                    self.camera
                        .world_to_screen(wp, vp_rect.width(), vp_rect.height())
                {
                    egui::Area::new(egui::Id::unique("sketch_pending_dim"))
                        .fixed_pos(vp_rect.min + egui::vec2(screen[0] + 12.0, screen[1] + 8.0))
                        .constrain_to(vp_rect)
                        .order(egui::Order::Foreground)
                        .show(&ctx, |ui| {
                            ui_act = ss.pending_dim_ui(ui, &all_ents, &cons, &self.i18n);
                        });
                }
            }
            egui::Area::new(egui::Id::unique("sketch_floating_toolbar"))
                .fixed_pos(egui::pos2(vp_rect.left() + 12.0, vp_rect.top() + 10.0))
                .show(&ctx, |ui| {
                    ui.set_max_width((vp_rect.width() - 160.0).max(260.0));
                    let a = ss.toolbar_ui(ui, ent_cnt, reg_cnt, &sel_ents, &cons, &self.i18n);
                    if !matches!(a, SketchUiAction::None) {
                        ui_act = a;
                    }
                });
            match ui_act {
                SketchUiAction::AlignView => {
                    let sid = ss.sketch_id.clone();
                    if let Some(w) = self.session.doc.world_of(&sid) {
                        let o = w.transform_point3(DVec3::ZERO).as_vec3();
                        let n = w
                            .transform_vector3(DVec3::Z)
                            .as_vec3()
                            .normalize_or(Vec3::Z);
                        self.camera
                            .animate_to_plane(o, n, 110.0, ctx.input(|i| i.time));
                    }
                }
                SketchUiAction::Finish => {
                    self.sketch_session = None;
                    self.set_ok(self.tr("msg.sketch.done").to_owned());
                }
                SketchUiAction::StartExtrude => {
                    let sid = ss.sketch_id.clone();
                    self.session.selection = vec![sid];
                    self.start_extrude_action();
                }
                SketchUiAction::StartRevolve => {
                    let sid = ss.sketch_id.clone();
                    self.session.selection = vec![sid];
                    self.start_revolve_action();
                }
                SketchUiAction::AddConstraint(c) => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::AddConstraint {
                        sketch_id: sid,
                        constraint: c,
                    });
                }
                SketchUiAction::RemoveConstraint(id) => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::RemoveConstraint {
                        sketch_id: sid,
                        constraint_id: id,
                    });
                }
                SketchUiAction::UpdateDimension {
                    constraint_id,
                    value,
                } => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::UpdateDimension {
                        sketch_id: sid,
                        constraint_id,
                        value,
                    });
                }
                SketchUiAction::SetConstraintEnabled {
                    constraint_id,
                    enabled,
                } => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::SetConstraintEnabled {
                        sketch_id: sid,
                        constraint_id,
                        enabled,
                    });
                }
                SketchUiAction::SetReference {
                    constraint_id,
                    reference,
                } => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::SetConstraintReference {
                        sketch_id: sid,
                        constraint_id,
                        reference,
                    });
                }
                SketchUiAction::AddConstraintReplacing {
                    constraint,
                    disable,
                } => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::AddConstraintReplacing {
                        sketch_id: sid,
                        constraint,
                        disable,
                    });
                }
                SketchUiAction::StretchEdge { entity_id, length } => {
                    let sid = ss.sketch_id.clone();
                    self.exec(Command::StretchSketchEdge {
                        sketch_id: sid,
                        entity_id,
                        length,
                        moving: geom::EndPoint::End,
                    });
                }
                SketchUiAction::SmartScale => {
                    // 結束草圖編輯後對整張草圖開智慧縮放（寬／高尺寸線）。
                    // 共用孔編輯場景也適用：縮放的是編輯中的定義草圖，
                    // 之後按橫幅「完成編輯」存回、全部已挖洞一起重挖。
                    let sid = ss.sketch_id.clone();
                    self.sketch_session = None;
                    self.session.selection = vec![sid];
                    self.toggle_smart_scale();
                }
                SketchUiAction::None => {}
            }
        }

        // 若正在編輯參數化特徵，顯示右側參數浮動面板
        if let Some(vp_rect) = vp_rect_for_prompt
            && self.feature_session.is_some()
        {
            let mut act = FeaturePanelAction::None;
            let busy = self.worker.is_busy();
            let unit = self.unit();
            egui::Area::new(egui::Id::unique("feature_floating_panel"))
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(vp_rect.left() + 12.0, vp_rect.bottom() - 14.0))
                .constrain_to(vp_rect)
                .show(&ctx, |ui| {
                    if let Some(fs) = &mut self.feature_session {
                        act = fs.panel_ui(ui, busy, &self.i18n, unit);
                    }
                });
            match act {
                FeaturePanelAction::Apply => self.commit_feature_session(),
                FeaturePanelAction::Cancel => {
                    self.feature_session = None;
                    self.feature_preview = None;
                    self.pending_verify = None;
                    self.set_ok(self.tr("msg.feature.setting_cancelled").to_owned());
                }
                FeaturePanelAction::LoadFont => self.load_text_font(),
                FeaturePanelAction::Changed | FeaturePanelAction::None => {}
            }
        }

        // 選取草圖封閉區域時的快捷動作由情境工具列的「擠出／旋轉成形」提供

        // 若使用者剛點一下 Gizmo 把手，於把手旁顯示精準數值輸入框
        let replace_rev = self.gizmo.prompt.as_ref().and_then(|p| p.replace_rev);
        let unit = self.unit();
        if let (Some(vp_rect), Some((g_center, g_scale))) = (vp_rect_for_prompt, gizmo_draw_info)
            && let Some(cmd) = self.gizmo.show_numeric_prompt(
                &ctx,
                vp_rect,
                &self.camera,
                g_center,
                g_scale,
                &self.i18n,
                unit,
            )
        {
            if replace_rev == Some(self.doc_rev) {
                self.exec(Command::Undo);
            }
            self.exec_gizmo(cmd);
        }
        self.remember_focus(&ctx);
        self.unsaved_prompt_ui(&ctx);
        self.save_name_dialog_ui(&ctx);
    }
}

impl App {
    fn collect_solid_pick_targets(&self) -> Vec<SolidPickTarget<'_>> {
        self.collect_solid_pick_targets_fallback(false)
    }

    /// `fallback` 時幾何剛改變、網格還沒算好的實體用上一次的網格拾取：
    /// 共用孔／螺孔待挖連打時，剛挖完的面立刻能再點下一個位置，
    /// 不必等布林網格算完（一般選取維持嚴格，避免面編號對不上）。
    fn collect_solid_pick_targets_fallback(&self, fallback: bool) -> Vec<SolidPickTarget<'_>> {
        crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter_map(|flat| {
                let key = if fallback {
                    self.display_mesh_key(flat.id, &flat.geom)
                } else {
                    geom_key(&flat.geom)
                };
                self.meshes.get(&key).map(|dm| SolidPickTarget {
                    solid_id: flat.id,
                    top_id: flat.top_id,
                    mesh: dm,
                    model: flat.world.as_mat4(),
                })
            })
            .collect()
    }

    fn collect_sketch_pick_targets(&self) -> Vec<SketchPickTarget<'_>> {
        crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .map(|sk| {
                let sig = sketch_entities_sig(&sk.node.entities);
                let regs = self
                    .sketch_regions
                    .get(&sig)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                SketchPickTarget {
                    sketch_id: sk.node.id.as_str(),
                    top_id: sk.top_id,
                    world: sk.world,
                    entities: &sk.node.entities,
                    regions: regs,
                }
            })
            .collect()
    }
}

/// 介面語系的預設值；設定檔不存在或讀不到時使用。
const DEFAULT_LANG: &str = "zh-TW";

/// 布林運算的翻譯 key：與功能表的「聯集／差集／交集」共用，英文介面才會顯示英文。
/// 吸附標示的翻譯文字；viewport-egui 只負責畫，不碰 i18n。
fn snap_labels(i18n: &i18n::I18n) -> viewport_egui::SnapLabels<'_> {
    viewport_egui::SnapLabels {
        vertex: i18n.t("panel.snap.target_vertex"),
        midpoint: i18n.t("panel.snap.target_mid"),
        edge: i18n.t("panel.snap.target_edge"),
        sketch_end: i18n.t("panel.snap.sketch_end"),
        sketch_mid: i18n.t("panel.snap.sketch_mid"),
        sketch_center: i18n.t("panel.snap.sketch_center"),
        sketch_edge: i18n.t("panel.snap.sketch_edge"),
        sketch_grid: i18n.t("panel.snap.sketch_grid"),
    }
}

fn bool_op_label(op: BoolOp) -> &'static str {
    match op {
        BoolOp::Union => "tool.union.label",
        BoolOp::Cut => "tool.cut.label",
        BoolOp::Common => "tool.common.label",
    }
}

/// 偏好設定檔：`platform::config_dir` 給出的資料夾下的 `settings.ini`，
/// 多 key（`lang=`、`unit=`）讀－改－寫，互不洗掉。
/// 不放進專案檔，因為這是每台電腦的偏好，不是文件內容。
/// WASM 無設定檔，改走瀏覽器 localStorage（見 web.rs）。
fn settings_file() -> Option<PathBuf> {
    platform::config_dir(platform::current_os(), |k| std::env::var_os(k))
        .map(|d| d.join("settings.ini"))
}

fn parse_setting(text: &str, want: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        (key.trim() == want && !value.is_empty()).then(|| value.to_string())
    })
}

/// 在既有設定文字上更新一個 key，保留其他 key 與未知行。
fn upsert_setting(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for line in text.lines() {
        if !done && line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            out.push_str(&format!("{key}={value}\n"));
            done = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&format!("{key}={value}\n"));
    }
    out
}

fn load_setting(key: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        return web::local_storage_get(&format!("drawing123d.{key}"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let text = std::fs::read_to_string(settings_file()?).ok()?;
        parse_setting(&text, key)
    }
}

fn save_setting(key: &str, value: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        web::local_storage_set(&format!("drawing123d.{key}"), value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(path) = settings_file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::write(path, upsert_setting(&old, key, value));
    }
}

/// 讀取上次的語系；任何錯誤都當作沒有設定。
fn load_saved_lang() -> Option<String> {
    load_setting("lang")
}

fn save_lang(lang: &str) {
    save_setting("lang", lang);
}

/// 讀取上次的預設顯示單位。
fn load_saved_unit() -> Option<LengthUnit> {
    LengthUnit::from_code(&load_setting("unit")?)
}

fn save_unit(unit: LengthUnit) {
    save_setting("unit", unit.code());
}

/// 渲染預覽曝光：預設 1.0，範圍 0.2..=3.0（壞值當沒設定）。
fn parse_exposure(text: &str) -> Option<f32> {
    let v: f32 = text.trim().parse().ok()?;
    v.is_finite().then(|| v.clamp(0.2, 3.0))
}

fn load_saved_exposure() -> Option<f32> {
    parse_exposure(&load_setting("render_exposure")?)
}

pub(crate) fn save_exposure(v: f32) {
    save_setting("render_exposure", &format!("{:.3}", v.clamp(0.2, 3.0)));
}

fn load_saved_env() -> Option<RenderEnvironment> {
    RenderEnvironment::from_code(&load_setting("render_env")?)
}

pub(crate) fn save_env(env: RenderEnvironment) {
    save_setting("render_env", env.code());
}

fn load_saved_bg() -> Option<RenderBackground> {
    RenderBackground::from_code(&load_setting("render_bg")?)
}

pub(crate) fn save_bg(bg: RenderBackground) {
    save_setting("render_bg", bg.code());
}

fn parse_ssao(text: &str) -> Option<bool> {
    match text.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

fn load_saved_ssao() -> Option<bool> {
    parse_ssao(&load_setting("render_ssao")?)
}

pub(crate) fn save_ssao(on: bool) {
    save_setting("render_ssao", if on { "1" } else { "0" });
}

#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod select_tests;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    // 視窗抬頭只留產品名：版本與引擎名稱對使用者是雜訊
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Drawing123D")
        .with_inner_size([1360.0, 840.0]);

    // 圖示解析失敗時退回 eframe 預設圖示，不 panic：缺少或損毀的資產不該讓程式開不了。
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/design123.png")) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Drawing123D V17",
        options,
        Box::new(|cc| {
            configure_style_and_fonts(&cc.egui_ctx);
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                init_gpu_viewport(rs);
            }
            let mut app = App::new();
            if let Some(lang) = load_saved_lang() {
                app.i18n.set_lang(&lang);
                app.status = app.i18n.t("msg.status.ready_engine").to_owned();
            }
            if let Some(unit) = load_saved_unit() {
                app.default_unit = unit;
                app.apply_default_unit();
            }
            if let Some(exposure) = load_saved_exposure() {
                app.render_exposure = exposure;
            }
            if let Some(env) = load_saved_env() {
                app.render_env = env;
            }
            if let Some(bg) = load_saved_bg() {
                app.render_bg = bg;
            }
            if let Some(ssao) = load_saved_ssao() {
                app.render_ssao = ssao;
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    console_error_panic_hook::set_once();
    // 啟動期 panic（例如 GPU validation 失敗）要顯示在 #loading 上，
    // 不要靜默卡在載入畫面（0.3.0/0.3.1 WASM 載入故障的教訓）。
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        prev_hook(info);
        if let Some(loading) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("loading"))
        {
            let msg = format!("{info}")
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            loading.set_class_name("error");
            loading.set_inner_html(&format!(
                "<div class=\"box\"><div class=\"title\">Drawing123D 啟動失敗</div>\
                 <div>請重新整理頁面再試一次；如果一直失敗，請把下面的訊息回報給開發者。</div>\
                 <div class=\"detail\">{msg}</div></div>"
            ));
        }
    }));
    web::init_cadrum_wasm();

    wasm_bindgen_futures::spawn_local(async {
        let backends = web::detect_supported_backends().await;
        let web_options = web::build_web_options(backends);

        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("找不到 browser document");
        let canvas = document
            .get_element_by_id("drawing123d_canvas")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("找不到 #drawing123d_canvas");

        let result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| {
                    configure_style_and_fonts(&cc.egui_ctx);
                    if let Some(rs) = cc.wgpu_render_state.as_ref() {
                        init_gpu_viewport(rs);
                    }
                    let mut app = App::new();
                    if let Some(lang) = load_saved_lang() {
                        app.i18n.set_lang(&lang);
                        app.status = app.i18n.t("msg.status.ready_engine").to_owned();
                    }
                    if let Some(unit) = load_saved_unit() {
                        app.default_unit = unit;
                        app.apply_default_unit();
                    }
                    if let Some(exposure) = load_saved_exposure() {
                        app.render_exposure = exposure;
                    }
                    if let Some(env) = load_saved_env() {
                        app.render_env = env;
                    }
                    if let Some(bg) = load_saved_bg() {
                        app.render_bg = bg;
                    }
                    if let Some(ssao) = load_saved_ssao() {
                        app.render_ssao = ssao;
                    }
                    Ok(Box::new(app))
                }),
            )
            .await;

        // #loading 的去留由這裡決定：真的啟動成功才移除；失敗（例如圖形
        // 後端起不來）把錯誤顯示出來，不要靜默白頁。index.html 只處理
        // JS/WASM 載入本身的失敗與舊裝置能力偵測。
        if let Some(loading) = document.get_element_by_id("loading") {
            match result {
                Ok(()) => {
                    // web-sys 0.3.104 沒有 ChildNode feature（Element::remove
                    // 用不了），改用 Node 的 parent_node + remove_child。
                    if let Some(parent) = loading.parent_node() {
                        let _ = parent.remove_child(&loading);
                    }
                }
                Err(err) => {
                    loading.set_class_name("error");
                    loading.set_inner_html(
                        "<div class=\"box\">\
                         <div class=\"title\">Drawing123D 啟動失敗</div>\
                         <div>圖形後端無法啟動。請更新瀏覽器到最新版後重新整理；\
                         iPad / iPhone 需要 iPadOS / iOS 15 以上，\
                         如果裝置無法更新，請改用電腦版 Drawing123D。</div>\
                         <div class=\"detail\"></div></div>",
                    );
                    if let Ok(Some(detail)) = loading.query_selector(".detail") {
                        detail.set_text_content(Some(&format!("{err:?}")));
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod i18n_tests {
    use super::*;

    #[test]
    fn exposure_parse_clamps_and_rejects_bad() {
        assert_eq!(parse_exposure("1.5"), Some(1.5));
        assert_eq!(parse_exposure("99"), Some(3.0));
        assert_eq!(parse_exposure("0"), Some(0.2));
        assert_eq!(parse_exposure("abc"), None);
        assert_eq!(parse_exposure("inf"), None);
    }

    #[test]
    fn ssao_and_env_parse() {
        assert_eq!(parse_ssao("1"), Some(true));
        assert_eq!(parse_ssao("0"), Some(false));
        assert_eq!(parse_ssao("yes"), None);
        for env in RenderEnvironment::ALL {
            assert_eq!(RenderEnvironment::from_code(env.code()), Some(env));
        }
        assert_eq!(RenderEnvironment::from_code("nope"), None);
        for bg in RenderBackground::ALL {
            assert_eq!(RenderBackground::from_code(bg.code()), Some(bg));
        }
        assert_eq!(RenderBackground::from_code("nope"), None);
    }

    #[test]
    fn chrome_keys_resolve_in_both_languages() {
        // 工具列、選單、訊息用到的 key：每個語系都必須有值，否則會顯示 key 本身。
        let keys = [
            "menu.file.label",
            "menu.lang.reload",
            "tool.help.label",
            "tool.move.label",
            "tool.cat.edit.tip",
            "tool.prim_box.label",
            "tool.face_rect.label",
            "menu.display.pick_filter",
            "menu.display.general",
            "menu.display.render_preview",
            "menu.display.exposure",
            "menu.display.environment",
            "menu.display.env_studio",
            "menu.display.env_outdoor",
            "menu.display.env_indoor",
            "menu.display.background",
            "menu.display.bg_environment",
            "menu.display.bg_white",
            "menu.display.ssao",
            "menu.display.view_tip",
            "help.render.title",
            "help.render.body",
            "help.material_library.title",
            "help.material_library.body",
            "dialog.shot.filter",
            "err.shot.empty",
            "msg.shot.saved",
            "msg.lang.reloaded",
            "tool.duplicate.label",
            "tool.duplicate.tip",
            "tool.select_all.label",
            "tool.select_all.tip",
            "tool.object_tree.label",
            "tool.object_tree.tip",
            "menu.file.import",
            "menu.file.export",
            "dialog.filter.all_import",
            "dialog.step_import.title",
            "dialog.step_import.prompt",
            "dialog.step_import.general",
            "dialog.step_import.assembly",
            "dialog.export_format.title",
            "dialog.export_format.stl",
            "dialog.export_format.3mf",
            "dialog.shot.title",
            "dialog.shot.note",
            "dialog.shot.width",
            "dialog.shot.height",
            "dialog.shot.keep_aspect",
            "dialog.shot.presets",
            "dialog.shot.current",
            "dialog.shot.invalid",
            "err.shot.timeout",
            "err.import.unsupported",
            "err.export.bad_ext",
            "tool.ctx_export_3mf.label",
            "panel.assembly.explode_window_title",
            "tool.ctx_face_sketch.tip_curved",
            "tool.ctx_pushpull.tip_unavailable",
            "tool.ctx_make_part.tip_not_solid",
            "tool.ai.label",
            "tool.ai.tip",
            "panel.ai.title",
            "panel.ai.settings",
            "panel.ai.provider_openai",
            "panel.ai.provider_anthropic",
            "panel.ai.base_url",
            "panel.ai.model",
            "panel.ai.api_key",
            "panel.ai.save_key",
            "panel.ai.delete_key",
            "panel.ai.key_status_saved",
            "panel.ai.key_status_memory",
            "panel.ai.key_status_none",
            "panel.ai.send",
            "panel.ai.apply",
            "panel.ai.discard",
            "panel.ai.preview_title",
            "panel.ai.wasm_unsupported",
            "panel.ai.privacy_note",
            "panel.material.custom_title",
            "panel.material.custom_delete",
            "panel.material.builtin_title",
            "panel.material.open_library",
            "panel.material.library_title",
            "panel.material.import_material",
            "panel.matlib.import",
            "panel.matlib.apply",
            "panel.matlib.add_to_lib",
            "dialog.matlib.title",
            "dialog.mat_import.title",
            "dialog.mat_import.advice_over",
            "dialog.mat_import.size_suggested",
            "dialog.mat_import.preview",
            "dialog.mat_import.preview_sphere",
            "dialog.mat_import.preview_cube",
            "dialog.mat_import.preview_preparing",
            "dialog.mat_import.preview_none",
            "dialog.mat_import.preview_hint",
            "dialog.mat_import.preview_images",
            "panel.material.metallic",
            "panel.material.roughness",
            "panel.material.clearcoat",
            "panel.material.texture_scale",
            "panel.material.builtin.wood",
            "panel.material.builtin.brushed",
            "panel.material.builtin.leather",
            "panel.material.builtin.stone",
            "err.material.texture_format",
            "lint.title",
            "lint.check",
            "lint.empty_document.label",
            "lint.thin_wall.label",
            "lint.interference.label",
        ];
        let mut app = App::new();
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in keys {
                assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn import_export_kind_by_extension() {
        // 統一匯入／匯出依副檔名分流（大小寫不敏感）
        assert_eq!(import_kind_of("a.STL"), Some(ImportKind::Stl));
        assert_eq!(import_kind_of("a.step"), Some(ImportKind::Step));
        assert_eq!(import_kind_of("a.STP"), Some(ImportKind::Step));
        assert_eq!(import_kind_of("a.123dx"), Some(ImportKind::Dx123));
        assert_eq!(import_kind_of("a.svg"), Some(ImportKind::Vector2d));
        assert_eq!(import_kind_of("a.DXF"), Some(ImportKind::Vector2d));
        assert_eq!(import_kind_of("a.glb"), Some(ImportKind::Glb));
        assert_eq!(import_kind_of("a.d123"), None);
        assert_eq!(import_kind_of("noext"), None);
        assert_eq!(export_kind_of("model.stl"), Some(ExportKind::Stl));
        assert_eq!(export_kind_of("model.stp"), Some(ExportKind::Step));
        assert_eq!(export_kind_of("model.3MF"), Some(ExportKind::ThreeMf));
        assert_eq!(export_kind_of("model.glb"), Some(ExportKind::Glb));
        assert_eq!(export_kind_of("door.HTML"), Some(ExportKind::Html));
        assert_eq!(export_kind_of("door.htm"), Some(ExportKind::Html));
        assert_eq!(export_kind_of("view.svg"), Some(ExportKind::Svg));
        assert_eq!(export_kind_of("view.dxf"), Some(ExportKind::Dxf));
        assert_eq!(export_kind_of("model"), None);
        assert_eq!(export_kind_of("model.png"), None);
    }

    #[test]
    fn shot_size_validation() {
        use crate::chrome::shot_size_valid;
        assert!(shot_size_valid(1920, 1080));
        assert!(shot_size_valid(3840, 2160));
        assert!(shot_size_valid(7680, 4320));
        assert!(!shot_size_valid(15, 1080));
        assert!(!shot_size_valid(8193, 100));
        assert!(!shot_size_valid(8192, 8192));
    }

    #[test]
    fn assembly_keys_resolve_in_both_languages() {
        // V0.19 組裝匯入 UI 用到的 key：每個語系都必須有值
        let keys = [
            "dialog.step_import.assembly",
            "dialog.assembly_import.title",
            "dialog.assembly_import.prompt",
            "dialog.assembly_import.preview",
            "dialog.assembly_import.proto_line",
            "dialog.assembly_import.note",
            "dialog.assembly_import.reselect",
            "dialog.assembly_reimport.title",
            "dialog.assembly_reimport.body",
            "panel.assembly.kind",
            "panel.assembly.proto_count",
            "panel.assembly.instance_count",
            "panel.assembly.proto_line",
            "panel.assembly.proto_line_named",
            "panel.assembly.part",
            "panel.assembly.instance",
            "panel.assembly.position",
            "panel.assembly.inherit_color",
            "panel.assembly.reimport",
            "panel.assembly.reimport_hover",
            "panel.assembly.expand",
            "panel.assembly.collapse",
            "msg.assembly.cancelled",
            "msg.assembly.reimport_cancelled",
            "msg.assembly.instance_selected",
            "err.assembly.bad_ext",
            "err.assembly.parse_failed",
            "err.assembly.no_instances",
        ];
        let mut app = App::new();
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in keys {
                assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn parts_library_keys_resolve_in_both_languages() {
        // V0.19 零件庫 UI 用到的 key：每個語系都必須有值
        let keys = [
            "panel.kind.instance",
            "panel.parts.title",
            "panel.parts.open_button",
            "panel.parts.empty",
            "panel.parts.empty_hint",
            "panel.parts.row_detail",
            "panel.parts.add_instance",
            "panel.parts.add_instance_hover",
            "panel.parts.edit",
            "panel.parts.edit_geometry",
            "panel.parts.edit_geometry_hover",
            "panel.parts.editing_title",
            "panel.parts.editing_hint",
            "panel.parts.editing_saving",
            "panel.parts.edit_finish",
            "panel.parts.edit_cancel",
            "panel.parts.delete",
            "panel.parts.delete_hover",
            "panel.parts.add_to_library",
            "panel.parts.add_to_library_hover",
            "tool.ctx_make_part.label",
            "tool.ctx_make_part.tip",
            "panel.parts.in_library",
            "panel.parts.no_color",
            "panel.shared.open_button",
            "panel.shared.defs_title",
            "panel.parts.instances_header",
            "panel.parts.no_instances",
            "msg.parts.located",
            "panel.shared.uses_header",
            "panel.shared.no_uses",
            "panel.shared.use_detail",
            "panel.shared.blind_depth",
            "panel.shared.template_row",
            "msg.shared.located",
            "dialog.parts.add_title",
            "dialog.parts.add_body",
            "dialog.parts.add_solid_body",
            "dialog.parts.name_label",
            "dialog.parts.edit_title",
            "dialog.parts.rename_apply",
            "dialog.parts.default_color",
            "dialog.parts.color_apply",
            "dialog.parts.color_clear",
            "dialog.parts.reimport_geometry",
            "dialog.parts.reimport_hover",
            "dialog.parts.reimport_title",
            "dialog.parts.reimport_body",
            "msg.parts.add_cancelled",
            "msg.parts.reimport_cancelled",
            "msg.parts.solid_converting",
            "msg.parts.edit_saving",
            "err.parts.bad_ext",
            "err.parts.no_instances",
            "err.parts.name_blank",
            "err.parts.solid_busy",
            "err.parts.solid_missing",
            "err.parts.solid_changed",
            "err.parts.solid_failed",
            "err.parts.edit_busy",
            "err.parts.edit_changed",
            "err.parts.edit_failed",
            "err.parts.edit_no_solid",
            "err.parts.edit_multi_solid",
            "err.parts.edit_has_assembly",
        ];
        let mut app = App::new();
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in keys {
                assert_ne!(app.tr(key), key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn auto_node_names_follow_language_but_renamed_names_stay() {
        let mut app = App::new();
        // 自動名稱用到的 key：兩個語系都必須有值
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in [
                "panel.node.union_solid",
                "panel.node.cut_solid",
                "panel.node.common_solid",
                "panel.node.pushpull_solid",
                "panel.node.text_solid",
                "panel.node.extrude",
                "panel.node.revolve",
                "panel.node.sketch",
                "panel.node.group",
            ] {
                assert_ne!(app.i18n.t(key), key, "{lang} 缺少 {key}");
            }
        }
        let mut doc = doc::Doc::default();
        let id = doc.add_auto_solid(
            geom::Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            geom::Transform::default(),
            "tool.prim_box.label",
            "方塊",
            None,
        );
        for (lang, want) in [("zh-TW", "方塊 1"), ("en", "Box 1")] {
            app.i18n.set_lang(lang);
            assert_eq!(
                panels::node_label(doc.get(&id).unwrap(), &app.i18n),
                want,
                "{lang}"
            );
        }
        assert!(doc.rename(&id, "底座"));
        app.i18n.set_lang("en");
        assert_eq!(panels::node_label(doc.get(&id).unwrap(), &app.i18n), "底座");

        // 零件庫／共用孔／孔規格的預設名維持建立時的語言（0.21.2 還原
        // 語言中立 token）：名稱是純文字，切語系顯示不變。
        let mut doc2 = doc::Doc::default();
        let solid_id = doc2.add_auto_solid(
            geom::Geom::Prim {
                kind: geom::PrimKind::Box,
                params: Default::default(),
            },
            geom::Transform::default(),
            "panel.node.cut_solid",
            "差集實體",
            None,
        );
        let (part_id, _) = doc2
            .add_part_from_solid(
                &solid_id,
                "差集實體 1",
                "ISO-10303-21;".into(),
                "h".into(),
                "x.step".into(),
            )
            .unwrap();
        let shared_id = doc2
            .add_shared_hole(
                "共用孔 1".into(),
                vec![geom::SketchEntity::Circle {
                    id: "e_1".into(),
                    c: [0.0, 0.0],
                    r: 2.0,
                }],
                Vec::new(),
                [0.0, 0.0],
                0.0,
            )
            .unwrap();
        let spec_id = doc2
            .add_hole_spec(
                "M6 螺孔".into(),
                5.0,
                Some("M6 × 1.0".into()),
                Some(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            assert_eq!(doc2.part(&part_id).unwrap().name, "差集實體 1", "{lang}");
            assert_eq!(
                doc2.shared_hole(&shared_id).unwrap().name,
                "共用孔 1",
                "{lang}"
            );
            assert_eq!(doc2.hole_spec(&spec_id).unwrap().name, "M6 螺孔", "{lang}");
        }
    }

    #[test]
    fn viewcube_and_placement_names_resolve_in_both_languages() {
        // 視角方塊六個面、放置面板與游標提示用到的名稱：兩個語系都必須有值
        let mut app = App::new();
        let prims = [
            geom::PrimKind::Box,
            geom::PrimKind::Sphere,
            geom::PrimKind::Cylinder,
            geom::PrimKind::Cone,
            geom::PrimKind::Torus,
            geom::PrimKind::Wedge,
            geom::PrimKind::Prism,
            geom::PrimKind::Pyramid,
            geom::PrimKind::Hemisphere,
            geom::PrimKind::Thread,
        ];
        let faces = [
            geom::face_prim::FacePrimKind::Rect,
            geom::face_prim::FacePrimKind::Circle,
            geom::face_prim::FacePrimKind::Ellipse,
            geom::face_prim::FacePrimKind::Polygon,
        ];
        let mut keys: Vec<&str> = vec![
            "panel.viewcube.right",
            "panel.viewcube.left",
            "panel.viewcube.back",
            "panel.viewcube.front",
            "panel.viewcube.top",
            "panel.viewcube.bottom",
        ];
        keys.extend(prims.iter().map(|k| chrome::prim_key(*k)));
        keys.extend(faces.iter().map(|k| chrome::face_key(*k)));
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in &keys {
                assert_ne!(app.i18n.t(key), *key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn every_arrange_mesh_snap_label_has_a_translation() {
        // 對齊提示、辨識種類、吸附標示原本直接用 geom／viewport 的中文 label()；改成翻譯 key 後，兩個語系都要有值
        let mut app = App::new();
        let mut keys: Vec<&str> = geom::align::AlignHandle::all()
            .map(arrange_ctrl::hint_key)
            .collect();
        keys.extend(
            geom::recognize::RebuildKind::ALL
                .iter()
                .map(|k| mesh_ctrl::kind_key(*k)),
        );
        keys.extend([
            "panel.snap.target_vertex",
            "panel.snap.target_mid",
            "panel.snap.target_edge",
            "panel.snap.sketch_end",
            "panel.snap.sketch_mid",
            "panel.snap.sketch_center",
            "panel.snap.sketch_edge",
            "panel.snap.sketch_grid",
        ]);
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for key in &keys {
                assert_ne!(app.i18n.t(key), *key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn every_geom_param_label_has_a_translation() {
        // geom 的參數標籤是中文；每一個都要對應到翻譯 key，兩個語系都有值
        let mut app = App::new();
        let mut labels: Vec<&str> = Vec::new();
        for k in [
            geom::PrimKind::Box,
            geom::PrimKind::Sphere,
            geom::PrimKind::Cylinder,
            geom::PrimKind::Cone,
            geom::PrimKind::Torus,
            geom::PrimKind::Wedge,
            geom::PrimKind::Prism,
            geom::PrimKind::Pyramid,
            geom::PrimKind::Hemisphere,
            geom::PrimKind::Thread,
        ] {
            labels.extend(k.param_fields().iter().map(|(_, l, _)| *l));
        }
        for k in [
            geom::face_prim::FacePrimKind::Rect,
            geom::face_prim::FacePrimKind::Circle,
            geom::face_prim::FacePrimKind::Ellipse,
            geom::face_prim::FacePrimKind::Polygon,
        ] {
            labels.extend(k.param_fields().iter().map(|(_, l, _)| *l));
        }
        for lang in ["zh-TW", "en"] {
            app.i18n.set_lang(lang);
            for zh in &labels {
                let key = panels::param_label_key(zh)
                    .unwrap_or_else(|| panic!("沒有對應的翻譯 key：{zh}"));
                assert_ne!(app.i18n.t(key), key, "{lang} 缺少 {key}");
            }
        }
    }

    #[test]
    fn tr_defaults_to_zh_tw_then_follows_switch() {
        let mut app = App::new();
        assert_eq!(app.i18n.current_lang(), DEFAULT_LANG);
        assert_eq!(app.tr("menu.file.new"), "開新檔案");
        app.i18n.set_lang("en");
        assert_eq!(app.tr("menu.file.new"), "New Document");
    }

    #[test]
    fn tr_missing_key_returns_key() {
        let app = App::new();
        assert_eq!(app.tr("no.such.key"), "no.such.key");
    }

    #[test]
    fn tr_args_fills_placeholders() {
        let app = App::new();
        assert_eq!(app.tr_args("msg.count", &[("count", "3")]), "共 3 個物件");
    }

    #[test]
    fn unknown_saved_lang_keeps_default() {
        let mut app = App::new();
        app.i18n.set_lang("xx-YY");
        assert_eq!(app.i18n.current_lang(), DEFAULT_LANG);
    }

    #[test]
    fn parse_setting_reads_only_named_line() {
        assert_eq!(parse_setting("lang=en\n", "lang").as_deref(), Some("en"));
        assert_eq!(
            parse_setting("  lang = zh-TW  \r\n", "lang").as_deref(),
            Some("zh-TW")
        );
        assert_eq!(
            parse_setting("unit=in\nlang=en\n", "lang").as_deref(),
            Some("en")
        );
        assert_eq!(
            parse_setting("unit=in\nlang=en\n", "unit").as_deref(),
            Some("in")
        );
        assert_eq!(parse_setting("other=1\n", "lang"), None);
        assert_eq!(parse_setting("lang=\n", "lang"), None);
        assert_eq!(parse_setting("", "lang"), None);
    }

    #[test]
    fn upsert_setting_keeps_other_keys() {
        // 切語言不可洗掉單位、切單位不可洗掉語言
        let s = upsert_setting("lang=en\nunit=in\n", "lang", "zh-TW");
        assert_eq!(parse_setting(&s, "lang").as_deref(), Some("zh-TW"));
        assert_eq!(parse_setting(&s, "unit").as_deref(), Some("in"));
        let s = upsert_setting(&s, "unit", "cm");
        assert_eq!(parse_setting(&s, "lang").as_deref(), Some("zh-TW"));
        assert_eq!(parse_setting(&s, "unit").as_deref(), Some("cm"));
        let s = upsert_setting("", "unit", "m");
        assert_eq!(s, "unit=m\n");
    }
}
