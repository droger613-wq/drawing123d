//! V16 樣式的介面外框：上方分類工具列（停留展開子工具）、右側視角控制列、右下角吸附欄位、彈出選單與截圖。
//! 版面、名稱與圖示對齊 V16 `chrome.ts`；尚未移植的工具以停用狀態保留位置。

use crate::arrange_ctrl::Arrange;
use crate::feature_ctrl::FeatureKind;
use crate::input::Armed;
use crate::measure_ctrl::MeasureMode;
use crate::nurbs_ctrl::NurbsKind;
use crate::panels::PlaceKind;
use crate::pattern_ctrl::PatKind;
use crate::sketch_ctrl::SketchTool;
use crate::{App, PickFilter};
use egui::{
    Color32, Context, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Stroke, Ui, pos2, vec2,
};
use geom::face_prim::FacePrimKind;
use geom::{BoolOp, PrimKind};
use session::Command;
use std::sync::{Arc, Mutex};
use ui_kit::icons::{Icons, Tile, icon_button, menu_row, tool_tile};
use ui_kit::{num_field_length, num_field_unit};
use viewport::gizmo::GizmoMode;
use viewport::{DisplayMode, RenderBackground, RenderEnvironment};
use viewport_egui::{CaptureRequest, CaptureSink, CapturedImage, NavMode};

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
        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 245))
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

