//! V16 樣式的下方介面：情境工具列、實體邊浮動列、尺寸輸入面板（放置形體／縮放）、
//! 狀態列、訊息浮窗，以及爆炸圖浮動視窗（滑桿＋場景物件樹與屬性）。
//! 版面與文字對齊 V16 `appBase.ts`、`appTools.ts`、`appScale.ts`。

use crate::chrome::{Act, Menu, floating_frame, group_separator};
use crate::feature_ctrl::FeatureKind;
use crate::{App, SubSelection};
use doc::{SceneNode, THREAD_PRESETS};
use egui::{Align2, Color32, Context, Id, Margin, Order, Rect, RichText, Ui, pos2, vec2};
use geom::face_prim::FacePrimKind;
use geom::sketch::sample_entity;
use geom::{Geom, LengthUnit, PrimKind, Transform, geom_key};
use glam::{DMat3, DQuat, DVec3, Vec3};
use i18n::I18n;
use session::Command;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
use ui_kit::icons::{Icons, Tile, tool_tile};
use ui_kit::{LIGHT_CAD, normalize_ime_digits, normalize_length_input};
use viewport::DisplayMode;
use viewport::gizmo::GizmoMode;
use viewport_egui::{NavMode, PointMarker, SketchFillOverlay, ThickLineSegment};
use viewport_gpu::RenderInstance;
use web_time::Instant;

const TITLE: Color32 = Color32::from_rgb(29, 79, 148);

/// 情境列／邊浮動列的尺寸分級（0.29 D-G8：窄寬先縮 tile，
/// 仍塞不下就換行，全部入口保持可見可點，不做水平捲動）。
#[derive(Clone, Copy)]
struct BarMetrics {
    type_min_width: f32,
    type_icon: f32,
    tile_min_width: f32,
    tile_icon: f32,
    font_size: f32,
}

fn bar_metrics(stage_width: f32) -> BarMetrics {
    if stage_width >= 700.0 {
        BarMetrics {
            type_min_width: 52.0,
            type_icon: 26.0,
            tile_min_width: 44.0,
            tile_icon: 24.0,
            font_size: 12.0,
        }
    } else if stage_width >= 520.0 {
        BarMetrics {
            type_min_width: 44.0,
            type_icon: 22.0,
            tile_min_width: 36.0,
            tile_icon: 20.0,
            font_size: 11.0,
        }
    } else {
        BarMetrics {
            type_min_width: 40.0,
            type_icon: 20.0,
            tile_min_width: 34.0,
            tile_icon: 18.0,
            font_size: 10.5,
        }
    }
}

/// 粗估標籤寬（CJK 約一個字級寬、ASCII 約 0.55 字級），
/// 只用來決定要不要換行，不需精確。
fn est_tile_width(label: &str, min_width: f32, font_size: f32) -> f32 {
    let text: f32 = label
        .chars()
        .map(|c| {
            if c.is_ascii() {
                font_size * 0.55
            } else {
                font_size
            }
        })
        .sum();
    (text + 8.0).max(min_width)
}

/// 螺紋規格預設表與螺紋孔共用 `doc::THREAD_PRESETS`
/// （名稱、外徑＝公稱徑、螺距、攻牙底孔徑、牙型），
/// 實體螺紋下拉與螺孔下拉項目一致。

/// 正在放置基本形體：下方面板的欄位與滑鼠下的預覽位置。
pub struct PlaceState {
    pub kind: PlaceKind,
    unit_rev: u64,
    params: BTreeMap<String, f64>,
    bufs: Vec<(&'static str, &'static str, bool, String)>,
    pose: Option<Transform>,
    /// 滑鼠下方實體的最上層 id（基本平面以它為宿主）。
    host: Option<String>,
    focus: Option<usize>,
}

/// 幾何參數的標籤翻譯 key。geom 只提供中文標籤（`param_fields`），這裡對應到翻譯檔；
/// 沒有對應的標籤回傳 None，由呼叫端照原樣顯示。測試會確認所有 geom 標籤都有對應。
pub(crate) fn param_label_key(zh: &str) -> Option<&'static str> {
    Some(match zh {
        "長 (X)" => "panel.scale.len_x",
        "寬 (Y)" => "panel.scale.len_y",
        "高 (Z)" => "panel.scale.len_z",
        "長" => "panel.param.rect_length",
        "寬" => "panel.param.rect_width",
        "半徑" => "panel.param.radius",
        "X 半徑" => "panel.param.radius_x",
        "Y 半徑" => "panel.param.radius_y",
        "高度" => "panel.param.height",
        "底半徑" => "panel.param.bottom_radius",
        "頂半徑" => "panel.param.top_radius",
        "環半徑" => "panel.param.torus_radius",
        "管半徑" => "panel.param.tube_radius",
        "邊數" => "panel.param.sides",
        "外徑" => "panel.param.outer_diameter",
        "螺距" => "panel.param.pitch",
        "間隙" => "panel.param.clearance",
        _ => return None,
    })
}

/// 下方面板正在放置的東西：基本形體或基本平面。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    Prim(PrimKind),
    Face(FacePrimKind),
}

impl PlaceKind {
    /// 名稱的翻譯 key（與工具列同一組），顯示時由呼叫端查表。
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Prim(k) => crate::chrome::prim_key(k),
            Self::Face(k) => crate::chrome::face_key(k),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Prim(k) => prim_icon(k),
            Self::Face(FacePrimKind::Rect) => "face-rect",
            Self::Face(FacePrimKind::Circle) => "face-circle",
            Self::Face(FacePrimKind::Ellipse) => "face-ellipse",
            Self::Face(FacePrimKind::Polygon) => "face-polygon",
        }
    }

    fn param_fields(self) -> Vec<(&'static str, &'static str, bool)> {
        match self {
            Self::Prim(k) => k.param_fields().to_vec(),
            Self::Face(k) => k.param_fields().to_vec(),
        }
    }

    fn default_params(self) -> BTreeMap<String, f64> {
        match self {
            Self::Prim(k) => k.default_params(),
            Self::Face(k) => k.default_params(),
        }
    }

    fn validate_params(self, p: &BTreeMap<String, f64>) -> Result<(), String> {
        match self {
            Self::Prim(k) => k.validate_params(p).map_err(|e| e.to_string()),
            Self::Face(k) => k.validate_params(p),
        }
    }
}

struct ScaleState {
    ids: Vec<String>,
    rev: u64,
    size: [f64; 3],
    pivot: [f64; 3],
    uniform: bool,
    factor: [f64; 3],
    factor_bufs: [String; 3],
    size_bufs: [String; 3],
    focus: bool,
}

#[derive(Default)]
pub struct PanelState {
    pub place: Option<PlaceState>,
    dims: HashMap<PlaceKind, BTreeMap<String, f64>>,
    scale: Option<ScaleState>,
    scale_uniform_off: bool,
    toast: Option<(String, bool, Instant)>,
}

impl PanelState {
    pub fn toast(&mut self, msg: &str, error: bool) {
        self.toast = Some((msg.to_owned(), error, Instant::now()));
    }
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// 放置姿態：物體的 +Z 對齊表面法向（同 V16 `placementTransform`）。
fn placement_transform(point: DVec3, normal: DVec3, grid: f64) -> Transform {
    let n = normal.normalize_or(DVec3::Z);
    let q = if n.z > 0.9999 {
        DQuat::IDENTITY
    } else if n.z < -0.9999 {
        DQuat::from_rotation_x(std::f64::consts::PI)
    } else {
        let x = DVec3::Z.cross(n).normalize();
        DQuat::from_mat3(&DMat3::from_cols(x, n.cross(x).normalize(), n))
    };
    let mut p = point;
    if grid > 0.0 && (n.z - 1.0).abs() < 1e-6 {
        p.x = (p.x / grid).round() * grid;
        p.y = (p.y / grid).round() * grid;
    }
    Transform {
        p: p.to_array(),
        q: q.to_array(),
        s: [1.0, 1.0, 1.0],
    }
}

/// 面板內的數值欄位：輸入當下即生效，中文輸入法的全形數字自動轉半形。
fn live_field(
    ui: &mut Ui,
    buf: &mut String,
    width: f32,
    focus: bool,
) -> (Option<f64>, egui::Response) {
    let mut out = egui::TextEdit::singleline(buf)
        .desired_width(width)
        .align(egui::Align2::RIGHT_CENTER)
        .show(ui);
    if focus {
        out.response.request_focus();
    }
    // 取得焦點（含 Tab 換欄）時全選，可直接打數字覆蓋
    if focus || out.response.gained_focus() {
        let end = egui::text::CCursor::new(buf.chars().count());
        out.state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                end,
            )));
        out.state.clone().store(ui.ctx(), out.response.id);
        ui.ctx().request_repaint();
    }
    ui_kit::disable_ime_while_focused(ui, &out.response);
    let mut value = None;
    if out.response.changed() {
        let norm = normalize_ime_digits(buf);
        if norm != *buf {
            *buf = norm;
        }
        value = buf.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    }
    (value, out.response.response)
}

