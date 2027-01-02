//! V16 樣式的介面外框：上方分類工具列（停留展開子工具）、右側視角控制列、右下角吸附欄位、彈出選單與截圖。
//! 版面、名稱與圖示對齊 V16 `chrome.ts`；尚未移植的工具以停用狀態保留位置。

// 邊界：catalog 定義工具清單、toolbar/menus 畫入口、actions 執行、screenshot 管擷取；
// Act 是入口與執行之間的唯一介面，新增工具先加 Act 再接兩邊。
// 型別歸位（解耦第一批）：Act 在 actions、Tool/Category 在 catalog、
// Menu/PALETTE 在 menus、截圖型別在 screenshot、ChromeState 在 state；
// 本檔只留宣告、重新匯出與版面常數，對外路徑不變。
// context 模式（解耦 chrome 批）：toolbar/menus/screenshot/catalog
// 只碰 ChromeState＋ChromeCore 唯讀快照，改文件/Act/顯示設定走
// ChromeExit 出口由 app/chrome_ui adapter 依原順序執行；
// actions::run_act 是跨領域分派，仍 impl App 當協調者，
// Act 仍是入口與執行之間的唯一介面。
mod actions;
mod arch_items;
mod arch_toolbar;
mod catalog;
mod catalog_build;
mod menubar;
mod menus;
mod screenshot;
mod state;
mod toolbar;

pub(crate) use actions::Act;
pub(crate) use catalog::{face_key, prim_key};
pub(crate) use menus::Menu;
pub(crate) use screenshot::{encode_png_bytes, shot_size_valid};
pub use state::ChromeState;
pub(crate) use state::{floating_frame, group_separator};
use screenshot::{ShotDialog, SHOT_MAX, SHOT_MIN};

pub const TOOLBAR_HEIGHT: f32 = 62.0;

/// 右側視角列距離畫面頂端的距離（與視角方塊區隔）。
pub(crate) const NAVBAR_TOP_OFFSET: f32 = 132.0;
/// 右下吸附欄位預留的高度（含外框與邊距），視角列不得延伸進此區。
const SNAP_FIELDS_RESERVE: f32 = 60.0;
/// 視窗極矮時視角列的最小可視高度（仍可捲動取得全部按鈕）。
const NAVBAR_MIN_HEIGHT: f32 = 60.0;

use doc::Doc;
use geom::LengthUnit;
use i18n::I18n;
use session::Command;
use viewport::gizmo::GizmoMode;
use viewport::{Camera, DisplayMode, RenderBackground, RenderEnvironment};

use crate::input::{KeyAction, shortcut_label, with_shortcut};
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::panels::PlaceKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use crate::{PickFilter, UiProfile};

/// chrome UI 的唯讀 core：文件、選取、語系、鏡頭與各領域的
/// 啟用/可用狀態快照。adapter 每段 UI 前組好，chrome 模組
/// 不直接碰 App 其他欄位；狀態 distilled 成值，不外借領域狀態。
pub(crate) struct ChromeCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    pub(crate) selection: &'a [String],
    pub(crate) camera: &'a Camera,
    pub(crate) available_langs: Vec<String>,
    pub(crate) profile: UiProfile,
    pub(crate) ai_open: bool,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
    pub(crate) clipboard_empty: bool,
    pub(crate) part_editing: bool,
    pub(crate) shared_hole_editing: bool,
    pub(crate) gizmo_enabled: bool,
    pub(crate) gizmo_mode: GizmoMode,
    pub(crate) arrange_align: bool,
    pub(crate) arrange_resize: bool,
    pub(crate) arrange_mesh: bool,
    pub(crate) arrange_snap: bool,
    pub(crate) arrange_nurbs: Option<NurbsKind>,
    pub(crate) arrange_pattern: Option<PatKind>,
    pub(crate) arrange_measure: Option<MeasureMode>,
    pub(crate) placing: Option<PlaceKind>,
    pub(crate) sketch_tool: Option<SketchTool>,
    pub(crate) sketch_active: bool,
    pub(crate) feature_active: bool,
    pub(crate) feat_extrude: bool,
    pub(crate) feat_revolve: bool,
    pub(crate) feat_face_extrude: bool,
    pub(crate) feat_edge_tweak: bool,
    pub(crate) feat_fillet: bool,
    pub(crate) feat_chamfer: bool,
    pub(crate) feat_shell: bool,
    pub(crate) feat_text: bool,
    pub(crate) analysis_section_open: bool,
    pub(crate) analysis_deviation_open: bool,
    pub(crate) sheet_open: bool,
    /// 等待點選目標的工具。
    pub(crate) armed: Option<crate::input::Armed>,
    /// 對齊、貼齊、陣列、測量等安排工具開著。
    pub(crate) arrange_open: bool,
    /// 建築CAD模式的右側托盤是否展開。
    pub(crate) tray_open: bool,
    pub(crate) mat_picker_open: bool,
    pub(crate) components_open: bool,
    pub(crate) parts_open: bool,
    pub(crate) shared_open: bool,
    pub(crate) holes_open: bool,
    pub(crate) show_exploded: bool,
    pub(crate) anim_mode: bool,
    /// 互動節點面板是否開著。
    pub(crate) interact_open: bool,
    /// 正在選路徑或面
    pub(crate) interact_track: bool,
    /// 積木編輯器是否開著。
    pub(crate) interact_blocks: bool,
    /// 鏡頭面板是否開著。
    pub(crate) interact_camera: bool,
    /// 場景分頁列是否顯示。
    pub(crate) interact_scenes: bool,
    pub(crate) interact_places: bool,
    pub(crate) interact_guide: bool,
    pub(crate) interact_figures: bool,
    /// 動畫模式鎖住建模：不能用的工具灰顯。
    pub(crate) anim_locked: bool,
    pub(crate) display_mode: DisplayMode,
    pub(crate) render_exposure: f32,
    pub(crate) render_env: RenderEnvironment,
    pub(crate) render_ssao: bool,
    pub(crate) show_grid: bool,
    pub(crate) pick_filter: PickFilter,
    pub(crate) snap_enabled: bool,
    pub(crate) snap_geom: bool,
    pub(crate) unit: LengthUnit,
}