impl App {
    fn categories(&self) -> Vec<Category> {
        let sel = self.session.selection.len();
        let can_ungroup = sel == 1
            && matches!(
                self.session.doc.get(&self.session.selection[0]),
                Some(doc::SceneNode::Group(_))
            );
        let has_hidden = self.session.doc.nodes.iter().any(|n| n.hidden());
        let kind = self.feature_session.as_ref().map(|f| &f.kind);
        let measure_is = |m| matches!(&self.arrange, Some(Arrange::Measure(t)) if t.mode == m);
        let pattern_is = |k| matches!(&self.arrange, Some(Arrange::Pattern(t)) if t.kind == k);
        let nurbs_is =
            |k: NurbsKind| matches!(&self.arrange, Some(Arrange::Nurbs(t)) if t.kind == k);
        let sk = self.sketch_session.as_ref().map(|s| s.tool);
        let gz = |m: GizmoMode| self.gizmo.enabled && self.gizmo.mode == m;
        let skt = |icon, label, tip, t: SketchTool| {
            tool(icon, label, tip, Act::Sketch(t)).active(sk == Some(t))
        };
        let placing = self.panels.place.as_ref().map(|p| p.kind);
        let prim = |icon, k: PrimKind| {
            tool(icon, prim_key(k), "tool.prim.tip", Act::Prim(k))
                .active(placing == Some(PlaceKind::Prim(k)))
        };
        let face = |icon, k: FacePrimKind| {
            tool(icon, face_key(k), "tool.face.tip", Act::Face(k))
                .active(placing == Some(PlaceKind::Face(k)))
        };

        vec![
            Category {
                id: "transform",
                icon: "transform",
                label: "tool.cat.transform.label",
                tip: "tool.cat.transform.tip",
                tools: vec![
                    tool("move", "tool.move.label", "tool.move.tip", Act::ToggleGizmo)
                        .active(self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale),
                    tool("align", "tool.align.label", "tool.align.tip", Act::Align)
                        .active(matches!(self.arrange, Some(Arrange::Align { .. })))
                        .when(sel >= 2),
                    tool(
                        "smartscale",
                        "tool.smartscale.label",
                        "tool.smartscale.tip",
                        Act::SmartScale,
                    )
                    .active(matches!(self.arrange, Some(Arrange::Resize(_))))
                    .when(sel == 1),
                    tool(
                        "scale",
                        "tool.scale.label",
                        "tool.scale.tip",
                        Act::ScaleGizmo,
                    )
                    .active(gz(GizmoMode::Scale)),
                ],
            },
            Category {
                id: "prim",
                icon: "box",
                label: "tool.cat.prim.label",
                tip: "tool.cat.prim.tip",
                tools: vec![
                    prim("box", PrimKind::Box),
                    prim("sphere", PrimKind::Sphere),
                    prim("cylinder", PrimKind::Cylinder),
                    prim("cone", PrimKind::Cone),
                    prim("torus", PrimKind::Torus),
                    prim("wedge", PrimKind::Wedge),
                    prim("prism", PrimKind::Prism),
                    prim("pyramid", PrimKind::Pyramid),
                    prim("hemisphere", PrimKind::Hemisphere),
                    prim("thread", PrimKind::Thread),
                    face("face-rect", FacePrimKind::Rect).sep(),
                    face("face-circle", FacePrimKind::Circle),
                    face("face-ellipse", FacePrimKind::Ellipse),
                    face("face-polygon", FacePrimKind::Polygon),
                ],
            },
            Category {
                id: "sketch",
                icon: "cat-sketch",
                label: "tool.cat.sketch.label",
                tip: "tool.cat.sketch.tip",
                tools: vec![
                    skt(
                        "sk-rect",
                        "tool.sk_rect.label",
                        "tool.sk_rect.tip",
                        SketchTool::Rect,
                    ),
                    skt(
                        "sk-circle",
                        "tool.sk_circle.label",
                        "tool.sk_circle.tip",
                        SketchTool::Circle,
                    ),
                    skt(
                        "sk-ellipse",
                        "tool.sk_ellipse.label",
                        "tool.sk_ellipse.tip",
                        SketchTool::Ellipse,
                    ),
                    skt(
                        "sk-polygon",
                        "tool.sk_polygon.label",
                        "tool.sk_polygon.tip",
                        SketchTool::Polygon,
                    ),
                    skt(
                        "sk-polyline",
                        "tool.sk_polyline.label",
                        "tool.sk_polyline.tip",
                        SketchTool::Polyline,
                    )
                    .sep(),
                    skt(
                        "sk-spline",
                        "tool.sk_spline.label",
                        "tool.sk_spline.tip",
                        SketchTool::Spline,
                    ),
                    skt(
                        "sk-arcc",
                        "tool.sk_arcc.label",
                        "tool.sk_arcc.tip",
                        SketchTool::ArcCenter,
                    ),
                    skt(
                        "sk-arc3",
                        "tool.sk_arc3.label",
                        "tool.sk_arc3.label",
                        SketchTool::Arc3,
                    ),
                    skt(
                        "sk-sfillet",
                        "tool.sk_fillet.label",
                        "tool.sk_fillet.label",
                        SketchTool::Fillet,
                    )
                    .sep(),
                    skt(
                        "sk-trim",
                        "tool.sk_trim.label",
                        "tool.sk_trim.tip",
                        SketchTool::Trim,
                    ),
                    skt(
                        "sk-extend",
                        "tool.sk_extend.label",
                        "tool.sk_extend.tip",
                        SketchTool::Extend,
                    ),
                    skt(
                        "sk-offset",
                        "tool.sk_offset.label",
                        "tool.sk_offset.tip",
                        SketchTool::Offset,
                    ),
                    skt(
                        "sk-project",
                        "tool.sk_project.label",
                        "tool.sk_project.tip",
                        SketchTool::Project,
                    ),
                ],
            },
            Category {
                id: "construct",
                icon: "cat-construct",
                label: "tool.cat.construct.label",
                tip: "tool.cat.construct.tip",
                tools: vec![
                    tool(
                        "extrude",
                        "tool.extrude.label",
                        "tool.extrude.tip",
                        Act::Extrude,
                    )
                    .active(matches!(kind, Some(FeatureKind::ExtrudeSketch { .. }))),
                    tool(
                        "revolve",
                        "tool.revolve.label",
                        "tool.revolve.tip",
                        Act::Revolve,
                    )
                    .active(matches!(kind, Some(FeatureKind::RevolveSketch { .. })))
                    .sep(),
                    tool(
                        "extrude",
                        "tool.nurbs_loft.label",
                        "tool.nurbs_loft.tip",
                        Act::Nurbs(NurbsKind::Loft),
                    )
                    .active(nurbs_is(NurbsKind::Loft)),
                    tool(
                        "revolve",
                        "tool.nurbs_revolve.label",
                        "tool.nurbs_revolve.tip",
                        Act::Nurbs(NurbsKind::Revolve),
                    )
                    .active(nurbs_is(NurbsKind::Revolve)),
                    tool(
                        "pat-path",
                        "tool.nurbs_sweep.label",
                        "tool.nurbs_sweep.tip",
                        Act::Nurbs(NurbsKind::Sweep),
                    )
                    .active(nurbs_is(NurbsKind::Sweep)),
                ],
            },
            Category {
                id: "modify",
                icon: "cat-modify",
                label: "tool.cat.modify.label",
                tip: "tool.cat.modify.tip",
                tools: vec![
                    tool(
                        "pushpull",
                        "tool.pushpull.label",
                        "tool.pushpull.tip",
                        Act::PushPull,
                    )
                    .active(matches!(kind, Some(FeatureKind::FaceExtrude { .. }))),
                    tool(
                        "edgetweak",
                        "tool.edgetweak.label",
                        "tool.edgetweak.tip",
                        Act::EdgeTweak,
                    )
                    .active(matches!(kind, Some(FeatureKind::EdgeTweak { .. }))),
                    tool(
                        "fillet",
                        "tool.fillet.label",
                        "tool.fillet.tip",
                        Act::Fillet,
                    )
                    .active(matches!(kind, Some(FeatureKind::Fillet { .. })))
                    .sep(),
                    tool(
                        "chamfer",
                        "tool.chamfer.label",
                        "tool.chamfer.tip",
                        Act::Chamfer,
                    )
                    .active(matches!(kind, Some(FeatureKind::Chamfer { .. }))),
                    tool(
                        "import",
                        "tool.import.label",
                        "tool.import.tip",
                        Act::MeshToSolid,
                    )
                    .active(matches!(self.arrange, Some(Arrange::Mesh(_)))),
                    tool(
                        "edgetweak",
                        "tool.nurbs_edit.label",
                        "tool.nurbs_edit.tip",
                        Act::Nurbs(NurbsKind::Edit),
                    )
                    .active(nurbs_is(NurbsKind::Edit))
                    .when(sel == 1),
                    tool("shell", "tool.shell.label", "tool.shell.tip", Act::Shell)
                        .active(matches!(kind, Some(FeatureKind::Shell { .. }))),
                    tool(
                        "mesh",
                        "tool.mesh_modeling.label",
                        "tool.mesh_modeling.tip",
                        Act::MeshModeling,
                    )
                    .sep(),
                    tool(
                        "section",
                        "tool.section.label",
                        "tool.section.tip",
                        Act::SectionQuery,
                    )
                    .active(self.analysis.section_open),
                ],
            },
            Category {
                id: "pattern",
                icon: "cat-pattern",
                label: "tool.cat.pattern.label",
                tip: "tool.cat.pattern.tip",
                tools: vec![
                    tool(
                        "pat-rect",
                        "tool.pat_rect.label",
                        "tool.pat_rect.tip",
                        Act::Pattern(PatKind::Rect),
                    )
                    .active(pattern_is(PatKind::Rect)),
                    tool(
                        "pat-circ",
                        "tool.pat_circ.label",
                        "tool.pat_circ.tip",
                        Act::Pattern(PatKind::Circ),
                    )
                    .active(pattern_is(PatKind::Circ)),
                    tool(
                        "pat-path",
                        "tool.pat_path.label",
                        "tool.pat_path.tip",
                        Act::Pattern(PatKind::Path),
                    )
                    .active(pattern_is(PatKind::Path)),
                    tool(
                        "pat-mirror",
                        "tool.mirror.label",
                        "tool.mirror.tip",
                        Act::Pattern(PatKind::Mirror),
                    )
                    .active(pattern_is(PatKind::Mirror)),
                ],
            },
            Category {
                id: "group",
                icon: "group",
                label: "tool.group.label",
                tip: "tool.cat.group.tip",
                tools: vec![
                    tool("group", "tool.group.label", "tool.group.tip", Act::Group).when(sel >= 2),
                    tool(
                        "ungroup",
                        "tool.ungroup.label",
                        "tool.ungroup.tip",
                        Act::Ungroup,
                    )
                    .when(can_ungroup),
                ],
            },
            Category {
                id: "combine",
                icon: "combine",
                label: "tool.cat.combine.label",
                tip: "tool.cat.combine.tip",
                tools: vec![
                    tool(
                        "union",
                        "tool.union.label",
                        "tool.union.tip",
                        Act::Boolean(BoolOp::Union),
                    )
                    .when(sel >= 2),
                    tool(
                        "cut",
                        "tool.cut.label",
                        "tool.cut.tip",
                        Act::Boolean(BoolOp::Cut),
                    )
                    .when(sel >= 2),
                    tool(
                        "common",
                        "tool.common.label",
                        "tool.common.tip",
                        Act::Boolean(BoolOp::Common),
                    )
                    .when(sel >= 2),
                ],
            },
            Category {
                id: "text",
                icon: "text",
                label: "tool.text.label",
                tip: "tool.text.tip",
                tools: vec![
                    tool("text", "tool.text.label", "tool.text.tip", Act::Text).active(
                        matches!(kind, Some(FeatureKind::TextExtrude { .. }))
                            || self.input.armed == Some(Armed::Text),
                    ),
                ],
            },
            Category {
                id: "measure",
                icon: "measure",
                label: "tool.cat.measure.label",
                tip: "tool.cat.measure.tip",
                tools: vec![
                    tool(
                        "measure",
                        "tool.measure.label",
                        "tool.measure.tip",
                        Act::Measure(MeasureMode::Measure),
                    )
                    .active(measure_is(MeasureMode::Measure)),
                    tool(
                        "measure",
                        "tool.dim.label",
                        "tool.dim.tip",
                        Act::Measure(MeasureMode::Dim),
                    )
                    .active(measure_is(MeasureMode::Dim)),
                    tool(
                        "measure",
                        "tool.radius.label",
                        "tool.radius.tip",
                        Act::Measure(MeasureMode::Radius),
                    )
                    .active(measure_is(MeasureMode::Radius)),
                    tool(
                        "measure",
                        "tool.angle.label",
                        "tool.angle.tip",
                        Act::Measure(MeasureMode::Angle),
                    )
                    .active(measure_is(MeasureMode::Angle)),
                    tool(
                        "annotate",
                        "tool.note.label",
                        "tool.note.tip",
                        Act::Measure(MeasureMode::Note),
                    )
                    .active(measure_is(MeasureMode::Note)),
                    tool(
                        "measure",
                        "tool.contact.label",
                        "tool.contact.tip",
                        Act::ContactCheck,
                    ),
                ],
            },
            Category {
                id: "snap",
                icon: "snap",
                label: "tool.snap.label",
                tip: "tool.cat.snap.tip",
                tools: vec![
                    tool("snap", "tool.snap.label", "tool.snap.tip", Act::Snap)
                        .active(matches!(self.arrange, Some(Arrange::Snap { .. }))),
                ],
            },
            Category {
                id: "edit",
                icon: "edit",
                label: "tool.cat.edit.label",
                tip: "tool.cat.edit.tip",
                tools: vec![
                    tool("copy", "tool.copy.label", "tool.copy.tip", Act::Copy).when(sel > 0),
                    tool("paste", "tool.paste.label", "tool.paste.tip", Act::Paste)
                        .when(!self.session.clipboard.is_empty()),
                    tool(
                        "copy",
                        "tool.duplicate.label",
                        "tool.duplicate.tip",
                        Act::Duplicate,
                    )
                    .when(
                        sel > 0 && self.sketch_session.is_none() && self.feature_session.is_none(),
                    ),
                    tool(
                        "select",
                        "tool.select_all.label",
                        "tool.select_all.tip",
                        Act::SelectAll,
                    )
                    .when(self.sketch_session.is_none() && self.feature_session.is_none()),
                    tool(
                        "delete",
                        "tool.delete.label",
                        "tool.delete.tip",
                        Act::Delete,
                    )
                    .when(sel > 0),
                    tool("hide", "tool.hide.label", "tool.hide.tip", Act::Hide).when(sel > 0),
                    tool(
                        "show",
                        "menu.visibility.show_all",
                        "tool.show.tip",
                        Act::ShowAll,
                    )
                    .when(has_hidden),
                    tool(
                        "material",
                        "tool.material.label",
                        "tool.material.tip",
                        Act::Material,
                    )
                    .active(self.mat_picker.open),
                    tool(
                        "color",
                        "tool.color.label",
                        "tool.color.tip",
                        Act::ColorMenu,
                    )
                    .when(sel > 0),
                ],
            },
            // 物件樹：比照基本形體的下拉分類，四個功能各自獨立視窗
            // （零件庫／共用孔／螺紋孔／爆炸圖）。不再有物件樹共用視窗
            // 與其底部三按鈕；節點樹＋屬性併入爆炸圖視窗（見 panels.rs）。
            // 編輯零件期間零件庫停用（原文件收起來了），共用孔／
            // 螺紋孔照常可用（0.23.1，孔存回零件定義）；共用孔草圖
            // 編輯期間前三個都停用。
            Category {
                id: "tree",
                icon: "select",
                label: "tool.select.label",
                tip: "tool.select.tip",
                tools: vec![
                    tool(
                        "box",
                        "tool.parts_library.label",
                        "tool.parts_library.tip",
                        Act::PartsLibrary,
                    )
                    .active(self.parts.open)
                    .when(
                        self.session.part_editing().is_none()
                            && self.session.shared_hole_editing().is_none(),
                    ),
                    tool(
                        "face-circle",
                        "tool.shared_holes.label",
                        "tool.shared_holes.tip",
                        Act::SharedHoles,
                    )
                    .active(self.shared.open)
                    .when(self.session.shared_hole_editing().is_none()),
                    tool(
                        "thread",
                        "tool.thread_holes.label",
                        "tool.thread_holes.tip",
                        Act::ThreadHoles,
                    )
                    .active(self.holes.open)
                    .when(self.session.shared_hole_editing().is_none()),
                    // 0.24.1：第二層不再放「爆炸圖」按鈕，爆炸滑桿仍在物件樹視窗內。
                    tool(
                        "select",
                        "tool.object_tree.label",
                        "tool.object_tree.tip",
                        Act::ObjectTree,
                    )
                    .active(self.show_exploded),
                    tool(
                        "transform",
                        "tool.animation.label",
                        "tool.animation.tip",
                        Act::Animation,
                    )
                    .active(self.anim.open)
                    .when(
                        self.session.part_editing().is_none()
                            && self.session.shared_hole_editing().is_none(),
                    ),
                ],
            },
        ]
    }

