//! V16 樣式的介面外框：上方分類工具列（停留展開子工具）、右側視角控制列、右下角吸附欄位、彈出選單與截圖。
//! 版面、名稱與圖示對齊 V16 `chrome.ts`；尚未移植的工具以停用狀態保留位置。

// 邊界：catalog 定義工具清單、toolbar/menus 畫入口、actions 執行、screenshot 管擷取；
// Act 是入口與執行之間的唯一介面，新增工具先加 Act 再接兩邊。
// 註：本檔業務型別（Act/Tool/Category/截圖型別）歸位排在解耦階段，現在不搬。
mod actions;
mod catalog;
mod menus;
mod screenshot;
mod toolbar;

pub(crate) use screenshot::encode_png_bytes;

use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use egui::{Color32, Context, CornerRadius, Frame, Margin, Pos2, Rect, Stroke, Ui, pos2, vec2};
use geom::face_prim::FacePrimKind;
use geom::{BoolOp, PrimKind};
use ui_kit::icons::Icons;
use viewport_egui::{CaptureRequest, CaptureSink, NavMode};

pub const TOOLBAR_HEIGHT: f32 = 62.0;

/// 右側視角列距離畫面頂端的距離（與視角方塊區隔）。
pub(crate) const NAVBAR_TOP_OFFSET: f32 = 132.0;
/// 右下吸附欄位預留的高度（含外框與邊距），視角列不得延伸進此區。
const SNAP_FIELDS_RESERVE: f32 = 60.0;
/// 視窗極矮時視角列的最小可視高度（仍可捲動取得全部按鈕）。
const NAVBAR_MIN_HEIGHT: f32 = 60.0;

const PALETTE: [&str; 15] = [
    "#8aa4c2", "#d9534f", "#f0ad4e", "#f7e463", "#5cb85c", "#3fb6b2", "#428bca", "#8e6bc4",
    "#e57fb1", "#7f8c8d", "#ffffff", "#4a4a4a", "#b5835a", "#c0d860", "#2c3e50",
];

#[derive(Clone, Copy, PartialEq)]
// 所有工具列/選單/情境列動作的總表：入口只產生 Act，
// 執行集中在 actions::run_act，快捷鍵與按鈕共用同一條路。
pub(crate) enum Act {
    MeshToSolid,
    /// 自由曲面（放樣、旋轉、掃掠）
    Nurbs(NurbsKind),
    Copy,
    Paste,
    Duplicate,
    Pattern(PatKind),
    Measure(MeasureMode),
    Undo,
    Redo,
    NewDoc,
    Open,
    Save,
    SaveAs,
    /// 統一「匯入…」（0.30.6）：格式在選檔對話框下拉選，依副檔名分流
    Import,
    /// 統一「匯出…」（0.30.6）：格式在存檔對話框下拉選，依副檔名分流
    Export,
    /// 快捷鍵 Ctrl/Cmd+E 直接匯出 STL（舊入口保留）
    ExportStl,
    ToggleGizmo,
    ScaleGizmo,
    SmartScale,
    Face(FacePrimKind),
    Prim(PrimKind),
    Sketch(SketchTool),
    Extrude,
    Revolve,
    PushPull,
    EdgeTweak,
    Fillet,
    Chamfer,
    Shell,
    MeshModeling,
    SectionQuery,
    ContactCheck,
    Align,
    Snap,
    Group,
    Ungroup,
    Boolean(BoolOp),
    Text,
    Delete,
    Hide,
    ShowAll,
    Material,
    ColorMenu,
    /// 物件樹下拉四功能：各自開關自己的視窗
    PartsLibrary,
    SharedHoles,
    ThreadHoles,
    Exploded,
    /// 開啟物件樹與屬性（與爆炸圖同一視窗下半，入口名稱對齊任務）
    ObjectTree,
    /// 情境列「匯出 3MF」直接入口（0.29.0 取代 3D 列印，舊入口保留）
    Export3mf,
    SelectAll,
    Help,
    /// 內建 AI 面板（0.28.0）
    AiPanel,
    /// 動畫分頁（0.32.0）：錄製、播放、編輯動畫段落
    Animation,
}

impl Act {
    /// 這個動作做完後物件樹兩側面板是否照舊留著。
    /// 物件樹自己的四個入口、說明、復原重做、複製貼上、刪除隱藏、檔案存取這類「不是切換工具」的動作留著；
    /// 其餘是開始某個建模或編輯功能，就收起面板。
    pub(crate) fn keeps_dock(&self) -> bool {
        matches!(
            self,
            Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Help
                | Act::Undo
                | Act::Redo
                | Act::Copy
                | Act::Paste
                | Act::Duplicate
                | Act::Delete
                | Act::Hide
                | Act::ShowAll
                | Act::SelectAll
                | Act::Material
                | Act::ColorMenu
                | Act::NewDoc
                | Act::Open
                | Act::Save
                | Act::SaveAs
                | Act::Import
                | Act::Export
                | Act::ExportStl
                | Act::Export3mf
                | Act::AiPanel
        )
    }
}

#[derive(Clone)]
struct Tool {
    icon: &'static str,
    label: &'static str,
    tip: &'static str,
    act: Act,
    enabled: bool,
    active: bool,
    sep_before: bool,
}

fn tool(icon: &'static str, label: &'static str, tip: &'static str, act: Act) -> Tool {
    Tool {
        icon,
        label,
        tip,
        act,
        enabled: true,
        active: false,
        sep_before: false,
    }
}

impl Tool {
    fn when(mut self, ok: bool) -> Self {
        self.enabled &= ok;
        self
    }
    fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
    fn sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
}