/// 長度版 live_field（0.26.0）：buffer 為顯示單位字串，即時回傳 mm，
/// 支援後綴覆寫；輸入中不重寫 buffer。
fn live_field_length(
    ui: &mut Ui,
    buf: &mut String,
    width: f32,
    focus: bool,
    unit: LengthUnit,
) -> (Option<f64>, egui::Response) {
    let mut out = egui::TextEdit::singleline(buf)
        .desired_width(width)
        .align(egui::Align2::RIGHT_CENTER)
        .show(ui);
    if focus {
        out.response.request_focus();
    }
    if focus || out.response.gained_focus() {
        let end = egui::text::CCursor::new(buf.chars().count());
        out.state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                end,
            )));
        out.state.clone().store(ui.ctx(), out.response.id);
        ui.ctx().request_repaint();
    }
    ui_kit::disable_ime_while_focused(ui, &out.response);
    let mut value = None;
    if out.response.changed() {
        let norm = normalize_length_input(buf);
        if norm != *buf {
            *buf = norm;
        }
        value = geom::units::parse_length(buf, unit);
    }
    (value, out.response.response)
}

pub(crate) fn panel_title(ui: &mut Ui, icons: &Icons, icon: &str, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
    icons.paint(ui, r, icon, 1.0);
    ui.label(RichText::new(text).strong().color(TITLE));
}

pub(crate) fn hint_text(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(12.0).color(LIGHT_CAD.muted));
}

pub(crate) fn bottom_area(ctx: &Context, id: &'static str, stage: Rect, add: impl FnOnce(&mut Ui)) {
    egui::Area::new(Id::unique(id))
        .order(Order::Middle)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(stage.center().x, stage.bottom() - 14.0))
        .constrain_to(stage)
        .show(ctx, |ui| {
            floating_frame()
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.visuals_mut().widgets.inactive.bg_stroke =
                        egui::Stroke::new(1.0, Color32::from_rgb(159, 176, 195));
                    ui.horizontal(add);
                });
        });
}

#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Run(Act),
    ExportMenu,
    EditSketch,
    FaceSketch,
    FaceToSketch,
    /// 變零件：把選取的一般實體納入零件庫（確認對話框流程在 parts_library）。
    MakePart,
}

struct Item {
    icon: &'static str,
    label: &'static str,
    tip: &'static str,
    act: Ctx,
    enabled: bool,
    active: bool,
}

fn item(icon: &'static str, label: &'static str, tip: &'static str, act: Ctx) -> Item {
    Item {
        icon,
        label,
        tip,
        act,
        enabled: true,
        active: false,
    }
}

impl Item {
    fn when(mut self, ok: bool) -> Self {
        self.enabled &= ok;
        self
    }
    fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
}

/// 「變零件」的目標：單選的一般實體才可納入零件庫，回傳其實體 id。
/// 多選（`single` 為 None）、群組／組裝／零件／草圖、零件編輯中都回 None，
/// 情境工具列據此決定是否顯示「變零件」。
fn make_part_target(single: Option<&SceneNode>, part_editing: bool) -> Option<&str> {
    if part_editing {
        return None;
    }
    match single {
        // 網格體不是一般實體：先網格轉實體，「變零件」只灰顯不可點
        Some(SceneNode::Solid(s)) if !matches!(s.geom, Geom::Mesh { .. }) => Some(&s.id),
        _ => None,
    }
}

/// 單選節點是否為匯入的 STL 網格體。網格的三角邊／頂點不是 B-rep
/// 邊，點選時幾乎必命中邊／頂點子選取；情境工具列不能因此被
/// 導去邊浮動列（微調／圓角／倒角），要照一般實體顯示下方功能表。
fn is_mesh_node(single: Option<&SceneNode>) -> bool {
    matches!(single, Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Mesh { .. }))
}

/// 物體名稱的顯示文字：自動產生的名稱依目前語系查翻譯，匯入或改過的名稱照原樣顯示。
/// （零件庫／共用孔／孔規格名稱是建立當下語言的純文字，不走這裡。）
pub(crate) fn node_label(node: &SceneNode, i18n: &I18n) -> String {
    match node.auto() {
        Some(a) => format!("{} {}", i18n.t(&a.key), a.index),
        None => node.name().to_owned(),
    }
}

fn node_icon<'a>(node: &SceneNode, i18n: &'a I18n) -> (&'static str, &'a str) {
    match node {
        SceneNode::Group(_) => ("group", i18n.t("panel.node.group")),
        SceneNode::Assembly(_) => ("import", i18n.t("panel.assembly.kind")),
        SceneNode::Instance(_) => ("import", i18n.t("panel.kind.instance")),
        SceneNode::Sketch(sk) if sk.face_contours.is_some() => {
            ("face-rect", i18n.t("panel.node.face2d"))
        }
        SceneNode::Sketch(_) => ("sk-rect", i18n.t("panel.node.sketch")),
        SceneNode::Solid(s) => match &s.geom {
            // 基本形體名稱改由翻譯檔提供（與工具列同一組 key），不用 geom 寫死的中文
            Geom::Prim { kind, .. } => (prim_icon(*kind), i18n.t(crate::chrome::prim_key(*kind))),
            Geom::Bool { op, .. } => (
                match op {
                    geom::BoolOp::Union => "union",
                    geom::BoolOp::Cut => "cut",
                    geom::BoolOp::Common => "common",
                },
                i18n.t("panel.node.solid"),
            ),
            Geom::Extrude { .. } => ("extrude", i18n.t("panel.node.extrude")),
            Geom::Revolve { .. } => ("revolve", i18n.t("panel.node.revolve")),
            Geom::FaceExtrude { .. } => ("pushpull", i18n.t("panel.node.pushpull")),
            Geom::Fillet { .. } => ("fillet", i18n.t("panel.node.fillet")),
            Geom::Chamfer { .. } => ("chamfer", i18n.t("panel.node.chamfer")),
            Geom::Shell { .. } => ("shell", i18n.t("panel.node.shell")),
            Geom::EdgeTweak { .. } => ("edgetweak", i18n.t("panel.node.edgetweak")),
            Geom::TextExtrude { .. } => ("extrude", i18n.t("panel.node.text_extrude")),
            Geom::Nurbs { .. } => ("extrude", i18n.t("panel.node.nurbs")),
            Geom::Imported { .. } => ("import", i18n.t("panel.node.imported")),
            Geom::Mesh { .. } => ("stl", i18n.t("panel.node.mesh")),
        },
    }
}

fn prim_icon(kind: PrimKind) -> &'static str {
    match kind {
        PrimKind::Box => "box",
        PrimKind::Sphere => "sphere",
        PrimKind::Cylinder => "cylinder",
        PrimKind::Cone => "cone",
        PrimKind::Torus => "torus",
        PrimKind::Wedge => "wedge",
        PrimKind::Prism => "prism",
        PrimKind::Pyramid => "pyramid",
        PrimKind::Hemisphere => "hemisphere",
        PrimKind::Thread => "thread",
    }
}

impl App {
    // ---------- 放置基本形體 ----------