    /// 複製（`duplicate` 時接著貼上）。egui 只在系統剪貼簿有文字時才送出貼上事件，因此同時寫入一段標記文字。
    fn copy_objects(&mut self, ctx: &Context, duplicate: bool) {
        let ids = self.session.selection.clone();
        if ids.is_empty() {
            let msg = self.tr("err.copy.no_selection").to_owned();
            self.set_err(msg);
            return;
        }
        ctx.copy_text("Drawing123D 物件".to_owned());
        self.exec(if duplicate {
            Command::Duplicate { ids }
        } else {
            Command::Copy { ids }
        });
    }

    pub(crate) fn run_act(&mut self, act: Act, anchor: Rect, ctx: &Context) {
        if self.unsaved_prompt.is_some() {
            return;
        }
        // 零件編輯中原文件收起來了：存檔／開檔／匯入／匯出作用在編輯場景
        // 都會出錯（存到編輯中的單一實體、或把原文件換掉），先擋下。
        // 選單與快捷鍵都走這裡，一處擋全部。
        if (self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some())
            && matches!(
                act,
                Act::NewDoc
                    | Act::Open
                    | Act::Save
                    | Act::SaveAs
                    | Act::Import
                    | Act::Export
                    | Act::ExportStl
                    | Act::Export3mf
            )
        {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        // 錄製動畫中只留擺放與檢視類功能；存檔、建模、匯入匯出都先擋下
        if self.anim.recording()
            && !matches!(
                act,
                Act::Undo
                    | Act::Redo
                    | Act::ToggleGizmo
                    | Act::ScaleGizmo
                    | Act::Align
                    | Act::Snap
                    | Act::Help
                    | Act::ObjectTree
                    | Act::Animation
                    | Act::SelectAll
                    | Act::Measure(_)
                    | Act::Copy
            )
        {
            self.set_err(self.tr("err.anim.rec_blocked").to_owned());
            return;
        }
        let now = ctx.input(|i| i.time);
        if !matches!(
            act,
            Act::Prim(_)
                | Act::Face(_)
                | Act::Help
                | Act::AiPanel
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
        ) {
            self.cancel_place();
        }
        if !matches!(
            act,
            Act::Help
                | Act::AiPanel
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Material
                | Act::ColorMenu
        ) {
            self.input.armed = None;
        }
        if !matches!(
            act,
            Act::Help
                | Act::AiPanel
                | Act::PartsLibrary
                | Act::SharedHoles
                | Act::ThreadHoles
                | Act::Exploded
                | Act::ObjectTree
                | Act::Animation
                | Act::Material
                | Act::ColorMenu
                | Act::Undo
                | Act::Redo
                | Act::Align
                | Act::Snap
                | Act::Pattern(_)
                | Act::Measure(_)
                | Act::SmartScale
                | Act::MeshToSolid
                | Act::Nurbs(_)
        ) {
            self.arrange = None;
        }
        // 切到別的功能就收起物件樹兩側面板（工具列「物件樹」不再維持按下）
        if !act.keeps_dock() {
            self.dock_hide();
        }
        match act {
            Act::Measure(mode) => self.toggle_measure(mode),
            Act::Copy => self.copy_objects(ctx, false),
            Act::Duplicate => self.copy_objects(ctx, true),
            Act::Paste => self.exec(Command::Paste),
            Act::Pattern(kind) => self.toggle_pattern(kind),
            Act::Undo => self.exec(Command::Undo),
            Act::Redo => self.exec(Command::Redo),
            Act::NewDoc => {
                self.request_document_action(crate::project_files::DocumentAction::New, ctx)
            }
            Act::Open => {
                self.request_document_action(crate::project_files::DocumentAction::Open, ctx)
            }
            Act::Save | Act::SaveAs => {
                if let Err(err) = self.save_d123(matches!(act, Act::SaveAs)) {
                    self.set_err(err);
                }
            }
            Act::Import => self.import_any(),
            Act::Export => self.export_any(),
            Act::ExportStl => self.export_stl(),
            Act::ToggleGizmo => {
                let was_move = self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale;
                self.gizmo.enabled = !was_move;
                self.gizmo.mode = GizmoMode::Combined;
                self.gizmo.prompt = None;
                if was_move {
                    self.gizmo.cancel();
                }
            }
            Act::ScaleGizmo => {
                self.gizmo.enabled = true;
                self.gizmo.mode = GizmoMode::Scale;
                self.gizmo.prompt = None;
            }
            Act::Prim(k) => self.start_place(PlaceKind::Prim(k)),
            Act::Face(k) => self.start_place(PlaceKind::Face(k)),
            Act::SmartScale => self.toggle_smart_scale(),
            Act::MeshToSolid => self.toggle_mesh_to_solid(),
            Act::Nurbs(k) => self.toggle_nurbs(k),
            Act::Sketch(t) => {
                if self.sketch_session.is_none() {
                    let selected = self.session.selection.first().cloned().filter(|id| {
                        matches!(self.session.doc.find(id), Some(doc::SceneNode::Sketch(_)))
                    });
                    match selected {
                        Some(id) => self.enter_sketch_by_id(&id, now),
                        // 已選好實體平面：直接畫在那個面上
                        None if matches!(
                            &self.sub_sel,
                            Some(crate::SubSelection::Faces {
                                last_planar: true,
                                ..
                            })
                        ) =>
                        {
                            self.start_new_sketch(now)
                        }
                        // 否則先讓使用者選面（實體平面或水平面），選好才進入草圖
                        None => self.arm_or_start(Armed::SketchPlane(t)),
                    }
                }
                if let Some(s) = &mut self.sketch_session {
                    s.cancel_step();
                    s.tool = t;
                }
            }
            // 擠出與推拉面共用同一入口：依目前選取的是草圖區域或實體平面決定
            // 尚未選好目標時改為「先選工具再點目標」（比照 V16）
            Act::Extrude => self.arm_or_start(Armed::Extrude),
            Act::PushPull => self.arm_or_start(Armed::PushPull),
            Act::Revolve => self.arm_or_start(Armed::Revolve),
            Act::EdgeTweak => self.arm_or_start(Armed::EdgeTweak),
            Act::Fillet => self.arm_or_start(Armed::Fillet),
            Act::Chamfer => self.arm_or_start(Armed::Chamfer),
            Act::Shell => self.arm_or_start(Armed::Shell),
            Act::MeshModeling => self.modeling.open = !self.modeling.open,
            Act::SectionQuery => self.analysis.section_open = !self.analysis.section_open,
            Act::ContactCheck => self.analysis.contact_open = !self.analysis.contact_open,
            Act::Align => self.toggle_align(),
            Act::Snap => self.toggle_snap_face(),
            Act::Group => {
                let ids = self.session.selection.clone();
                self.exec(Command::Group { ids });
            }
            Act::Ungroup => {
                if let Some(id) = self.session.selection.first().cloned() {
                    self.exec(Command::Ungroup { id });
                }
            }
            Act::Boolean(op) => self.start_boolean(op),
            // 文字先進入待定位：點平面（命中點為錨點）或地面後才開面板
            Act::Text => self.arm_or_start(Armed::Text),
            Act::Delete => {
                let ids = self.session.selection.clone();
                self.sub_sel = None;
                self.exec(Command::Delete { ids });
            }
            Act::Hide => {
                let ids = self.session.selection.clone();
                self.sub_sel = None;
                self.exec(Command::SetHidden { ids, hidden: true });
            }
            Act::ShowAll => self.exec(Command::ShowAll),
            Act::Material => self.mat_picker.open = !self.mat_picker.open,
            Act::ColorMenu => {
                self.chrome.menu = Some((Menu::Color, anchor.left_bottom() + vec2(0.0, 4.0), true))
            }
            Act::PartsLibrary => self.parts.open = !self.parts.open,
            Act::SharedHoles => self.shared.open = !self.shared.open,
            Act::ThreadHoles => self.holes.open = !self.holes.open,
            Act::Exploded => self.show_exploded = !self.show_exploded,
            Act::ObjectTree => self.show_exploded = true,
            Act::Animation => self.anim.open = !self.anim.open,
            Act::Export3mf => self.export_3mf(),
            Act::SelectAll => self.select_all(),
            Act::Help => self.chrome.help_open = !self.chrome.help_open,
            Act::AiPanel => self.toggle_ai_panel(),
        }
    }

    fn toggle_menu(&mut self, kind: Menu, pos: Pos2) {
        self.chrome.menu = match self.chrome.menu {
            Some((k, ..)) if k == kind => None,
            _ => Some((kind, pos, true)),
        };
    }

    /// 說明按鈕旁的語系選單。debug 建置多一顆「重新載入語系」，改了外部翻譯檔後不用重開程式。
    /// 文字走 `tr`；語言自稱（繁體中文、English）維持原樣，不隨介面語系翻譯。
    fn language_menu_ui(&mut self, ui: &mut Ui) {
        let current = self.i18n.current_lang().to_string();
        let mut picked: Option<String> = None;
        egui::ComboBox::from_id_salt("language_menu")
            .selected_text(lang_label(&current))
            .width(92.0)
            .show_ui(ui, |ui| {
                for code in self.i18n.available_langs() {
                    if ui
                        .selectable_label(code == current, lang_label(&code))
                        .clicked()
                    {
                        picked = Some(code);
                    }
                }
            });
        if let Some(code) = picked {
            self.set_language(&code);
        }
        if cfg!(debug_assertions)
            && ui
                .button(self.tr("menu.lang.reload"))
                .on_hover_text(self.tr("menu.lang.reload_tip"))
                .clicked()
        {
            match self.i18n.reload_external() {
                Ok(n) => {
                    let msg = self.tr_args("msg.lang.reloaded", &[("count", &n.to_string())]);
                    self.set_ok(msg);
                }
                Err(errs) => {
                    let sep = self.tr("msg.lang.error_sep").to_owned();
                    self.set_err(errs.join(&sep));
                }
            }
        }
    }

    /// 上方工具列。
    pub(crate) fn toolbar_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let icons = self.chrome.icons(&ctx);
        let cats = self.categories();
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let mut fired: Option<(Act, Rect)> = None;
        let mut hovered_cat: Option<(&'static str, Rect)> = None;
        let mut cat_clicked: Option<(&'static str, Rect)> = None;
        let mut file_clicked: Option<Rect> = None;
        let mut update_clicked = false;

        // language_menu_ui(&mut self) 在工具列 closure 內，closure 會可變借用 self；
        // 先把 closure 內要用的標籤/提示/狀態全部取出，避免與 self.tr 等
        // 不可變借用衝突（E0502）。先前只取 AI 磚不夠，closure 仍借用 self。
        let ai_label = self.tr("tool.ai.label").to_owned();
        let ai_tip = self.tr("tool.ai.tip").to_owned();
        let ai_open = self.ai.open;
        let file_label = self.tr("menu.file.label").to_owned();
        let file_tip = self.tr("menu.file.tip").to_owned();
        let file_open = matches!(self.chrome.menu, Some((Menu::File, ..)));
        let undo_label = self.tr("menu.edit.undo").to_owned();
        let undo_tip = self.tr("tool.undo.tip").to_owned();
        let can_undo = self.session.history.can_undo();
        let redo_label = self.tr("menu.edit.redo").to_owned();
        let redo_tip = self.tr("tool.redo.tip").to_owned();
        let can_redo = self.session.history.can_redo();
        let help_label = self.tr("tool.help.label").to_owned();
        let help_tip = self.tr("tool.help.tip").to_owned();
        let help_open = self.chrome.help_open;
        let update_label = self.tr("tool.update.label").to_owned();
        let update_tip = self.tr("tool.update.tip").to_owned();
        let flyout_id = self.chrome.flyout.map(|(id, _)| id);
        let cat_texts: Vec<(String, String)> = cats
            .iter()
            .map(|c| (self.tr(c.label).to_owned(), self.tr(c.tip).to_owned()))
            .collect();
        let frame = Frame::NONE.inner_margin(Margin::symmetric(8, 3));
        egui::Panel::top("toolbar")
            .exact_size(TOOLBAR_HEIGHT)
            .frame(frame)
            .show(ui, |ui| {
                let bg = ui.max_rect().expand2(vec2(8.0, 3.0));
                vertical_gradient(
                    ui,
                    bg,
                    Color32::from_rgb(253, 254, 254),
                    Color32::from_rgb(228, 234, 241),
                );
                ui.painter().line_segment(
                    [bg.left_bottom(), bg.right_bottom()],
                    Stroke::new(1.0, Color32::from_rgb(170, 182, 196)),
                );

                egui::ScrollArea::horizontal()
                    .id_salt("toolbar_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let h = 54.0;
                            let (logo, _) =
                                ui.allocate_exact_size(vec2(36.0, h), egui::Sense::hover());
                            icons.paint(
                                ui,
                                Rect::from_center_size(logo.center(), vec2(30.0, 30.0)),
                                "logo",
                                1.0,
                            );
                            ui.add_space(6.0);

                            let tile = |icon, label, caret, active, enabled| Tile {
                                icon,
                                label,
                                caret,
                                active,
                                enabled,
                                icon_size: 32.0,
                                min_width: 50.0,
                                font_size: 12.0,
                            };
                            let r = tool_tile(
                                ui,
                                &icons,
                                tile("file", &file_label, true, file_open, true),
                            )
                            .on_hover_text(&file_tip);
                            if r.clicked() {
                                file_clicked = Some(r.rect);
                            }
                            let r = tool_tile(
                                ui,
                                &icons,
                                tile(
                                    "undo",
                                    &undo_label,
                                    false,
                                    false,
                                    can_undo,
                                ),
                            )
                            .on_hover_text(&undo_tip);
                            if r.clicked() {
                                fired = Some((Act::Undo, r.rect));
                            }
                            let r = tool_tile(
                                ui,
                                &icons,
                                tile(
                                    "redo",
                                    &redo_label,
                                    false,
                                    false,
                                    can_redo,
                                ),
                            )
                            .on_hover_text(&redo_tip);
                            if r.clicked() {
                                fired = Some((Act::Redo, r.rect));
                            }
                            group_separator(ui, h);

                            for (c, (cat_label, cat_tip)) in cats.iter().zip(&cat_texts) {
                                let single = c.tools.len() == 1;
                                let active = c.tools.iter().any(|t| {
                                    t.active
                                        && matches!(
                                            c.id,
                                            "construct" | "modify" | "text" | "sketch" | "tree"
                                        )
                                });
                                let open = flyout_id == Some(c.id);
                                let enabled = !single || c.tools[0].enabled;
                                let mut r = tool_tile(
                                    ui,
                                    &icons,
                                    tile(
                                        c.icon,
                                        cat_label,
                                        !single,
                                        active || open,
                                        enabled,
                                    ),
                                );
                                if single {
                                    r = r.on_hover_text(cat_tip);
                                    if r.clicked() {
                                        fired = Some((c.tools[0].act, r.rect));
                                    }
                                } else if r.clicked() {
                                    // 點按分類：釘住子選單（觸控點一下停住、再點收起）
                                    cat_clicked = Some((c.id, r.rect));
                                } else if r.hovered() {
                                    hovered_cat = Some((c.id, r.rect));
                                }
                            }
                            group_separator(ui, h);
                            let r = tool_tile(
                                ui,
                                &icons,
                                tile(
                                    "help",
                                    &help_label,
                                    false,
                                    help_open,
                                    true,
                                ),
                            )
                            .on_hover_text(&help_tip);
                            if r.clicked() {
                                fired = Some((Act::Help, r.rect));
                            }
                            self.language_menu_ui(ui);
                            if ui
                                .add_sized([64.0, h], egui::Button::new(&update_label))
                                .on_hover_text(&update_tip)
                                .clicked()
                            {
                                update_clicked = true;
                            }
                            // 「AI 畫圖」放工具列最後，避免按物件樹時誤按（0.33.5）
                            let r = tool_tile(
                                ui,
                                &icons,
                                tile("ai-draw", &ai_label, false, ai_open, true),
                            )
                            .on_hover_text(&ai_tip);
                            if r.clicked() {
                                fired = Some((Act::AiPanel, r.rect));
                            }
                        });
                    });
            });