struct Category {
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    tip: &'static str,
    tools: Vec<Tool>,
}

/// 基本形體的工具列文字 key。名稱原本取自 `PrimKind::display_name`（geom 內寫死中文），這裡改由翻譯檔提供。
pub(crate) fn prim_key(k: PrimKind) -> &'static str {
    match k {
        PrimKind::Box => "tool.prim_box.label",
        PrimKind::Sphere => "tool.prim_sphere.label",
        PrimKind::Cylinder => "tool.prim_cylinder.label",
        PrimKind::Cone => "tool.prim_cone.label",
        PrimKind::Torus => "tool.prim_torus.label",
        PrimKind::Wedge => "tool.prim_wedge.label",
        PrimKind::Prism => "tool.prim_prism.label",
        PrimKind::Pyramid => "tool.prim_pyramid.label",
        PrimKind::Hemisphere => "tool.prim_hemisphere.label",
        PrimKind::Thread => "tool.prim_thread.label",
    }
}

/// 基本平面的工具列文字 key（同上，名稱原本取自 `FacePrimKind::display_name`）。
pub(crate) fn face_key(k: FacePrimKind) -> &'static str {
    match k {
        FacePrimKind::Rect => "tool.face_rect.label",
        FacePrimKind::Circle => "tool.face_circle.label",
        FacePrimKind::Ellipse => "tool.face_ellipse.label",
        FacePrimKind::Polygon => "tool.face_polygon.label",
    }
}

/// 語系選單的顯示名稱。語言的自稱不隨介面語系翻譯；外部新增的語系直接顯示代碼。
fn lang_label(code: &str) -> &str {
    match code {
        "zh-TW" => "繁體中文",
        "en" => "English",
        other => other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Menu {
    File,
    Display,
    Visibility,
    Color,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Shot {
    #[default]
    Idle,
    /// 已確認解析度，等離屏擷取讀回（期間隱藏浮動控制項）。
    Waiting,
}

/// 截圖解析度對話框狀態（0.30.6）。
struct ShotDialog {
    width: u32,
    height: u32,
    /// 開對話框時的目前顯示解析度（實體像素），預設值與比例基準。
    current: (u32, u32),
    keep_aspect: bool,
    /// true = 單張圖 CPU 路徑追蹤擬真渲染（0.36.0）；false = GPU 截圖。
    cpu: bool,
    spp: u32,
}

/// 單張 CPU 擬真渲染背景工作（桌面；WASM 同步算完直接下載）。
struct StillJob {
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
    path: std::path::PathBuf,
}

const SHOT_MIN: u32 = 16;
const SHOT_MAX: u32 = 8192;
/// 總像素上限（32MP，含 7680×4320）：MSAA 離屏目標記憶體考量，
/// 實際還受 GPU max_texture_dimension_2d 限制（擷取時再檢查）。
const SHOT_MAX_PIXELS: u64 = 33_554_432;

pub(crate) fn shot_size_valid(width: u32, height: u32) -> bool {
    (SHOT_MIN..=SHOT_MAX).contains(&width)
        && (SHOT_MIN..=SHOT_MAX).contains(&height)
        && u64::from(width) * u64::from(height) <= SHOT_MAX_PIXELS
}

#[derive(Default)]
// 外框暫態集中一處（選單開合、截圖請求、圖示快取），
// 不進文件、不進 Undo，關掉重開不保留。
pub struct ChromeState {
    icons: Option<Icons>,
    /// 目前展開的分類與它的按鈕矩形。
    flyout: Option<(&'static str, Rect)>,
    flyout_rect: Option<Rect>,
    flyout_close_at: Option<f64>,
    /// 以點按釘住的子選單：釘住時不因 hover 移出而收起（觸控點一下停住）。
    flyout_pinned: bool,
    /// 點按收起後，在指標離開該分類按鈕前不再因 hover 重新展開。
    flyout_hover_blocked: Option<(&'static str, Rect)>,
    menu: Option<(Menu, Pos2, bool)>,
    pub nav: Option<NavMode>,
    pub(crate) help_open: bool,
    shot: Shot,
    shot_dialog: Option<ShotDialog>,
    /// 待下一幀視口 callback 消費的離屏擷取請求。
    shot_request: Option<CaptureRequest>,
    shot_sink: Option<CaptureSink>,
    shot_wait_frames: u32,
    still_job: Option<StillJob>,
}

impl ChromeState {
    pub(crate) fn icons(&mut self, ctx: &Context) -> Icons {
        self.icons.get_or_insert_with(|| Icons::load(ctx)).clone()
    }

    pub fn capturing(&self) -> bool {
        self.shot != Shot::Idle
    }

    /// 取走待擷取請求（視口參數組裝時呼叫，消費一次）。
    pub(crate) fn shot_dialog_open(&self) -> bool {
        self.shot_dialog.is_some()
    }

    pub(crate) fn take_shot_request(&mut self) -> Option<CaptureRequest> {
        self.shot_request.take()
    }

    /// 連續圖輸出：送出一格的擷取請求，下一次組視口參數時取走。
    pub(crate) fn request_capture(&mut self, req: CaptureRequest) {
        self.shot_request = Some(req);
    }
}

pub(crate) fn floating_frame() -> Frame {
    Frame::NONE
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, Color32::from_rgb(159, 176, 195)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(4))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(45),
        })
}

fn vertical_gradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

pub(crate) fn group_separator(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, height), egui::Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
        Stroke::new(1.0, Color32::from_rgb(200, 209, 220)),
    );
}