    pub(crate) fn start_place(&mut self, kind: PlaceKind) {
        self.session.selection.clear();
        self.sub_sel = None;
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.gizmo.cancel();
        self.chrome.nav = None;
        let params = self
            .panels
            .dims
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| kind.default_params());
        let unit = self.unit();
        let bufs = kind
            .param_fields()
            .iter()
            .map(|(k, label, int)| {
                let v = params.get(*k).copied().unwrap_or(0.0);
                (
                    *k,
                    *label,
                    *int,
                    if *int { fmt(v) } else { unit.format_mm(v) },
                )
            })
            .collect();
        self.panels.place = Some(PlaceState {
            kind,
            unit_rev: self.unit_rev,
            params,
            bufs,
            pose: None,
            host: None,
            focus: Some(0),
        });
    }

    pub(crate) fn cancel_place(&mut self) {
        self.panels.place = None;
    }

    /// 依滑鼠射線更新放置位置：優先貼在實體表面，否則落在 Z=0 格面。
    pub(crate) fn place_hover(&mut self, orig: Vec3, dir: Vec3, no_snap: bool) {
        let hit = self
            .collect_solid_pick_targets()
            .iter()
            .filter_map(|t| {
                viewport::pick_solid_mesh(
                    orig,
                    dir,
                    t.model.as_dmat4(),
                    t.top_id,
                    t.solid_id,
                    t.mesh,
                )
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let host = hit.as_ref().map(|h| h.top_id.to_string());
        let pose = match hit {
            Some(h) => {
                let n = if h.normal.dot(dir) > 0.0 {
                    -h.normal
                } else {
                    h.normal
                };
                Some(placement_transform(h.point.as_dvec3(), n.as_dvec3(), 0.0))
            }
            None => {
                let t = if dir.z.abs() > 1e-6 {
                    -orig.z / dir.z
                } else {
                    -1.0
                };
                let grid = if self.snap_cfg.enabled && !no_snap {
                    self.snap_cfg.grid_step_mm
                } else {
                    0.0
                };
                (t > 0.0 && t < 8000.0)
                    .then(|| placement_transform((orig + dir * t).as_dvec3(), DVec3::Z, grid))
            }
        };
        if let Some(p) = &mut self.panels.place {
            p.pose = pose;
            p.host = host;
        }
    }

    pub(crate) fn place_leave(&mut self) {
        if let Some(p) = &mut self.panels.place {
            p.pose = None;
        }
    }

    pub(crate) fn place_commit(&mut self) {
        let Some(p) = &self.panels.place else { return };
        if let Err(e) = p.kind.validate_params(&p.params) {
            self.set_err(e);
            return;
        }
        let Some(t) = p.pose.clone() else { return };
        let (kind, params, host_id) = (p.kind, p.params.clone(), p.host.clone());
        self.panels.place = None;
        match kind {
            PlaceKind::Prim(kind) => self.exec(Command::AddPrim { kind, params, t }),
            PlaceKind::Face(kind) => self.exec(Command::AddFacePrim {
                kind,
                params,
                t,
                host_id,
            }),
        }
    }

    /// 放置基本平面時跟著滑鼠的輪廓、填色與錨點。
    pub(crate) fn place_face_overlays(
        &self,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        points: &mut Vec<PointMarker>,
    ) {
        let Some(PlaceState {
            kind: PlaceKind::Face(kind),
            params,
            pose: Some(t),
            ..
        }) = &self.panels.place
        else {
            return;
        };
        let Ok(entities) = kind.entities(params) else {
            return;
        };
        let world = doc::t_to_mat(t);
        let at = |p: [f64; 2]| {
            world
                .transform_point3(DVec3::new(p[0], p[1], 0.08))
                .as_vec3()
        };
        let anchor = at([0.0; 2]);
        let mut tris = Vec::new();
        for e in &entities {
            for w in sample_entity(e, 64).windows(2) {
                let (a, b) = (at(w[0]), at(w[1]));
                // 基本平面皆為包住原點的凸輪廓，可用扇形填色
                tris.extend([anchor, a, b].map(|v| v.to_array()));
                lines.push(ThickLineSegment {
                    a,
                    b,
                    color: [0.11, 0.37, 0.68, 0.95],
                    width_px: 2.0,
                    depth_test: false,
                });
            }
        }
        fills.push(SketchFillOverlay {
            tris,
            color: [0.31, 0.59, 0.92, 0.40],
        });
        points.push(PointMarker {
            pos: anchor,
            color: [0.11, 0.23, 0.36, 1.0],
            size_px: 8.0,
            depth_test: false,
        });
    }

    /// 放置預覽（半透明）；需要時向核心要求預覽網格。
    pub(crate) fn place_preview_instance(&mut self) -> Option<RenderInstance> {
        let p = self.panels.place.as_ref()?;
        let PlaceKind::Prim(kind) = p.kind else {
            return None;
        };
        kind.validate_params(&p.params).ok()?;
        let t = p.pose.as_ref()?;
        let model = doc::t_to_mat(t).as_mat4();
        let geom = Geom::Prim {
            kind,
            params: p.params.clone(),
        };
        let key = geom_key(&geom);
        if !self.meshes.contains_key(&key) {
            if self.requested_meshes.insert(key.clone()) {
                self.worker
                    .submit(drawing123d_engine::direct::WorkerTask::Mesh { key, geom });
            }
            return None;
        }
        Some(RenderInstance {
            geom_key: key,
            model,
            color: [0.18, 0.60, 0.96],
            selected: false,
            hovered: false,
            metalness: 0.1,
            roughness: 0.5,
            opacity: 0.6,
            clearcoat: 0.0,
            texture_kind: 0,
            emissive: [0.0; 3],
            texture_set: None,
            texture_scale_mm: 100.0,
            use_uv: false,
            alpha_cutoff: 0.0,
        })
    }

    fn place_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let Some(mut p) = self.panels.place.take() else {
            return;
        };
        let unit = self.unit();
        if p.unit_rev != self.unit_rev {
            // 單位切換後以新單位重填 buffer，params（mm）不變
            p.unit_rev = self.unit_rev;
            for (key, _, is_int, buf) in p.bufs.iter_mut() {
                if !*is_int {
                    *buf = unit.format_mm(p.params.get(*key).copied().unwrap_or(0.0));
                }
            }
        }
        let mut cancel = false;
        let focus = p.focus.take();
        bottom_area(ctx, "place_panel", stage, |ui| {
            panel_title(ui, icons, p.kind.icon(), self.i18n.t(p.kind.label_key()));
            let mut preset_applied = false;
            if p.kind == PlaceKind::Prim(PrimKind::Thread) {
                preset_applied = thread_options(ui, &self.i18n, &mut p.params);
            }
            let count = p.bufs.len();
            for (i, (key, label, is_int, buf)) in p.bufs.iter_mut().enumerate() {
                if preset_applied && matches!(*key, "d" | "pitch") {
                    *buf = unit.format_mm(p.params.get(*key).copied().unwrap_or(0.0));
                }
                ui.label(param_label_key(label).map_or(*label, |k| self.i18n.t(k)));
                let (v, resp) = if *is_int {
                    live_field(ui, buf, 52.0, focus == Some(i))
                } else {
                    live_field_length(ui, buf, 52.0, focus == Some(i), unit)
                };
                if let Some(v) = v {
                    p.params
                        .insert((*key).to_owned(), if *is_int { v.round() } else { v });
                }
                if resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                    p.focus = Some((i + 1) % count);
                }
                if !*is_int {
                    hint_text(ui, unit.code());
                }
            }
            hint_text(
                ui,
                match p.kind {
                    PlaceKind::Prim(_) => self.i18n.t("panel.place.hint_prim"),
                    PlaceKind::Face(_) => self.i18n.t("panel.place.hint_face"),
                },
            );
            if let Err(e) = p.kind.validate_params(&p.params) {
                let e = crate::core_msg::localize_all(&self.i18n, &e);
                ui.label(RichText::new(e).size(12.0).color(LIGHT_CAD.err_red));
            }
            cancel = ui.button(self.i18n.t("panel.button.cancel")).clicked();
        });
        self.panels.dims.insert(p.kind, p.params.clone());
        if !cancel && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.panels.place = Some(p);
        }
    }

    // ---------- 縮放面板 ----------

    pub(crate) fn scale_panel_open(&self) -> bool {
        self.gizmo.enabled
            && self.gizmo.mode == GizmoMode::Scale
            && !self.session.selection.is_empty()
            && self.sketch_session.is_none()
            && self.feature_session.is_none()
    }

    fn scale_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if !self.scale_panel_open() {
            self.panels.scale = None;
            return;
        }
        let ids = self.session.selection.clone();
        let rev = self.doc_rev ^ self.unit_rev.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let stale = self
            .panels
            .scale
            .as_ref()
            .is_none_or(|s| s.ids != ids || s.rev != rev);
        if stale {
            let Some(b) = self.bbox_for_ids(Some(&ids)) else {
                return;
            };
            let size = [0, 1, 2].map(|a| (b.max[a] - b.min[a]).max(0.0));
            self.panels.scale = Some(ScaleState {
                ids,
                rev,
                size,
                pivot: [
                    (b.min[0] + b.max[0]) * 0.5,
                    (b.min[1] + b.max[1]) * 0.5,
                    b.min[2],
                ],
                uniform: !self.panels.scale_uniform_off,
                factor: [1.0; 3],
                factor_bufs: ["1".into(), "1".into(), "1".into()],
                size_bufs: size.map(|v| self.unit().format_mm(v)),
                focus: true,
            });
        }
        let Some(mut s) = self.panels.scale.take() else {
            return;
        };
        let (mut apply, mut cancel) = (false, false);
        let focus = std::mem::take(&mut s.focus);
        bottom_area(ctx, "scale_panel", stage, |ui| {
            panel_title(ui, icons, "scale", self.i18n.t("tool.ctx_scale.label"));
            let before = s.uniform;
            egui::ComboBox::from_id_salt("scale_mode")
                .selected_text(if s.uniform {
                    self.i18n.t("panel.scale.uniform")
                } else {
                    self.i18n.t("panel.scale.nonuniform")
                })
                .width(70.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.uniform, true, self.i18n.t("panel.scale.uniform"));
                    ui.selectable_value(
                        &mut s.uniform,
                        false,
                        self.i18n.t("panel.scale.nonuniform"),
                    );
                });
            if before != s.uniform {
                s.factor = [1.0; 3];
                s.factor_bufs = ["1".into(), "1".into(), "1".into()];
                s.size_bufs = s.size.map(|v| self.unit().format_mm(v));
                s.focus = true;
            }
            // 等比時只顯示一組（以高度代表）
            let axes: &[usize] = if s.uniform { &[2] } else { &[0, 1, 2] };
            for (n, &a) in axes.iter().enumerate() {
                ui.vertical(|ui| {
                    let mut changed = None;
                    ui.horizontal(|ui| {
                        ui.label(if s.uniform {
                            self.i18n.t("panel.scale.factor").to_owned()
                        } else {
                            self.i18n
                                .t_args("panel.scale.axis_factor", &[("axis", ["X", "Y", "Z"][a])])
                        });
                        let (v, r) = live_field(ui, &mut s.factor_bufs[a], 52.0, focus && n == 0);
                        if let Some(v) = v.filter(|v| *v > 0.0) {
                            changed = Some((v, false));
                        }
                        apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
                    ui.horizontal(|ui| {
                        ui.label(self.i18n.t([
                            "panel.scale.len_x",
                            "panel.scale.len_y",
                            "panel.scale.len_z",
                        ][a]));
                        let (v, r) =
                            live_field_length(ui, &mut s.size_bufs[a], 52.0, false, self.unit());
                        if let Some(v) = v.filter(|v| *v > 0.0 && s.size[a] > 1e-6) {
                            changed = Some((v / s.size[a], true));
                        }
                        apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        hint_text(ui, self.unit().code());
                    });
                    if let Some((k, from_size)) = changed {
                        if s.uniform {
                            s.factor = [k; 3];
                        } else {
                            s.factor[a] = k;
                        }
                        if from_size {
                            s.factor_bufs[a] = fmt(k);
                        } else {
                            s.size_bufs[a] = self.unit().format_mm(s.size[a] * k);
                        }
                    }
                });
            }
            hint_text(
                ui,
                self.i18n.t_args(
                    "panel.scale.orig_size",
                    &[
                        ("x", &self.unit().format_mm(s.size[0])),
                        ("y", &self.unit().format_mm(s.size[1])),
                        ("z", &self.unit().format_mm(s.size[2])),
                        ("unit", self.unit().code()),
                    ],
                ),
            );
            apply |= ui
                .add(
                    egui::Button::new(
                        RichText::new(self.i18n.t("panel.button.apply")).color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(47, 116, 208)),
                )
                .clicked();
            cancel = ui.button(self.i18n.t("panel.button.cancel")).clicked();
        });
        self.panels.scale_uniform_off = !s.uniform;
        cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if apply && s.factor.iter().any(|f| (f - 1.0).abs() > 1e-6) {
            self.exec(Command::Scale {
                ids: s.ids.clone(),
                factor: s.factor,
                pivot: Some(s.pivot),
            });
            self.gizmo.mode = GizmoMode::Combined;
            self.gizmo.enabled = false;
        } else if cancel {
            self.gizmo.cancel();
            self.gizmo.mode = GizmoMode::Combined;
            self.gizmo.enabled = false;
        } else {
            self.panels.scale = Some(s);
        }
    }

    // ---------- 情境工具列與實體邊浮動列 ----------

    fn context_items(&self) -> Vec<Option<Item>> {
        let sel = &self.session.selection;
        let n = sel.len();
        let single = if n == 1 {
            self.session.doc.get(&sel[0])
        } else {
            None
        };
        let moving = self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale;
        let run = Ctx::Run;
        let mut v: Vec<Option<Item>> = Vec::new();

        if sel
            .iter()
            .all(|id| matches!(self.session.doc.get(id), Some(SceneNode::Sketch(_))))
        {
            if matches!(single, Some(SceneNode::Sketch(sk)) if sk.face_contours.is_some()) {
                v.push(Some(item(
                    "extrude",
                    "tool.ctx_extrude_face.label",
                    "tool.ctx_extrude_face.tip",
                    run(Act::Extrude),
                )));
                v.push(Some(item(
                    "sk-rect",
                    "tool.ctx_to_sketch.label",
                    "tool.ctx_to_sketch.tip",
                    Ctx::FaceToSketch,
                )));
            } else {
                v.push(Some(item(
                    "extrude",
                    "tool.ctx_extrude.label",
                    "tool.ctx_extrude.tip",
                    run(Act::Extrude),
                )));
                v.push(Some(item(
                    "revolve",
                    "tool.ctx_revolve.label",
                    "tool.ctx_revolve.tip",
                    run(Act::Revolve),
                )));
                v.push(Some(
                    item(
                        "sk-rect",
                        "tool.ctx_edit_sketch.label",
                        "tool.ctx_edit_sketch.tip",
                        Ctx::EditSketch,
                    )
                    .when(n == 1),
                ));
            }
            v.push(Some(
                item(
                    "move",
                    "tool.ctx_move.label",
                    "tool.ctx_move_sketch.tip",
                    run(Act::ToggleGizmo),
                )
                .active(moving),
            ));
            v.push(Some(
                item(
                    "smartscale",
                    "tool.ctx_smartscale.label",
                    "tool.ctx_smartscale_sketch.tip",
                    run(Act::SmartScale),
                )
                .when(n == 1)
                .active(matches!(
                    self.arrange,
                    Some(crate::arrange_ctrl::Arrange::Resize(_))
                )),
            ));
            v.push(Some(item(
                "scale",
                "tool.ctx_scale.label",
                "tool.ctx_scale.tip",
                run(Act::ScaleGizmo),
            )));
            if n >= 2 {
                v.push(Some(item(
                    "align",
                    "tool.ctx_align.label",
                    "tool.ctx_align.tip",
                    run(Act::Align),
                )));
                v.push(Some(item(
                    "group",
                    "tool.ctx_group.label",
                    "tool.ctx_group.tip",
                    run(Act::Group),
                )));
            }
            v.push(Some(item(
                "visibility",
                "tool.ctx_hide.label",
                "tool.ctx_hide_sketch.tip",
                run(Act::Hide),
            )));
            v.push(Some(item(
                "export",
                "tool.ctx_export.label",
                "tool.ctx_export.tip",
                Ctx::ExportMenu,
            )));
            v.push(None);
            v.push(Some(item(
                "copy",
                "tool.ctx_copy.label",
                "tool.ctx_copy.tip",
                run(Act::Duplicate),
            )));
            v.push(Some(item(
                "delete",
                "tool.ctx_delete.label",
                "tool.ctx_delete_sketch.tip",
                run(Act::Delete),
            )));
            return v;
        }

        let single_mesh = is_mesh_node(single);
        // 網格面不是 B-rep 面：面草圖／推拉／薄殼不適用，不顯示
        if !single_mesh
            && let Some(SubSelection::Faces {
                faces, last_planar, ..
            }) = &self.sub_sel
        {
            // 曲面／多面時灰掉但 tooltip 講明原因，不讓使用者猜
            let face_sketch_tip = if *last_planar {
                "tool.ctx_face_sketch.tip"
            } else {
                "tool.ctx_face_sketch.tip_curved"
            };
            let pushpull_ok = *last_planar && faces.len() == 1;
            let pushpull_tip = if pushpull_ok {
                "tool.ctx_pushpull.tip"
            } else {
                "tool.ctx_pushpull.tip_unavailable"
            };
            v.push(Some(
                item(
                    "sk-rect",
                    "tool.ctx_face_sketch.label",
                    face_sketch_tip,
                    Ctx::FaceSketch,
                )
                .when(*last_planar),
            ));
            v.push(Some(
                item(
                    "pushpull",
                    "tool.ctx_pushpull.label",
                    pushpull_tip,
                    run(Act::PushPull),
                )
                .when(pushpull_ok),
            ));
            v.push(Some(item(
                "shell",
                "tool.ctx_shell.label",
                "tool.ctx_shell.tip",
                run(Act::Shell),
            )));
            v.push(None);
        }
        if single_mesh {
            // 網格轉實體放情境列第一顆（緊鄰左側「網格」類型鈕）：這是網格
            // 唯一能變成可布林實體的入口，埋在匯出／3D 列印後面容易被忽略
            v.push(Some(item(
                "import",
                "tool.import.label",
                "tool.import.tip",
                run(Act::MeshToSolid),
            )));
            v.push(None);
        }
        v.push(Some(
            item(
                "move",
                "tool.ctx_move.label",
                "tool.ctx_move.tip",
                run(Act::ToggleGizmo),
            )
            .active(moving),
        ));
        v.push(Some(
            item(
                "smartscale",
                "tool.ctx_smartscale.label",
                "tool.ctx_smartscale.tip",
                run(Act::SmartScale),
            )
            .when(n == 1),
        ));
        v.push(Some(item(
            "scale",
            "tool.ctx_scale.label",
            "tool.ctx_scale.tip",
            run(Act::ScaleGizmo),
        )));
        if n >= 2 {
            v.push(Some(item(
                "align",
                "tool.ctx_align.label",
                "tool.ctx_align.tip",
                run(Act::Align),
            )));
        }
        v.push(Some(item(
            "visibility",
            "tool.ctx_hide.label",
            "tool.ctx_hide.tip",
            run(Act::Hide),
        )));
        v.push(Some(
            item(
                "material",
                "tool.ctx_material.label",
                "tool.ctx_material.tip",
                run(Act::Material),
            )
            .active(self.mat_picker.open),
        ));
        v.push(Some(item(
            "export",
            "tool.ctx_export.label",
            "tool.ctx_export.tip",
            Ctx::ExportMenu,
        )));
        v.push(Some(item(
            "print3d",
            "tool.ctx_export_3mf.label",
            "tool.ctx_export_3mf.tip",
            run(Act::Export3mf),
        )));
        v.push(None);
        v.push(Some(item(
            "snap",
            "tool.ctx_snap.label",
            "tool.ctx_snap.tip",
            run(Act::Snap),
        )));
        if n >= 2 {
            v.push(Some(item(
                "union",
                "tool.ctx_union.label",
                "tool.ctx_union.tip",
                run(Act::Boolean(geom::BoolOp::Union)),
            )));
            v.push(Some(item(
                "cut",
                "tool.ctx_cut.label",
                "tool.ctx_cut.tip",
                run(Act::Boolean(geom::BoolOp::Cut)),
            )));
            v.push(Some(item(
                "common",
                "tool.ctx_common.label",
                "tool.ctx_common.tip",
                run(Act::Boolean(geom::BoolOp::Common)),
            )));
            v.push(Some(item(
                "group",
                "tool.ctx_group.label",
                "tool.ctx_group.tip",
                run(Act::Group),
            )));
        }
        if matches!(single, Some(SceneNode::Group(_))) {
            v.push(Some(item(
                "ungroup",
                "tool.ctx_ungroup.label",
                "tool.ctx_ungroup.tip",
                run(Act::Ungroup),
            )));
        }
        // 變零件（原物件樹實體列「納入零件庫」，0.20.5 移到下方情境工具列）：
        // 只在單選一般實體時出現。組裝 proto 不是可選取節點（一個組裝可有多個
        // proto，情境列無法指明哪一個），proto 列的納入入口保留在組裝樹；
        // 已是零件、群組不能整組納入，都不顯示。零件編輯中也不顯示
        // （編輯場景的實體存回走上方橫幅，不能再納入一次）。
        if make_part_target(single, self.session.part_editing().is_some()).is_some() {
            v.push(Some(item(
                "make-part",
                "tool.ctx_make_part.label",
                "tool.ctx_make_part.tip",
                Ctx::MakePart,
            )));
        } else if n == 1
            && self.session.part_editing().is_none()
            && self.session.shared_hole_editing().is_none()
        {
            // 網格／群組／零件／組裝不能直接變零件：入口常駐灰顯，
            // tooltip 講明要先做什麼（網格先用情境列第一顆「網格轉實體」
            // 轉成實體、組裝 proto 在樹列納入），不要整顆消失讓人找不到。
            let tip = if single_mesh {
                "tool.ctx_make_part.tip_mesh"
            } else {
                "tool.ctx_make_part.tip_not_solid"
            };
            v.push(Some(
                item("make-part", "tool.ctx_make_part.label", tip, Ctx::MakePart).when(false),
            ));
        }
        v.push(Some(item(
            "copy",
            "tool.ctx_copy.label",
            "tool.ctx_copy.tip",
            run(Act::Duplicate),
        )));
        v.push(Some(item(
            "delete",
            "tool.ctx_delete.label",
            "tool.ctx_delete_body.tip",
            run(Act::Delete),
        )));
        v
    }

    fn context_bar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if self.session.selection.is_empty()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
            || self.panels.place.is_some()
            || self.arrange.is_some()
            || self.chrome.nav.is_some()
            || self.scale_panel_open()
        {
            return;
        }
        // 網格體的邊／頂點子選取不導去邊浮動列：STL 三角邊密集，
        // 點網格幾乎必命中邊／頂點，導過去下方情境功能表就不見了
        let single_mesh = matches!(self.session.selection.as_slice(), [id]
            if is_mesh_node(self.session.doc.get(id)));
        if !single_mesh
            && matches!(
                self.sub_sel,
                Some(SubSelection::Edges { .. } | SubSelection::Vertex { .. })
            )
        {
            self.edge_bar_ui(ctx, icons, stage);
            return;
        }
        let items = self.context_items();
        let n = self.session.selection.len();
        let (type_icon, type_label, name) = match self.session.doc.get(&self.session.selection[0]) {
            Some(node) if n == 1 => {
                let (i, l) = node_icon(node, &self.i18n);
                (i, l.to_owned(), node_label(node, &self.i18n))
            }
            _ => (
                "multi",
                self.i18n
                    .t_args("panel.sel.count", &[("count", &n.to_string())]),
                self.i18n
                    .t_args("panel.sel.count", &[("count", &n.to_string())]),
            ),
        };
        let m = bar_metrics(stage.width());
        let sep_h = m.tile_icon + m.font_size + 10.0;
        // 估總寬：超過可用寬就換行（窄寬手機兩列全可見，不裁切）
        let avail = (stage.width() - 20.0).max(200.0);
        let mut total = est_tile_width(&type_label, m.type_min_width, m.font_size) + 8.0;
        for it in &items {
            total += match it {
                Some(it) => {
                    est_tile_width(self.i18n.t(it.label), m.tile_min_width, m.font_size) + 1.0
                }
                None => 8.0,
            };
        }
        let wrap = total > avail;
        let mut fired = None;
        egui::Area::new(Id::unique("context_bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(stage.center().x, stage.bottom() - 16.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::same(3))
                    .show(ui, |ui| {
                        if wrap {
                            ui.set_max_width(avail);
                        }
                        let mut draw = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing = vec2(1.0, 2.0);
                            let type_tile = Tile {
                                icon: type_icon,
                                label: &type_label,
                                caret: false,
                                active: false,
                                enabled: true,
                                icon_size: m.type_icon,
                                min_width: m.type_min_width,
                                font_size: m.font_size,
                            };
                            if tool_tile(ui, icons, type_tile)
                                .on_hover_text(
                                    self.i18n.t_args("panel.sel.tip", &[("name", &name)]),
                                )
                                .clicked()
                            {
                                fired = Some((Ctx::Run(Act::Exploded), Rect::NOTHING));
                            }
                            group_separator(ui, sep_h);
                            for it in &items {
                                let Some(it) = it else {
                                    group_separator(ui, sep_h);
                                    continue;
                                };
                                let tile = Tile {
                                    icon: it.icon,
                                    label: self.i18n.t(it.label),
                                    caret: false,
                                    active: it.active,
                                    enabled: it.enabled,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width,
                                    font_size: m.font_size,
                                };
                                let r =
                                    tool_tile(ui, icons, tile).on_hover_text(self.i18n.t(it.tip));
                                if r.clicked() {
                                    fired = Some((it.act, r.rect));
                                }
                            }
                        };
                        if wrap {
                            ui.horizontal_wrapped(&mut draw);
                        } else {
                            ui.horizontal(&mut draw);
                        }
                    });
            });
        let Some((act, rect)) = fired else { return };
        match act {
            // 顏色快選以外的指令沿用上方工具列的執行入口
            Ctx::Run(a) => self.run_act(a, rect, ctx),
            Ctx::ExportMenu => self
                .chrome
                .open_menu(Menu::Export, pos2(rect.left(), rect.top() - 76.0)),
            Ctx::EditSketch => {
                if let Some(id) = self.session.selection.first().cloned() {
                    self.enter_sketch_by_id(&id, ctx.input(|i| i.time));
                }
            }
            Ctx::FaceSketch => self.start_new_sketch(ctx.input(|i| i.time)),
            Ctx::FaceToSketch => self.face_to_sketch(),
            Ctx::MakePart => {
                let single = match self.session.selection.as_slice() {
                    [id] => self.session.doc.get(id),
                    _ => None,
                };
                if let Some(solid_id) =
                    make_part_target(single, self.session.part_editing().is_some())
                {
                    let solid_id = solid_id.to_owned();
                    self.open_add_solid_part_dialog(solid_id);
                }
            }
        }
    }

    fn edge_bar_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let (anchor, tag, has_edges) = match &self.sub_sel {
            Some(SubSelection::Edges { edges, points, .. }) => (
                points
                    .last()
                    .map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)),
                self.i18n.t_args(
                    "panel.sel.edge_count",
                    &[("count", &edges.len().to_string())],
                ),
                !edges.is_empty(),
            ),
            Some(SubSelection::Vertex { point, .. }) => (
                Some(*point),
                self.i18n.t_args(
                    "panel.sel.point",
                    &[
                        ("x", &format!("{:.2}", point.x)),
                        ("y", &format!("{:.2}", point.y)),
                        ("z", &format!("{:.2}", point.z)),
                    ],
                ),
                false,
            ),
            _ => return,
        };
        let Some(screen) = anchor.and_then(|a| {
            self.camera
                .world_to_screen(a, stage.width(), stage.height())
        }) else {
            return;
        };
        let m = bar_metrics(stage.width());
        let sep_h = m.tile_icon + m.font_size + 10.0;
        // 標籤＋7 顆 tile＋2 分隔線估總寬，窄寬同樣縮 tile＋換行
        let avail = (stage.width() - 20.0).max(200.0);
        let total = est_tile_width(&tag, 0.0, 11.0) + 16.0 + 7.0 * (m.tile_min_width + 14.0);
        let wrap = total > avail;
        let mut fired = None;
        egui::Area::new(Id::unique("edge_bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(stage.min + vec2(screen[0], screen[1] - 22.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame()
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        if wrap {
                            ui.set_max_width(avail);
                        }
                        let mut draw = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                            ui.label(RichText::new(&tag).size(11.0).strong().color(TITLE));
                            group_separator(ui, sep_h);
                            for (icon, label, tip, act) in [
                                (
                                    "edgetweak",
                                    "tool.ctx_edgetweak.label",
                                    "tool.ctx_edgetweak.tip",
                                    Act::EdgeTweak,
                                ),
                                (
                                    "fillet",
                                    "tool.ctx_fillet.label",
                                    "tool.ctx_fillet.tip",
                                    Act::Fillet,
                                ),
                                (
                                    "chamfer",
                                    "tool.ctx_chamfer.label",
                                    "tool.ctx_chamfer.tip",
                                    Act::Chamfer,
                                ),
                            ] {
                                // 端點選取只能微調拉伸；圓角／倒角需要選邊
                                let enabled = has_edges || act == Act::EdgeTweak;
                                let tile = Tile {
                                    icon,
                                    label: self.i18n.t(label),
                                    caret: false,
                                    active: false,
                                    enabled,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width + 4.0,
                                    font_size: m.font_size,
                                };
                                let r = tool_tile(ui, icons, tile).on_hover_text(self.i18n.t(tip));
                                if r.clicked() {
                                    fired = Some((act, r.rect));
                                }
                            }
                            // 邊／端點浮動列取代下方情境列期間，常用物體操作
                            // 也要在這裡找得到，不必先 Esc 取消邊選取
                            group_separator(ui, sep_h);
                            for (icon, label, tip, act) in [
                                (
                                    "move",
                                    "tool.ctx_move.label",
                                    "tool.ctx_move.tip",
                                    Act::ToggleGizmo,
                                ),
                                (
                                    "visibility",
                                    "tool.ctx_hide.label",
                                    "tool.ctx_hide.tip",
                                    Act::Hide,
                                ),
                                (
                                    "copy",
                                    "tool.ctx_copy.label",
                                    "tool.ctx_copy.tip",
                                    Act::Duplicate,
                                ),
                                (
                                    "delete",
                                    "tool.ctx_delete.label",
                                    "tool.ctx_delete_body.tip",
                                    Act::Delete,
                                ),
                            ] {
                                let tile = Tile {
                                    icon,
                                    label: self.i18n.t(label),
                                    caret: false,
                                    active: false,
                                    enabled: true,
                                    icon_size: m.tile_icon,
                                    min_width: m.tile_min_width + 4.0,
                                    font_size: m.font_size,
                                };
                                let r = tool_tile(ui, icons, tile).on_hover_text(self.i18n.t(tip));
                                if r.clicked() {
                                    fired = Some((act, r.rect));
                                }
                            }
                        };
                        if wrap {
                            ui.horizontal_wrapped(&mut draw);
                        } else {
                            ui.horizontal(&mut draw);
                        }
                    });
            });
        if let Some((act, rect)) = fired {
            self.run_act(act, rect, ctx);
        }
    }

    // ---------- 狀態列與訊息 ----------

    fn status_hint(&self) -> String {
        if let Some(a) = self.input.armed {
            return self.i18n.t_args(
                "panel.hint.cancel_suffix",
                &[("prompt", a.prompt(&self.i18n))],
            );
        }
        if let Some(h) = self.input.drag_status(&self.i18n) {
            return h;
        }
        if let Some(h) = self.arrange_status_hint() {
            return h.into();
        }
        if let Some(p) = &self.panels.place {
            return self.i18n.t_args(
                "panel.hint.place_size",
                &[("name", self.i18n.t(p.kind.label_key()))],
            );
        }
        if let Some(ss) = &self.sketch_session {
            // v0.24：草圖模式的狀態列顯示約束診斷（自由度、衝突），跟工具列的狀態同一份快取。
            let mut hint = self.i18n.t("panel.hint.sketch").to_string();
            if let Some(d) = ss.diagnosis() {
                let text = if !d.conflicting.is_empty() {
                    self.i18n.t_args(
                        "panel.sketch.status_conflict",
                        &[("count", &d.conflicting.len().to_string())],
                    )
                } else if d.dof == 0 {
                    self.i18n.t("panel.sketch.status_defined").to_owned()
                } else {
                    self.i18n
                        .t_args("panel.sketch.status_dof", &[("count", &d.dof.to_string())])
                };
                hint.push_str(" | ");
                hint.push_str(&text);
            }
            return hint;
        }
        if let Some(fs) = &self.feature_session {
            return match fs.kind {
                FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                    self.i18n.t("panel.hint.extrude")
                }
                FeatureKind::RevolveSketch { .. } => self.i18n.t("panel.hint.revolve"),
                FeatureKind::Fillet { .. } => self.i18n.t("panel.hint.fillet"),
                FeatureKind::Chamfer { .. } => self.i18n.t("panel.hint.chamfer"),
                FeatureKind::Shell { .. } => self.i18n.t("panel.hint.shell"),
                FeatureKind::EdgeTweak { .. } => self.i18n.t("panel.hint.edgetweak"),
                FeatureKind::TextExtrude { .. } => self.i18n.t("panel.hint.text"),
            }
            .into();
        }
        if let Some(nav) = self.chrome.nav {
            return match nav {
                NavMode::Orbit => self.i18n.t("panel.hint.nav_orbit"),
                NavMode::Pan => self.i18n.t("panel.hint.nav_pan"),
                NavMode::Zoom => self.i18n.t("panel.hint.nav_zoom"),
            }
            .into();
        }
        if self.scale_panel_open() {
            return self.i18n.t("panel.hint.scale").into();
        }
        match &self.sub_sel {
            Some(SubSelection::Edges { .. }) => {
                return self.i18n.t("panel.hint.edge_selected").into();
            }
            Some(SubSelection::Vertex { .. }) => {
                return self.i18n.t("panel.hint.vertex_selected").into();
            }
            _ => {}
        }
        if self.session.selection.is_empty() {
            self.i18n.t("panel.hint.idle").into()
        } else if matches!(self.session.selection.as_slice(), [id] if matches!(self.session.doc.get(id), Some(SceneNode::Sketch(_))))
        {
            // 選到草圖（未進編輯）就講清楚端點修改在哪，免得只看到智慧縮放。
            self.i18n.t("panel.hint.sketch_selected").into()
        } else if self.gizmo.enabled {
            self.i18n.t("panel.hint.gizmo").into()
        } else {
            self.i18n.t("panel.hint.context").into()
        }
    }

    pub(crate) fn status_bar_ui(&mut self, ui: &mut Ui) {
        let hint = self.status_hint();
        let sel = &self.session.selection;
        let sel_text = if sel.is_empty() {
            self.i18n.t_args(
                "panel.status.count",
                &[("count", &self.session.doc.nodes.len().to_string())],
            )
        } else {
            let names: Vec<String> = sel
                .iter()
                .filter_map(|id| self.session.doc.get(id))
                .map(|n| node_label(n, &self.i18n))
                .collect();
            let name = if names.len() > 2 {
                self.i18n
                    .t_args("panel.sel.count", &[("count", &names.len().to_string())])
            } else {
                names.join(self.i18n.t("msg.sel.name_sep"))
            };
            match self.bbox_for_ids(Some(sel)) {
                Some(b) => self.i18n.t_args(
                    "panel.status.selected_size",
                    &[
                        ("name", &name),
                        ("x", &self.unit().format_mm(b.max[0] - b.min[0])),
                        ("y", &self.unit().format_mm(b.max[1] - b.min[1])),
                        ("z", &self.unit().format_mm(b.max[2] - b.min[2])),
                        ("unit", self.unit().code()),
                    ],
                ),
                None => self
                    .i18n
                    .t_args("panel.status.selected", &[("name", &name)]),
            }
        };
        let busy = self.worker.is_busy();
        let units = self.i18n.t_args(
            "panel.status.line",
            &[
                (
                    "snap",
                    if self.snap_cfg.enabled {
                        self.i18n.t("panel.status.on")
                    } else {
                        self.i18n.t("panel.status.off")
                    },
                ),
                (
                    "busy",
                    if busy {
                        self.i18n.t("panel.status.busy")
                    } else {
                        self.i18n.t("panel.status.ready")
                    },
                ),
            ],
        );
        let frame = egui::Frame::NONE
            .fill(Color32::from_rgb(228, 234, 241))
            .inner_margin(Margin::symmetric(10, 4));
        let current_unit = self.unit();
        let unit_tip = self.i18n.t("panel.unit.tip").to_owned();
        let metric = self.i18n.t("panel.unit.metric").to_owned();
        let imperial = self.i18n.t("panel.unit.imperial").to_owned();
        let web = self.i18n.t("panel.unit.web").to_owned();
        let mut picked_unit: Option<LengthUnit> = None;
        let view_tip = self.i18n.t("menu.display.view_tip").to_owned();
        let view_label = self
            .i18n
            .t(match self.display_mode {
                DisplayMode::RenderPreview => "menu.display.render_preview",
                DisplayMode::Wire => "menu.display.wire",
                DisplayMode::Shaded => "menu.display.shaded",
                DisplayMode::ShadedEdges => "menu.display.general",
            })
            .to_owned();
        let view_general = self.i18n.t("menu.display.general").to_owned();
        let view_render = self.i18n.t("menu.display.render_preview").to_owned();
        let view_wire = self.i18n.t("menu.display.wire").to_owned();
        let mut picked_view: Option<DisplayMode> = None;
        // 手機窄寬：優先保留單位按鈕（最右側）與提示，隱藏吸附/核心狀態
        // 與選取尺寸文字，避免單位按鈕被擠出畫面或點不到。
        let narrow = ui.available_width() < 640.0;
        egui::Panel::bottom("statusbar")
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if narrow { 8.0 } else { 16.0 };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let muted = Color32::from_rgb(91, 107, 125);
                        // 單位按鈕常駐狀態列右側、直接顯示目前單位（0.26.0）；
                        // 只顯示代號控制寬度，不擠掉既有項目，手機也可點。
                        egui::ComboBox::from_id_salt("unit_menu")
                            .selected_text(current_unit.code())
                            .width(if narrow { 68.0 } else { 56.0 })
                            .show_ui(ui, |ui| {
                                ui.label(RichText::new(&metric).size(11.0).color(muted));
                                for u in [
                                    LengthUnit::Mm,
                                    LengthUnit::Cm,
                                    LengthUnit::M,
                                    LengthUnit::Km,
                                ] {
                                    if ui.selectable_label(u == current_unit, u.code()).clicked() {
                                        picked_unit = Some(u);
                                    }
                                }
                                ui.separator();
                                ui.label(RichText::new(&imperial).size(11.0).color(muted));
                                for u in [LengthUnit::In, LengthUnit::Ft, LengthUnit::Mi] {
                                    if ui.selectable_label(u == current_unit, u.code()).clicked() {
                                        picked_unit = Some(u);
                                    }
                                }
                                ui.separator();
                                if ui
                                    .selectable_label(current_unit == LengthUnit::M, &web)
                                    .clicked()
                                {
                                    picked_unit = Some(LengthUnit::M);
                                }
                            })
                            .response
                            .on_hover_text(&unit_tip);
                        // 視圖切換常駐狀態列（0.3）：一般／渲染預覽／線框一鍵切，
                        // 舊顯示選單（含只有實體）保留不消失。
                        egui::ComboBox::from_id_salt("view_mode_menu")
                            .selected_text(view_label)
                            .width(if narrow { 76.0 } else { 92.0 })
                            .show_ui(ui, |ui| {
                                for (label, mode) in [
                                    (&view_general, DisplayMode::ShadedEdges),
                                    (&view_render, DisplayMode::RenderPreview),
                                    (&view_wire, DisplayMode::Wire),
                                ] {
                                    if ui
                                        .selectable_label(self.display_mode == mode, label)
                                        .clicked()
                                    {
                                        picked_view = Some(mode);
                                    }
                                }
                            })
                            .response
                            .on_hover_text(&view_tip);
                        if !narrow {
                            ui.label(RichText::new(units).size(12.0).color(muted));
                            ui.label(RichText::new(sel_text).size(12.0).color(TITLE));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(hint)
                                        .size(12.0)
                                        .color(Color32::from_rgb(58, 74, 92)),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        if let Some(u) = picked_unit {
            self.set_display_unit(u);
        }
        if let Some(mode) = picked_view {
            self.display_mode = mode;
        }
    }

    fn toast_ui(&mut self, ctx: &Context, stage: Rect) {
        let Some((msg, error, at)) = &self.panels.toast else {
            return;
        };
        let life = Duration::from_millis(if *error { 4500 } else { 2600 });
        let Some(left) = life.checked_sub(at.elapsed()) else {
            self.panels.toast = None;
            return;
        };
        let fill = if *error {
            Color32::from_rgba_unmultiplied(176, 46, 32, 242)
        } else {
            Color32::from_rgba_unmultiplied(33, 47, 62, 235)
        };
        egui::Area::new(Id::unique("toast"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(stage.center().x, stage.top() + 16.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(fill)
                    .corner_radius(6.0)
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(msg).color(Color32::WHITE)).extend());
                    });
            });
        ctx.request_repaint_after(left);
    }

    /// 畫面下方的所有浮動控制項。
    pub(crate) fn bottom_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        // 進入草圖或特徵編輯時結束放置
        if self.sketch_session.is_some()
            || self.feature_session.is_some()
            || !self.session.selection.is_empty()
        {
            self.cancel_place();
        }
        self.place_panel_ui(ctx, icons, stage);
        self.scale_panel_ui(ctx, icons, stage);
        self.context_bar_ui(ctx, icons, stage);
        self.arrange_panel_ui(ctx, icons, stage);
        self.toast_ui(ctx, stage);
    }
}