/// chrome UI 的出口：改文件、狀態列、Act 分派與顯示/吸附設定
/// 都排隊，adapter 在段落接縫依原順序執行，Undo 粒度不變。
pub(crate) enum ChromeExit {
    Exec(Command),
    SetOk(String),
    SetErr(String),
    /// 工具列/選單點到的動作，交回 App 的 run_act 分派。
    RunAct { act: Act, anchor: egui::Rect },
    StartUpdateCheck,
    FitAll { now: f64 },
    ToggleGrid,
    ToggleSnapEnabled,
    SetSnapGrid(f64),
    SetSnapAngle(f64),
    SetDisplayMode(DisplayMode),
    SetExposure(f32),
    SetRenderEnv(RenderEnvironment),
    SetRenderBg(RenderBackground),
    SetSsao(bool),
    SetPickFilter(PickFilter),
    ToggleGeomSnap,
    SetLanguage(String),
    SetProfile(UiProfile),
    ReloadLangs,
    ToggleTray,
    /// 打開動畫區並捲到爆炸圖。
    OpenExplode,
}

/// chrome UI context：只碰自己的 ChromeState、唯讀 core 與出口佇列。
/// actions::run_act 是跨領域分派，仍留 impl App 當協調者。
pub(crate) struct ChromeCtx<'a> {
    pub(crate) state: &'a mut ChromeState,
    pub(crate) core: ChromeCore<'a>,
    pub(crate) exits: &'a mut Vec<ChromeExit>,
}

impl<'a> ChromeCtx<'a> {
    pub(crate) fn doc(&self) -> &'a Doc {
        self.core.doc
    }

    pub(crate) fn selection(&self) -> &'a [String] {
        self.core.selection
    }

    pub(crate) fn i18n(&self) -> &'a I18n {
        self.core.i18n
    }

    pub(crate) fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }

    pub(crate) fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }

    /// 說明文字補上目前模式的快速鍵。
    pub(crate) fn tip(&self, key: &str, act: Act) -> String {
        with_shortcut(self.core.profile, act, self.core.i18n.t(key), self.core.i18n)
    }

    pub(crate) fn fit_tip(&self) -> String {
        let name = self.tr("tool.fit.tip");
        match shortcut_label(self.core.profile, KeyAction::FitAll, self.core.i18n) {
            Some(key) => self.tr_args("tool.key.with_shortcut", &[("tip", name), ("key", &key)]),
            None => name.to_owned(),
        }
    }

    pub(crate) fn lang(&self) -> &'a str {
        self.core.i18n.current_lang()
    }

    pub(crate) fn queue_exec(&mut self, cmd: Command) {
        self.exits.push(ChromeExit::Exec(cmd));
    }

    pub(crate) fn queue_set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(ChromeExit::SetOk(msg.into()));
    }

    pub(crate) fn queue_set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(ChromeExit::SetErr(msg.into()));
    }
}