        if update_clicked {
            self.start_update_check(&ctx, true);
        }
        // 點按分類：釘住子選單（觸控點一下停住、再點一次收起；已釘住時點同一分類收起，
        // 點另一分類改釘那一個；只處理點按，不動 hover 的行為）
        if let Some((id, rect)) = cat_clicked {
            if self.chrome.flyout.is_some_and(|(fid, _)| fid == id) && self.chrome.flyout_pinned {
                self.chrome.flyout = None;
                self.chrome.flyout_pinned = false;
                self.chrome.flyout_close_at = None;
                self.chrome.flyout_hover_blocked = Some((id, rect));
            } else {
                self.chrome.flyout = Some((id, rect));
                self.chrome.flyout_pinned = true;
                self.chrome.flyout_close_at = None;
                self.chrome.flyout_rect = None;
                self.chrome.flyout_hover_blocked = None;
                self.chrome.menu = None;
            }
        }

        // 點按收起後，指標還停在該按鈕上時不再因 hover 重新展開；移出按鈕（或觸控放開）後解除
        if let Some((_, r)) = self.chrome.flyout_hover_blocked {
            if pointer.is_none_or(|p| !r.expand(3.0).contains(p)) {
                self.chrome.flyout_hover_blocked = None;
            }
        }

        if self.chrome.flyout_pinned {
            // 釘住的子選單：hover 移出不收起；點選單外面或按 Esc 才關
            if let Some((_, cat_rect)) = self.chrome.flyout {
                let clicked_outside = ctx.input(|i| {
                    i.pointer.any_click()
                        && i.pointer.interact_pos().is_some_and(|p| {
                            !cat_rect.expand(3.0).contains(p)
                                && !self
                                    .chrome
                                    .flyout_rect
                                    .is_some_and(|r| r.expand(4.0).contains(p))
                        })
                });
                let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                if clicked_outside || escaped {
                    self.chrome.flyout = None;
                    self.chrome.flyout_pinned = false;
                    self.chrome.flyout_close_at = None;
                }
            } else {
                self.chrome.flyout_pinned = false;
            }
        } else if let Some(h) = hovered_cat {
            // 停留展開子工具列；點按收起後還停在按鈕上時，不立刻因 hover 重新展開
            let blocked = self.chrome.flyout_hover_blocked.is_some_and(|(id, r)| {
                id == h.0 && pointer.is_some_and(|p| r.expand(3.0).contains(p))
            });
            if !blocked {
                if self.chrome.flyout.is_none_or(|(id, _)| id != h.0) {
                    self.chrome.flyout_rect = None;
                    self.chrome.menu = None;
                }
                self.chrome.flyout = Some(h);
                self.chrome.flyout_close_at = None;
            }
        } else if let Some((_, cat_rect)) = self.chrome.flyout {
            // 沒釘住時：移出按鈕與子工具列 0.28 秒後收起
            let inside = pointer.is_some_and(|p| {
                cat_rect.expand(3.0).contains(p)
                    || self
                        .chrome
                        .flyout_rect
                        .is_some_and(|r| r.expand(4.0).contains(p))
            });
            if inside {
                self.chrome.flyout_close_at = None;
            } else {
                let at = *self.chrome.flyout_close_at.get_or_insert(now + 0.28);
                if now >= at {
                    self.chrome.flyout = None;
                    self.chrome.flyout_close_at = None;
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
                }
            }
        }