/// 螺紋的規格、牙型、旋向與導角選項；套用規格時回傳 true。
fn thread_options(ui: &mut Ui, i18n: &I18n, params: &mut BTreeMap<String, f64>) -> bool {
    let get = |p: &BTreeMap<String, f64>, k: &str| p.get(k).copied().unwrap_or(0.0);
    let (d, pitch, mut profile) = (
        get(params, "d"),
        get(params, "pitch"),
        get(params, "profile"),
    );
    let current = THREAD_PRESETS
        .iter()
        .find(|p| {
            (p.nominal_diameter - d).abs() < 1e-3
                && (p.pitch - pitch).abs() < 1e-3
                && p.profile.external_param() == profile
        })
        .map_or(i18n.t("panel.thread.custom"), |p| p.label);
    let mut picked = None;
    egui::ComboBox::from_id_salt("thread_preset")
        .selected_text(current)
        .show_ui(ui, |ui| {
            for p in THREAD_PRESETS {
                if ui.selectable_label(current == p.label, p.label).clicked() {
                    picked = Some(p);
                }
            }
        });
    egui::ComboBox::from_id_salt("thread_profile")
        .selected_text(if profile == 1.0 {
            i18n.t("panel.thread.trapezoid")
        } else {
            i18n.t("panel.thread.triangle")
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut profile, 0.0, i18n.t("panel.thread.triangle"));
            ui.selectable_value(&mut profile, 1.0, i18n.t("panel.thread.trapezoid"));
        });
    params.insert("profile".into(), profile);
    let mut hand = if get(params, "hand") < 0.0 { -1.0 } else { 1.0 };
    egui::ComboBox::from_id_salt("thread_hand")
        .selected_text(if hand < 0.0 {
            i18n.t("panel.thread.left")
        } else {
            i18n.t("panel.thread.right")
        })
        .width(52.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut hand, 1.0, i18n.t("panel.thread.right"));
            ui.selectable_value(&mut hand, -1.0, i18n.t("panel.thread.left"));
        });
    params.insert("hand".into(), hand);
    let mut lead = get(params, "leadIn") != 0.0;
    ui.checkbox(&mut lead, i18n.t("panel.thread.lead"));
    params.insert("leadIn".into(), if lead { 1.0 } else { 0.0 });
    if let Some(p) = picked {
        params.insert("d".into(), p.nominal_diameter);
        params.insert("pitch".into(), p.pitch);
        params.insert("profile".into(), p.profile.external_param());
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_metrics_shrink_on_narrow_stage() {
        // 桌機維持原尺寸；窄寬逐級縮 tile／icon／字體
        let wide = bar_metrics(1280.0);
        assert_eq!(
            (wide.tile_min_width, wide.tile_icon, wide.font_size),
            (44.0, 24.0, 12.0)
        );
        let mid = bar_metrics(600.0);
        assert!(mid.tile_min_width < wide.tile_min_width && mid.font_size < wide.font_size);
        let phone = bar_metrics(390.0);
        assert!(phone.tile_min_width < mid.tile_min_width && phone.tile_icon < mid.tile_icon);
        // 手機寬：14 顆 tile 估寬超過可用寬（觸發換行），兩列塞得下
        let total = 14.0 * est_tile_width("匯出3MF", phone.tile_min_width, phone.font_size);
        assert!(
            total > 390.0 - 20.0 && total <= 2.0 * (390.0 - 20.0),
            "total={total}"
        );
        // 桌機寬：同樣顆數不需換行
        let total_wide = 14.0 * est_tile_width("匯出3MF", wide.tile_min_width, wide.font_size);
        assert!(total_wide <= 1280.0 - 20.0);
    }

    #[test]
    fn placement_aligns_up_axis_to_normal() {
        for n in [
            DVec3::Z,
            -DVec3::Z,
            DVec3::X,
            DVec3::new(1.0, 1.0, 0.5).normalize(),
        ] {
            let t = placement_transform(DVec3::new(1.2, 2.7, 3.0), n, 1.0);
            let up = DQuat::from_array(t.q) * DVec3::Z;
            assert!((up - n).length() < 1e-9, "{n:?} -> {up:?}");
        }
        assert_eq!(
            placement_transform(DVec3::new(1.2, 2.7, 0.0), DVec3::Z, 1.0).p,
            [1.0, 3.0, 0.0]
        );
    }

    #[test]
    fn make_part_only_for_single_solid_outside_part_edit() {
        let solid = SceneNode::Solid(doc::SolidNode {
            id: "s1".into(),
            name: "方塊 1".into(),
            auto: None,
            t: Transform::default(),
            geom: Geom::Prim {
                kind: PrimKind::Box,
                params: Default::default(),
            },
            color: "#8aa4c2".into(),
            mat: None,
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
        });
        assert_eq!(make_part_target(Some(&solid), false), Some("s1"));
        // 零件編輯中的實體不能再納入一次
        assert_eq!(make_part_target(Some(&solid), true), None);
        // 多選／未選（single 為 None）不顯示
        assert_eq!(make_part_target(None, false), None);
        let group = SceneNode::Group(doc::GroupNode {
            id: "g1".into(),
            name: "群組".into(),
            auto: None,
            t: Transform::default(),
            children: vec![],
            hidden: false,
        });
        assert_eq!(
            make_part_target(Some(&group), false),
            None,
            "群組不能整組變零件"
        );
        let instance = SceneNode::Instance(doc::InstanceNode {
            id: "i1".into(),
            name: "零件".into(),
            auto: None,
            t: Transform::default(),
            part_id: "p1".into(),
            color: None,
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
            explode_dir: None,
            explode_dist: None,
        });
        assert_eq!(
            make_part_target(Some(&instance), false),
            None,
            "已是零件不能再變零件"
        );
    }

    #[test]
    fn mesh_node_detected_for_context_bar() {
        let mesh = SceneNode::Solid(doc::SolidNode {
            id: "m1".into(),
            name: "Mad_Hellbender_baseless_0".into(),
            auto: None,
            t: Transform::default(),
            geom: Geom::Mesh {
                data: String::new(),
                hash: "h".into(),
                name: None,
                uv: None,
            },
            color: "#8aa4c2".into(),
            mat: None,
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
        });
        assert!(is_mesh_node(Some(&mesh)), "STL 網格體要走下方情境功能表");
        assert!(!is_mesh_node(None));
        // 網格不能直接變零件：情境列「變零件」灰顯不可點，先網格轉實體
        assert_eq!(
            make_part_target(Some(&mesh), false),
            None,
            "網格變零件不可點"
        );
    }
}