        if let Some((id, cat_rect)) = self.chrome.flyout
            && let Some(c) = cats.iter().find(|c| c.id == id)
        {
            let shown = egui::Area::new(Id::unique(("flyout", id)))
                .order(Order::Foreground)
                .fixed_pos(pos2(cat_rect.left(), cat_rect.bottom() + 4.0))
                .constrain(true)
                .show(&ctx, |ui| {
                    floating_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for t in &c.tools {
                                if t.sep_before {
                                    group_separator(ui, 54.0);
                                }
                                let r = tool_tile(
                                    ui,
                                    &icons,
                                    Tile {
                                        icon: t.icon,
                                        label: self.tr(t.label),
                                        caret: false,
                                        active: t.active,
                                        enabled: t.enabled,
                                        icon_size: 32.0,
                                        min_width: 54.0,
                                        font_size: 12.0,
                                    },
                                )
                                .on_hover_text(self.tr(t.tip));
                                if r.clicked() {
                                    // 顏色選單要出現在分類按鈕下方
                                    fired = Some((t.act, cat_rect));
                                }
                            }
                        });
                    });
                });
            self.chrome.flyout_rect = Some(shown.response.rect);
        }

        if let Some(r) = file_clicked {
            self.chrome.flyout = None;
            self.chrome.flyout_pinned = false;
            self.toggle_menu(Menu::File, r.left_bottom() + vec2(0.0, 4.0));
        }
        if let Some((act, rect)) = fired {
            self.chrome.flyout = None;
            self.chrome.flyout_pinned = false;
            self.run_act(act, rect, &ctx);
        }
    }

    /// 浮在 3D 畫面上的控制項：右側視角列、右下角吸附欄位、彈出選單與說明。
    pub(crate) fn overlays_ui(&mut self, ctx: &Context, stage: Rect) {
        let icons = self.chrome.icons(ctx);
        if !self.chrome.capturing() {
            self.navbar_ui(ctx, &icons, stage);
            self.snap_fields_ui(ctx, stage);
            self.bottom_ui(ctx, &icons, stage);
        }
        self.menu_ui(ctx, &icons);
        self.help_ui(ctx, stage);
        self.input_overlays_ui(ctx, stage);
    }

    fn navbar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let now = ctx.input(|i| i.time);
        // 矮視窗時右側列改為可捲動：高度上限 ＝ 畫面高度扣掉頂部偏移與右下吸附欄位的空間，
        // 避免兩者重疊而蓋住按鈕（視窗夠高時內容不超過上限，外觀與原來相同）。
        let max_h =
            (stage.height() - NAVBAR_TOP_OFFSET - SNAP_FIELDS_RESERVE).max(NAVBAR_MIN_HEIGHT);
        egui::Area::new(Id::unique("navbar"))
            .order(Order::Middle)
            .fixed_pos(pos2(stage.right() - 56.0, stage.top() + NAVBAR_TOP_OFFSET))
            .show(ctx, |ui| {
                floating_frame().show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(max_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (mode, icon, tip) in [
                                (NavMode::Pan, "pan", "tool.nav_pan.tip"),
                                (NavMode::Orbit, "orbit", "tool.nav_orbit.tip"),
                                (NavMode::Zoom, "zoom", "tool.nav_zoom.tip"),
                            ] {
                                if icon_button(ui, icons, icon, self.chrome.nav == Some(mode))
                                    .on_hover_text(self.tr(tip))
                                    .clicked()
                                {
                                    self.chrome.nav =
                                        (self.chrome.nav != Some(mode)).then_some(mode);
                                }
                            }
                            if icon_button(ui, icons, "fit", false)
                                .on_hover_text(self.tr("tool.fit.tip"))
                                .clicked()
                            {
                                self.fit_all(now);
                                ctx.request_repaint();
                            }
                            let r = icon_button(
                                ui,
                                icons,
                                "display",
                                matches!(self.chrome.menu, Some((Menu::Display, ..))),
                            )
                            .on_hover_text(self.tr("tool.display.tip"));
                            if r.clicked() {
                                self.toggle_menu(
                                    Menu::Display,
                                    r.rect.left_top() + vec2(-232.0, 0.0),
                                );
                            }
                            let r = icon_button(
                                ui,
                                icons,
                                "visibility",
                                matches!(self.chrome.menu, Some((Menu::Visibility, ..))),
                            )
                            .on_hover_text(self.tr("tool.visibility.tip"));
                            if r.clicked() {
                                self.toggle_menu(
                                    Menu::Visibility,
                                    r.rect.left_top() + vec2(-232.0, 0.0),
                                );
                            }
                            if icon_button(ui, icons, "grid", self.show_grid)
                                .on_hover_text(self.tr("tool.grid.tip"))
                                .clicked()
                            {
                                self.show_grid = !self.show_grid;
                                // 渲染預覽背景跟著格線：隱藏＝全白，顯示＝環境天空地板
                                self.render_bg = RenderBackground::effective(
                                    DisplayMode::RenderPreview,
                                    self.show_grid,
                                );
                                crate::save_bg(self.render_bg);
                            }
                            if icon_button(ui, icons, "screenshot", false)
                                .on_hover_text(self.tr("tool.screenshot.tip"))
                                .clicked()
                            {
                                self.chrome.menu = None;
                                let ppp = ctx.pixels_per_point();
                                let current = (
                                    ((stage.width() * ppp).round() as u32)
                                        .clamp(SHOT_MIN, SHOT_MAX),
                                    ((stage.height() * ppp).round() as u32)
                                        .clamp(SHOT_MIN, SHOT_MAX),
                                );
                                self.chrome.shot_dialog = Some(ShotDialog {
                                    width: current.0,
                                    height: current.1,
                                    current,
                                    keep_aspect: true,
                                    cpu: false,
                                    spp: 16,
                                });
                                ctx.request_repaint();
                            }
                            if icon_button(ui, icons, "snapon", self.snap_cfg.enabled)
                                .on_hover_text(self.tr("tool.snapon.tip"))
                                .clicked()
                            {
                                self.snap_cfg.enabled = !self.snap_cfg.enabled;
                                let msg = self
                                    .tr(if self.snap_cfg.enabled {
                                        "msg.snap.on"
                                    } else {
                                        "msg.snap.off"
                                    })
                                    .to_owned();
                                self.set_ok(msg);
                            }
                        });
                });
            });
    }

    fn snap_fields_ui(&mut self, ctx: &Context, stage: Rect) {
        let unit = self.unit();
        egui::Area::new(Id::unique("snapfields"))
            .order(Order::Middle)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(stage.right_bottom() - vec2(10.0, 10.0))
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        if !self.snap_cfg.enabled {
                            ui.set_opacity(0.5);
                        }
                        // 比照 V16：數值欄位帶外框
                        ui.visuals_mut().widgets.inactive.bg_stroke =
                            Stroke::new(1.0, Color32::from_rgb(159, 176, 195));
                        ui.horizontal(|ui| {
                            let (g, _) = num_field_length(
                                ui,
                                self.i18n.t("panel.snap.grid"),
                                &mut self.snap_grid_buf,
                                44.0,
                                unit,
                            );
                            if let Some(v) = g
                                && v > 0.0
                            {
                                self.snap_cfg.grid_step_mm = v;
                            }
                            ui.add_space(6.0);
                            let (a, _) = num_field_unit(
                                ui,
                                self.i18n.t("panel.snap.angle"),
                                &mut self.snap_angle_buf,
                                40.0,
                                "°",
                            );
                            if let Some(v) = a
                                && v > 0.0
                            {
                                self.snap_cfg.angle_step_deg = v;
                            }
                        });
                    });
            });
    }

    fn menu_ui(&mut self, ctx: &Context, icons: &Icons) {
        let Some((kind, pos, just_opened)) = self.chrome.menu else {
            return;
        };
        let mut fired: Option<Act> = None;
        let mut close = false;
        let shown = egui::Area::new(Id::unique(("chrome_menu", kind as u8)))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .constrain(true)
            .show(ctx, |ui| {
                floating_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    match kind {
                        Menu::File => {
                            for (icon, label, hint, act) in [
                                ("new", "menu.file.new", "", Act::NewDoc),
                                ("open", "menu.file.open", "", Act::Open),
                                ("save", "menu.file.save", "", Act::Save),
                                ("saveas", "menu.file.save_as", "", Act::SaveAs),
                                ("import", "menu.file.import", "", Act::Import),
                                ("export", "menu.file.export", "", Act::Export),
                            ] {
                                if matches!(act, Act::Import) {
                                    ui.separator();
                                }
                                if menu_row(ui, icons, icon, self.tr(label), hint, false, true)
                                    .clicked()
                                {
                                    fired = Some(act);
                                }
                            }
                        }
                        Menu::Display => {
                            for (label, mode) in [
                                ("menu.display.general", DisplayMode::ShadedEdges),
                                ("menu.display.render_preview", DisplayMode::RenderPreview),
                                ("menu.display.shaded", DisplayMode::Shaded),
                                ("menu.display.wire", DisplayMode::Wire),
                            ] {
                                if menu_row(
                                    ui,
                                    icons,
                                    "display",
                                    self.tr(label),
                                    "",
                                    self.display_mode == mode,
                                    true,
                                )
                                .clicked()
                                {
                                    self.display_mode = mode;
                                    close = true;
                                }
                            }
                            ui.separator();
                            // 曝光滑桿（D-R10）：只影響渲染預覽，變更即持久化
                            let exposure_label = self.tr("menu.display.exposure").to_owned();
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(exposure_label).size(11.0).weak());
                                let mut exposure = self.render_exposure;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut exposure, 0.2..=3.0)
                                            .show_value(true),
                                    )
                                    .changed()
                                {
                                    self.render_exposure = exposure;
                                    crate::save_exposure(exposure);
                                }
                            });
                            ui.separator();
                            // 環境選擇＋SSAO（0.3 階段 B）：只影響渲染預覽，即時預覽並持久化
                            ui.label(
                                egui::RichText::new(self.tr("menu.display.environment"))
                                    .size(11.0)
                                    .weak(),
                            );
                            for (label, env) in [
                                ("menu.display.env_studio", RenderEnvironment::Studio),
                                ("menu.display.env_outdoor", RenderEnvironment::Outdoor),
                                ("menu.display.env_indoor", RenderEnvironment::Indoor),
                            ] {
                                if menu_row(
                                    ui,
                                    icons,
                                    "display",
                                    self.tr(label),
                                    "",
                                    self.render_env == env,
                                    true,
                                )
                                .clicked()
                                {
                                    self.render_env = env;
                                    crate::save_env(env);
                                }
                            }
                            ui.label(
                                egui::RichText::new(self.tr("menu.display.background"))
                                    .size(11.0)
                                    .weak(),
                            );
                            for (label, bg) in [
                                ("menu.display.bg_environment", RenderBackground::Environment),
                                ("menu.display.bg_white", RenderBackground::White),
                            ] {
                                if menu_row(
                                    ui,
                                    icons,
                                    "display",
                                    self.tr(label),
                                    "",
                                    RenderBackground::effective(
                                        DisplayMode::RenderPreview,
                                        self.show_grid,
                                    ) == bg,
                                    true,
                                )
                                .clicked()
                                {
                                    // 背景與格線連動：全白＝隱藏格線，環境＝顯示格線
                                    self.show_grid = !bg.is_white();
                                    self.render_bg = bg;
                                    crate::save_bg(bg);
                                }
                            }
                            if menu_row(
                                ui,
                                icons,
                                "display",
                                self.tr("menu.display.ssao"),
                                "",
                                self.render_ssao,
                                true,
                            )
                            .clicked()
                            {
                                self.render_ssao = !self.render_ssao;
                                crate::save_ssao(self.render_ssao);
                            }
                            ui.separator();
                            ui.label(
                                egui::RichText::new(self.tr("menu.display.pick_filter"))
                                    .size(11.0)
                                    .weak(),
                            );
                            for pf in [
                                PickFilter::Auto,
                                PickFilter::Face,
                                PickFilter::Edge,
                                PickFilter::Vertex,
                                PickFilter::Solid,
                            ] {
                                if menu_row(
                                    ui,
                                    icons,
                                    "select",
                                    pf.label(&self.i18n),
                                    "",
                                    self.pick_filter == pf,
                                    true,
                                )
                                .clicked()
                                {
                                    self.pick_filter = pf;
                                    close = true;
                                }
                            }
                            ui.separator();
                            if menu_row(
                                ui,
                                icons,
                                "snapon",
                                self.tr("menu.display.geom_snap"),
                                "",
                                self.snap_cfg.geom_snap,
                                true,
                            )
                            .clicked()
                            {
                                self.snap_cfg.geom_snap = !self.snap_cfg.geom_snap;
                            }
                        }
                        Menu::Visibility => {
                            let has_sel = !self.session.selection.is_empty();
                            let has_hidden = self.session.doc.nodes.iter().any(|n| n.hidden());
                            if menu_row(
                                ui,
                                icons,
                                "hide",
                                self.tr("menu.visibility.hide_selected"),
                                "",
                                false,
                                has_sel,
                            )
                            .clicked()
                            {
                                fired = Some(Act::Hide);
                            }
                            if menu_row(
                                ui,
                                icons,
                                "show",
                                self.tr("menu.visibility.show_all"),
                                "Shift+H",
                                false,
                                has_hidden,
                            )
                            .clicked()
                            {
                                fired = Some(Act::ShowAll);
                            }
                        }
                        Menu::Color => {
                            egui::Grid::new("palette")
                                .spacing([5.0, 5.0])
                                .show(ui, |ui| {
                                    for (i, hex) in PALETTE.iter().enumerate() {
                                        let c = Color32::from_hex(hex).unwrap_or(Color32::GRAY);
                                        let (r, resp) = ui.allocate_exact_size(
                                            vec2(26.0, 26.0),
                                            egui::Sense::click(),
                                        );
                                        let edge = if resp.hovered() {
                                            Color32::from_rgb(47, 116, 208)
                                        } else {
                                            Color32::from_black_alpha(64)
                                        };
                                        ui.painter().rect(
                                            r,
                                            CornerRadius::same(5),
                                            c,
                                            Stroke::new(1.5, edge),
                                            egui::StrokeKind::Inside,
                                        );
                                        if resp.on_hover_text(*hex).clicked() {
                                            let ids = self.session.selection.clone();
                                            self.exec(Command::SetColor {
                                                ids,
                                                color: (*hex).to_owned(),
                                            });
                                            close = true;
                                        }
                                        if i % 5 == 4 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        }
                    }
                });
            });
        let rect = shown.response.rect;
        let clicked_outside = !just_opened
            && ctx.input(|i| {
                i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
            });
        let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if close || escaped || fired.is_some() || clicked_outside {
            self.chrome.menu = None;
        } else {
            self.chrome.menu = Some((kind, pos, false));
        }
        if let Some(act) = fired {
            self.run_act(act, rect, ctx);
        }
    }

    /// 截圖流程（0.30.6）：解析度對話框 → 離屏重算擷取 → 存 PNG。
    /// 對話框開著時只畫對話框；確認後把請求交給下一幀視口 callback
    /// 以請求解析度重算（超過顯示解析度也清晰），讀回完成再存檔。
    pub(crate) fn drive_screenshot(&mut self, ctx: &Context, stage: Rect) {
        if self.still_progress_ui(ctx) {
            return;
        }
        if self.chrome.shot_dialog.is_some() {
            self.shot_dialog_ui(ctx);
            return;
        }
        if self.chrome.shot != Shot::Waiting {
            return;
        }
        let result = self
            .chrome
            .shot_sink
            .as_ref()
            .and_then(|sink| sink.lock().ok().and_then(|mut s| s.take()));
        let Some(result) = result else {
            // WASM 讀回是非同步 callback；等太久（GPU 遺失等）就報錯，
            // 不要永遠卡在隱藏浮動控制項的狀態。
            self.chrome.shot_wait_frames += 1;
            if self.chrome.shot_wait_frames > 900 {
                self.chrome.shot = Shot::Idle;
                self.chrome.shot_sink = None;
                let msg =
                    self.tr_args("err.shot.failed", &[("error", self.tr("err.shot.timeout"))]);
                self.set_err(msg);
            } else {
                ctx.request_repaint();
            }
            return;
        };
        self.chrome.shot = Shot::Idle;
        self.chrome.shot_sink = None;
        let image = match result {
            Ok(image) => image,
            Err(e) => {
                let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                self.set_err(msg);
                return;
            }
        };
        let empty = self.tr("err.shot.empty");
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.shot.filter"), &["png"])
                .set_file_name("Drawing123D.png")
                .save_file()
            else {
                return;
            };
            match encode_png_bytes(&image, empty)
                .and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()))
            {
                Ok(()) => {
                    let shown = path.display().to_string();
                    let msg = self.tr_args("msg.shot.saved", &[("path", &shown)]);
                    self.set_ok(msg);
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                    self.set_err(msg);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            match encode_png_bytes(&image, empty) {
                Ok(bytes) => {
                    let msg = self.tr_args("msg.shot.saved", &[("path", "Drawing123D.png")]);
                    crate::web::save_bytes(
                        ctx.clone(),
                        "Drawing123D.png".into(),
                        bytes,
                        false,
                        Some(msg),
                    );
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                    self.set_err(msg);
                }
            }
        }
        let _ = stage;
    }

    /// 截圖解析度對話框：寬高可改、預設目前顯示解析度、常用預設。
    fn shot_dialog_ui(&mut self, ctx: &Context) {
        let Some(d) = &mut self.chrome.shot_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let valid = shot_size_valid(d.width, d.height)
            && (!d.cpu || (d.width <= 4096 && d.height <= 4096 && d.width >= 64 && d.height >= 64));
        let i18n = &self.i18n;
        egui::Modal::new(egui::Id::unique("shot_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.note"))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(i18n.t("dialog.shot.width"));
                let w_resp = ui.add(
                    egui::DragValue::new(&mut d.width)
                        .range(SHOT_MIN..=SHOT_MAX)
                        .speed(4.0),
                );
                ui.label("×");
                ui.label(i18n.t("dialog.shot.height"));
                let h_resp = ui.add(
                    egui::DragValue::new(&mut d.height)
                        .range(SHOT_MIN..=SHOT_MAX)
                        .speed(4.0),
                );
                ui.label("px");
                if d.keep_aspect && d.current.0 > 0 && d.current.1 > 0 {
                    let aspect = d.current.0 as f32 / d.current.1 as f32;
                    if w_resp.changed() {
                        d.height =
                            ((d.width as f32 / aspect).round() as u32).clamp(SHOT_MIN, SHOT_MAX);
                    } else if h_resp.changed() {
                        d.width =
                            ((d.height as f32 * aspect).round() as u32).clamp(SHOT_MIN, SHOT_MAX);
                    }
                }
            });
            ui.checkbox(&mut d.keep_aspect, i18n.t("dialog.shot.keep_aspect"));
            ui.add_space(2.0);
            // 可見按鈕：切換成單張 CPU 擬真渲染（再按一次回 GPU 截圖）
            if ui
                .selectable_label(d.cpu, i18n.t("dialog.shot.cpu"))
                .on_hover_text(i18n.t("dialog.shot.cpu_tip"))
                .clicked()
            {
                d.cpu = !d.cpu;
                if d.cpu {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        d.width = d.width.min(1920);
                        d.height = d.height.min(1080);
                        d.spp = 16;
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        d.width = d.width.min(640);
                        d.height = d.height.min(360);
                        d.spp = 4;
                    }
                }
            }
            if d.cpu {
                ui.horizontal(|ui| {
                    ui.label(i18n.t("dialog.mp4.spp"));
                    ui.add(egui::DragValue::new(&mut d.spp).range(1..=256).speed(1.0))
                        .on_hover_text(i18n.t("dialog.mp4.spp_tip"));
                    for p in [4u32, 16, 64] {
                        if ui.small_button(p.to_string()).clicked() {
                            d.spp = p;
                        }
                    }
                });
                ui.label(
                    egui::RichText::new(i18n.t(if cfg!(target_arch = "wasm32") {
                        "dialog.shot.cpu_note_web"
                    } else {
                        "dialog.shot.cpu_note"
                    }))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
                );
            }
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.presets"))
                    .size(11.0)
                    .weak(),
            );
            ui.horizontal_wrapped(|ui| {
                let (cw, ch) = d.current;
                if ui
                    .button(i18n.t_args(
                        "dialog.shot.current",
                        &[("w", &cw.to_string()), ("h", &ch.to_string())],
                    ))
                    .clicked()
                {
                    d.width = cw;
                    d.height = ch;
                }
                for (w, h) in [
                    (1280, 720),
                    (1920, 1080),
                    (2560, 1440),
                    (3840, 2160),
                    (1080, 1080),
                ] {
                    if ui.button(format!("{w}×{h}")).clicked() {
                        d.width = w;
                        d.height = h;
                    }
                }
            });
            if !valid {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.shot.invalid"))
                        .size(11.5)
                        .color(Color32::from_rgb(190, 40, 40)),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui
                    .add_enabled(
                        valid,
                        egui::Button::new(i18n.t(if d.cpu {
                            "dialog.shot.cpu_start"
                        } else {
                            "dialog.confirm.ok"
                        })),
                    )
                    .clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        let valid = self.chrome.shot_dialog.as_ref().is_some_and(|d| {
            shot_size_valid(d.width, d.height)
                && (!d.cpu
                    || (d.width <= 4096 && d.height <= 4096 && d.width >= 64 && d.height >= 64))
        });
        if cancel {
            self.chrome.shot_dialog = None;
        } else if confirm
            && valid
            && let Some(d) = self.chrome.shot_dialog.take()
        {
            if d.cpu {
                self.start_still(d, ctx);
                return;
            }
            let sink: CaptureSink = Arc::new(Mutex::new(None));
            self.chrome.shot_sink = Some(sink.clone());
            self.chrome.shot_request = Some(CaptureRequest {
                width: d.width,
                height: d.height,
                sink,
            });
            self.chrome.shot = Shot::Waiting;
            self.chrome.shot_wait_frames = 0;
            ctx.request_repaint();
        }
    }
}

impl App {
    /// 單張圖 CPU 擬真渲染（0.36.0）：目前鏡頭方向、文件副本，匯出 PNG。
    fn start_still(&mut self, d: ShotDialog, ctx: &Context) {
        if self.chrome.still_job.is_some() {
            return;
        }
        let (dir, up) = crate::anim_frames::camera_dir_up(&self.camera);
        let opts = automation::snapshot::StillOptions {
            width: d.width,
            height: d.height,
            spp: d.spp,
            dir,
            up,
        };
        let doc = self.session.doc.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.shot.filter"), &["png"])
                .set_file_name("Drawing123D-render.png")
                .save_file()
            else {
                return;
            };
            let (tx, rx) = std::sync::mpsc::channel();
            self.chrome.still_job = Some(StillJob { rx, path });
            std::thread::spawn(move || {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                let r = automation::snapshot::render_png_doc(&doc, &mut api.kernel, &opts)
                    .map_err(|e| e.message);
                let _ = tx.send(r);
            });
            let m = self.tr("msg.shot.cpu_running").to_owned();
            self.set_ok(m);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            match automation::snapshot::render_png_doc(&doc, &mut api.kernel, &opts) {
                Ok(bytes) => {
                    let msg = self.tr_args(
                        "msg.shot.saved",
                        &[("path", "Drawing123D-render.png")],
                    );
                    crate::web::save_bytes(
                        ctx.clone(),
                        "Drawing123D-render.png".into(),
                        bytes,
                        false,
                        Some(msg),
                    );
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e.message)]);
                    self.set_err(msg);
                }
            }
        }
    }

    fn still_progress_ui(&mut self, ctx: &Context) -> bool {
        let Some(job) = &self.chrome.still_job else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let job = self.chrome.still_job.take().unwrap();
                match result.and_then(|bytes| {
                    std::fs::write(&job.path, bytes).map_err(|e| e.to_string())
                }) {
                    Ok(()) => {
                        let shown = job.path.display().to_string();
                        let msg = self.tr_args("msg.shot.saved", &[("path", &shown)]);
                        self.set_ok(msg);
                    }
                    Err(e) => {
                        let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                        self.set_err(msg);
                    }
                }
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.chrome.still_job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let i18n = &self.i18n;
                egui::Modal::new(egui::Id::unique("still_progress")).show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        egui::RichText::new(i18n.t("dialog.shot.cpu_progress"))
                            .strong()
                            .size(15.0),
                    );
                    ui.add(egui::ProgressBar::new(0.0).animate(true));
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        true
    }
}

pub(crate) fn encode_png_bytes(image: &CapturedImage, empty_msg: &str) -> Result<Vec<u8>, String> {
    if image.width == 0
        || image.height == 0
        || image.rgba.len() != (image.width as usize) * (image.height as usize) * 4
    {
        return Err(empty_msg.to_owned());
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, image.width, image.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&image.rgba))
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}
