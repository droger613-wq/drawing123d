//! P3-B 參數化 B-rep 特徵工作流程（擠出、旋轉、推拉面、圓角、倒角、抽殼、微調邊、3D 文字與即時預覽）。

use i18n::I18n;
use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use crate::platform;
use geom::text::text_contours;
use geom::{Axis3D, LengthUnit, Transform, Vec2, Vec3};
use glam::{DMat4, DVec3, Vec3 as GVec3};
use session::{Command, FeatureBoolMode, Session, ShellDir};
use std::sync::Arc;
use ui_kit::{num_field_length, num_field_unit, toolbar_button, LIGHT_CAD};
use viewport::gizmo::gizmo_line_param;
use viewport::Camera;
use viewport_egui::DimOverlay;
use viewport_gpu::{FeatureArrowDraw, AXIS_COLORS};

/// 世界軸方向（微調邊緣箭頭與面板 ΔX/ΔY/ΔZ 同語義，都是世界座標位移）。
const AXIS_DIRS: [GVec3; 3] = [GVec3::X, GVec3::Y, GVec3::Z];

/// 字型的顯示名稱：中文字型名跟著介面語系，英文字型名（Arial 等）與
/// 使用者載入的字型原樣顯示檔名。
fn font_label(i: usize, i18n: &I18n) -> String {
    let fonts = platform::text_fonts();
    let Some(f) = fonts.get(i).or_else(|| fonts.first()) else {
        return i18n.t("panel.font.builtin").to_owned();
    };
    match f.file.as_str() {
        "msjh.ttc" => i18n.t("panel.font.jhenghei").to_owned(),
        "msjhbd.ttc" => i18n.t("panel.font.jhenghei_bold").to_owned(),
        "kaiu.ttf" => i18n.t("panel.font.kai").to_owned(),
        _ => f.label.clone().unwrap_or_else(|| i18n.t("panel.font.builtin").to_owned()),
    }
}

/// 預設字高上限（mm）：大面或無 host 面時維持舊預設，不因面大就放大。
pub const TEXT_HEIGHT_DEFAULT: f64 = 20.0;

/// 依 host 面尺寸估算預設字高，避免預設 20mm 在小面上爆版。
/// 以字串寬度估算為主：全形字寬約 1.0×字高、半形約 0.6×字高，
/// 目標讓整串文字約佔面寬 85%；同時不超過面高 60%，且不超過舊預設 20mm。
/// `face_w`／`face_h` 為文字座標系下沿文字方向／垂直方向的面尺寸（mm）。
pub fn suggested_text_height(face_w: f64, face_h: f64, text: &str) -> f64 {
    let units: f64 = text
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if is_wide_char(c) { 1.0 } else { 0.6 })
        .sum();
    if !(face_w > 0.0) || !(face_h > 0.0) || units <= 0.0 {
        return TEXT_HEIGHT_DEFAULT;
    }
    let by_width = face_w * 0.85 / units;
    let by_height = face_h * 0.6;
    by_width.min(by_height).min(TEXT_HEIGHT_DEFAULT).max(0.6)
}

fn is_wide_char(c: char) -> bool {
    // 粗略全形判斷：CJK、全形標點與假名／諺文（估算字寬用，不需精確）
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0x20000..=0x2FA1F)
}

/// 面包圍盒在文字座標系（`frame` 的 X／Y 軸）下的寬／高（mm）。
/// 包圍盒是世界軸對齊的，斜面時以投影範圍估算（略偏大，可接受）。
pub fn face_text_span(face_min: GVec3, face_max: GVec3, frame: DMat4) -> (f64, f64) {
    let span = (face_max - face_min).abs();
    let extent = |axis: DVec3| {
        let a = axis.normalize_or_zero();
        f64::from(span.x) * a.x.abs() + f64::from(span.y) * a.y.abs() + f64::from(span.z) * a.z.abs()
    };
    (extent(frame.x_axis.truncate()), extent(frame.y_axis.truncate()))
}

/// 旋轉成形軸向選項。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevolveAxisMode {
    SketchY,
    SketchX,
    CustomEdge,
}

impl RevolveAxisMode {
    pub fn label(self, i18n: &I18n) -> &str {
        match self {
            Self::SketchY => i18n.t("panel.feature.axis_sketch_y"),
            Self::SketchX => i18n.t("panel.feature.axis_sketch_x"),
            Self::CustomEdge => i18n.t("panel.feature.axis_custom_edge"),
        }
    }
}

/// 進行中的特徵操作類型。
#[derive(Clone, Debug)]
pub enum FeatureKind {
    ExtrudeSketch {
        sketch_id: String,
        point: Vec2,
        anchor_world: GVec3,
        normal_world: GVec3,
    },
    /// 把草圖的線拉成面；`lines` 是空的代表全部。
    ExtrudeLines {
        sketch_id: String,
        lines: Vec<String>,
        anchor_world: GVec3,
        normal_world: GVec3,
    },
    RevolveSketch {
        sketch_id: String,
        point: Vec2,
        sketch_world: DMat4,
        custom_axis: Option<Axis3D>,
    },
    FaceExtrude {
        solid_id: String,
        face: u32,
        anchor_world: GVec3,
        normal_world: GVec3,
    },
    Fillet {
        solid_id: String,
        edges: Vec<u32>,
        anchor_world: GVec3,
    },
    Chamfer {
        solid_id: String,
        edges: Vec<u32>,
        anchor_world: GVec3,
    },
    Shell {
        solid_id: String,
        faces: Vec<u32>,
        anchor_world: GVec3,
        normal_world: GVec3,
    },
    EdgeTweak {
        solid_id: String,
        edges: Vec<u32>,
        /// 要移動的頂點（實體局部座標）；邊選取時為空，
        /// 核心會移動所選邊的全部端點。
        points: Vec<Vec3>,
        anchor_world: GVec3,
        /// 實體的世界矩陣：面板 ΔX/ΔY/ΔZ 與拖拉箭頭是世界座標位移，
        /// 送交 Command 前換算回實體局部座標。
        world: DMat4,
    },
    TextExtrude {
        t: Transform,
        host_id: Option<String>,
        anchor_world: GVec3,
        normal_world: GVec3,
    },
}

fn enter_pressed(ui: &Ui, resp: &egui::Response) -> bool {
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn main_field(ui: &Ui, resp: &egui::Response, buf: &str, focus: &mut bool, entered: &mut bool) {
    if std::mem::take(focus) {
        ui_kit::focus_field(ui.ctx(), resp, buf.chars().count(), false);
    }
    *entered |= enter_pressed(ui, resp);
}

/// 特徵預覽與驗證結果行動。
pub enum FeaturePanelAction {
    None,
    Changed,
    Apply,
    Cancel,
    /// 文字面板「載入字型檔」：由主程式開選檔（桌面 rfd／WASM picker）。
    LoadFont,
}

/// 進行中的參數化特徵編輯狀態。
pub struct FeatureSession {
    pub kind: FeatureKind,
    pub dist: f64,
    pub draft: f64,
    /// 擠出線段時連同相接的線。
    pub connected: bool,
    pub angle_deg: f64,
    pub axis_mode: RevolveAxisMode,
    /// 旋轉成形選軸時滑鼠下可當軸的直線（世界座標兩端點）。
    pub axis_hover: Option<(GVec3, GVec3)>,
    pub radius: f64,
    pub thickness: f64,
    pub shell_dir: ShellDir,
    pub bool_mode: FeatureBoolMode,
    pub tweak_delta: Vec3,
    pub dist_buf: String,
    pub draft_buf: String,
    pub angle_buf: String,
    pub radius_buf: String,
    pub thick_buf: String,
    pub tweak_bufs: [String; 3],
    pub text_buf: String,
    pub text_size_buf: String,
    /// 字高數值（mm）；buffer 為顯示單位字串，單位切換時由此重填。
    pub text_size: f64,
    /// 目前顯示單位（0.26.0）：buffer 皆為此單位字串，數值欄位永遠是 mm。
    pub unit: LengthUnit,
    /// 字高仍是依面尺寸自動估算的預設值；使用者改過字高欄後為 `false`，
    /// 之後再點面移位不再覆寫字高。
    pub text_size_auto: bool,
    /// `platform::text_fonts()` 的索引。
    pub text_font: usize,
    /// 懸停中的箭頭索引（微調邊緣時即軸編號 0=X、1=Y、2=Z；單支箭頭為 0）。
    pub arrow_hovered: Option<usize>,
    pub arrow_dragging: bool,
    /// 拖拉中的世界軸（微調邊緣專用；其他特徵單支箭頭為 `None`）。
    pub drag_axis: Option<usize>,
    drag_start_t: f32,
    drag_start_val: f64,
    pub preview_sig: String,
    pub preview_req_id: Option<u64>,
    pub verify_req_id: Option<u64>,
    pub err_msg: Option<String>,
    /// 草圖擠出差集一起切的其他實體，送預覽與套用前更新。
    pub through: Vec<String>,
    /// 直接打數字時，下一次繪製面板讓主要數值欄取得焦點。
    pub focus_main: bool,
}

impl FeatureSession {
    pub fn new(kind: FeatureKind) -> Self {
        let mut s = Self {
            kind,
            dist: 20.0,
            draft: 0.0,
            connected: false,
            angle_deg: 360.0,
            axis_mode: RevolveAxisMode::SketchY,
            axis_hover: None,
            radius: 2.0,
            thickness: 2.0,
            shell_dir: ShellDir::In,
            bool_mode: FeatureBoolMode::Auto,
            tweak_delta: [0.0, 0.0, 5.0],
            dist_buf: "20".into(),
            draft_buf: "0".into(),
            angle_buf: "360".into(),
            radius_buf: "2".into(),
            thick_buf: "2".into(),
            tweak_bufs: ["0".into(), "0".into(), "5".into()],
            text_buf: "Drawing123D".into(),
            text_size_buf: "20".into(),
            text_size: 20.0,
            unit: LengthUnit::Mm,
            text_size_auto: true,
            text_font: 0,
            arrow_hovered: None,
            arrow_dragging: false,
            drag_axis: None,
            drag_start_t: 0.0,
            drag_start_val: 0.0,
            preview_sig: String::new(),
            preview_req_id: None,
            verify_req_id: None,
            err_msg: None,
            through: Vec::new(),
            focus_main: false,
        };
        if matches!(s.kind, FeatureKind::TextExtrude { .. }) {
            s.dist = 5.0;
            s.dist_buf = "5".into();
        }
        s
    }

    /// 依 host 面尺寸設定自動預設字高（`None` 表示無 host 面，維持 20mm）。
    /// 使用者已手改字高（`text_size_auto == false`）時不覆寫。
    pub fn apply_auto_text_height(&mut self, face_span: Option<(f64, f64)>) {
        if !self.text_size_auto {
            return;
        }
        let h = match face_span {
            Some((w, fh)) => suggested_text_height(w, fh, &self.text_buf),
            None => TEXT_HEIGHT_DEFAULT,
        };
        self.text_size = h;
        self.text_size_buf = self.unit.format_mm(h);
    }

    /// 單位切換／面板開啟時同步：以新單位重填所有長度 buffer，mm 數值不變。
    pub fn sync_unit(&mut self, unit: LengthUnit) {
        if self.unit == unit {
            return;
        }
        self.unit = unit;
        self.dist_buf = unit.format_mm(self.dist);
        self.radius_buf = unit.format_mm(self.radius);
        self.thick_buf = unit.format_mm(self.thickness);
        self.tweak_bufs = self.tweak_delta.map(|v| unit.format_mm(v));
        self.text_size_buf = unit.format_mm(self.text_size);
    }

    pub fn title<'a>(&self, i18n: &'a I18n) -> &'a str {
        match &self.kind {
            FeatureKind::ExtrudeSketch { .. } => i18n.t("panel.kind.sketch_extrude"),
            FeatureKind::ExtrudeLines { .. } => i18n.t("panel.kind.line_extrude"),
            FeatureKind::RevolveSketch { .. } => i18n.t("panel.feature.title_revolve"),
            FeatureKind::FaceExtrude { .. } => i18n.t("panel.kind.pushpull"),
            FeatureKind::Fillet { .. } => i18n.t("panel.kind.fillet"),
            FeatureKind::Chamfer { .. } => i18n.t("panel.kind.chamfer"),
            FeatureKind::Shell { .. } => i18n.t("panel.kind.shell"),
            FeatureKind::EdgeTweak { .. } => i18n.t("panel.kind.edgetweak"),
            FeatureKind::TextExtrude { .. } => i18n.t("panel.feature.title_text"),
        }
    }

    /// 直接打數字：寫入主要數值欄（距離／角度／半徑／壁厚／ΔX）並讓它取得焦點。
    pub fn type_into_main(&mut self, text: &str) {
        let buf = match &self.kind {
            FeatureKind::ExtrudeSketch { .. }
            | FeatureKind::ExtrudeLines { .. }
            | FeatureKind::FaceExtrude { .. }
            | FeatureKind::TextExtrude { .. } => &mut self.dist_buf,
            FeatureKind::RevolveSketch { .. } => &mut self.angle_buf,
            FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. } => &mut self.radius_buf,
            FeatureKind::Shell { .. } => &mut self.thick_buf,
            FeatureKind::EdgeTweak { .. } => &mut self.tweak_bufs[0],
        };
        *buf = text.to_owned();
        self.focus_main = true;
        // 旋轉角度立即生效，只打一個數字就按 Enter 也能套用
        if matches!(self.kind, FeatureKind::RevolveSketch { .. })
            && let Ok(v) = text.trim().parse::<f64>()
            && v.abs() > 0.1
        {
            self.angle_deg = v.clamp(-360.0, 360.0);
        }
    }

    /// 取得目前正在操作／隱藏的原實體 ID（對替換型特徵可半透明／高亮標示）。
    pub fn target_solid_id(&self) -> Option<&str> {
        match &self.kind {
            FeatureKind::FaceExtrude { solid_id, .. }
            | FeatureKind::Fillet { solid_id, .. }
            | FeatureKind::Chamfer { solid_id, .. }
            | FeatureKind::Shell { solid_id, .. }
            | FeatureKind::EdgeTweak { solid_id, .. } => Some(solid_id.as_str()),
            _ => None,
        }
    }

    pub fn is_in_place_solid_feature(&self) -> bool {
        matches!(
            self.kind,
            FeatureKind::Fillet { .. }
                | FeatureKind::Chamfer { .. }
                | FeatureKind::Shell { .. }
                | FeatureKind::EdgeTweak { .. }
        )
    }

    /// 依據當前參數組裝對應的 `session::Command`。
    pub fn build_command(&self, i18n: &I18n) -> Result<Command, String> {
        match &self.kind {
            FeatureKind::ExtrudeSketch { sketch_id, point, .. } => Ok(Command::ExtrudeSketch {
                sketch_id: sketch_id.clone(),
                point: *point,
                dist: self.dist,
                draft: self.draft,
                mode: self.bool_mode,
                through: self.through.clone(),
            }),
            FeatureKind::ExtrudeLines { sketch_id, lines, .. } => Ok(Command::ExtrudeLines {
                sketch_id: sketch_id.clone(),
                lines: lines.clone(),
                connected: self.connected,
                dist: self.dist,
            }),
            FeatureKind::RevolveSketch { sketch_id, point, custom_axis, .. } => {
                let axis = match self.axis_mode {
                    RevolveAxisMode::SketchX => Axis3D { p: [0.0, 0.0, 0.0], d: [1.0, 0.0, 0.0] },
                    RevolveAxisMode::SketchY => Axis3D { p: [0.0, 0.0, 0.0], d: [0.0, 1.0, 0.0] },
                    RevolveAxisMode::CustomEdge => custom_axis
                        .clone()
                        .ok_or(i18n.t("err.feature.revolve_no_axis"))?,
                };
                Ok(Command::RevolveSketch {
                    sketch_id: sketch_id.clone(),
                    point: *point,
                    axis,
                    angle_deg: self.angle_deg,
                    mode: self.bool_mode,
                })
            }
            FeatureKind::FaceExtrude { solid_id, face, .. } => Ok(Command::FaceExtrude {
                id: solid_id.clone(),
                face: *face,
                dist: self.dist,
                draft: self.draft,
                mode: self.bool_mode,
            }),
            FeatureKind::Fillet { solid_id, edges, .. } => Ok(Command::Fillet {
                id: solid_id.clone(),
                edges: edges.clone(),
                r: self.radius,
            }),
            FeatureKind::Chamfer { solid_id, edges, .. } => Ok(Command::Chamfer {
                id: solid_id.clone(),
                edges: edges.clone(),
                d: self.radius,
            }),
            FeatureKind::Shell { solid_id, faces, .. } => Ok(Command::Shell {
                id: solid_id.clone(),
                faces: faces.clone(),
                t: self.thickness,
                dir: self.shell_dir,
            }),
            FeatureKind::EdgeTweak { solid_id, edges, points, world, .. } => Ok(Command::EdgeTweak {
                id: solid_id.clone(),
                edges: edges.clone(),
                points: points.clone(),
                delta: world.inverse().transform_vector3(DVec3::from_array(self.tweak_delta)).to_array(),
            }),
            FeatureKind::TextExtrude { t, host_id, .. } => {
                let txt = self.text_buf.trim();
                if txt.is_empty() {
                    return Err(i18n.t("err.feature.text_empty").into());
                }
                let size_mm: f64 = geom::units::parse_length(&self.text_size_buf, self.unit).unwrap_or(self.text_size);
                if !(size_mm > 0.5) {
                    return Err(i18n.t("err.feature.text_height_min").into());
                }
                let contours = system_text_contours(self.text_font, txt, size_mm, i18n)?;
                // 與主體聯集／差集時讓文字微幅嵌入主體，避免共面布林（比照 V16）
                let joins = matches!(
                    self.bool_mode.resolve(self.dist, host_id.is_some()),
                    Some(geom::BoolOp::Union | geom::BoolOp::Cut)
                );
                let embed = joins.then(|| (self.dist.abs() * 0.1).clamp(0.05, 0.25));
                Ok(Command::TextExtrude {
                    contours,
                    t: t.clone(),
                    dist: self.dist,
                    embed,
                    host_id: host_id.clone(),
                    mode: self.bool_mode,
                })
            }
        }
    }

    pub fn preview_signature(&self) -> String {
        match &self.kind {
            FeatureKind::ExtrudeSketch { sketch_id, point, .. } => {
                format!("ex:{sketch_id}:{:.3}:{:.3}:{:.3}:{:.2}:{:?}", point[0], point[1], self.dist, self.draft, self.bool_mode)
            }
            FeatureKind::ExtrudeLines { sketch_id, lines, .. } => {
                format!("exl:{sketch_id}:{lines:?}:{}:{:.3}", self.connected, self.dist)
            }
            FeatureKind::RevolveSketch { sketch_id, point, custom_axis, .. } => {
                format!("rev:{sketch_id}:{:.3}:{:.3}:{:?}:{custom_axis:?}:{:.2}:{:?}", point[0], point[1], self.axis_mode, self.angle_deg, self.bool_mode)
            }
            FeatureKind::FaceExtrude { solid_id, face, .. } => {
                format!("fe:{solid_id}:{face}:{:.3}:{:.2}:{:?}", self.dist, self.draft, self.bool_mode)
            }
            FeatureKind::Fillet { solid_id, edges, .. } => {
                format!("fil:{solid_id}:{edges:?}:{:.3}", self.radius)
            }
            FeatureKind::Chamfer { solid_id, edges, .. } => {
                format!("ch:{solid_id}:{edges:?}:{:.3}", self.radius)
            }
            FeatureKind::Shell { solid_id, faces, .. } => {
                format!("sh:{solid_id}:{faces:?}:{:.3}:{:?}", self.thickness, self.shell_dir)
            }
            FeatureKind::EdgeTweak { solid_id, edges, points, .. } => {
                format!("et:{solid_id}:{edges:?}:{points:?}:{:.3},{:.3},{:.3}", self.tweak_delta[0], self.tweak_delta[1], self.tweak_delta[2])
            }
            FeatureKind::TextExtrude { t, host_id, .. } => {
                // 含錨點位置／朝向與 host：點面移位後預覽必須跟著重算
                format!(
                    "txt:{}:{}:{}:{:.3}:{:?}:{:?}:{:.3},{:.3},{:.3}:{:.4},{:.4},{:.4},{:.4}",
                    self.text_buf, self.text_font, self.text_size_buf, self.dist, self.bool_mode, host_id,
                    t.p[0], t.p[1], t.p[2], t.q[0], t.q[1], t.q[2], t.q[3]
                )
            }
        }
    }

    /// 布林預覽要取代（隱藏）的原實體 id。差集／交集的預覽是 host 的
    /// 子集、聯集與 host 共面：原實體不隱藏的話預覽會被完全遮住，
    /// 看起來像沒有預覽（v0.21.1 修復；圓角等 in-place 特徵本來就有隱藏）。
    /// 新建實體模式回 `None`（預覽是新實體，原實體照常顯示）。
    pub fn preview_host_id(&self, session: &Session) -> Option<String> {
        let host_solid = |id: &str| {
            matches!(session.doc.get(id), Some(doc::SceneNode::Solid(_))).then(|| id.to_owned())
        };
        match &self.kind {
            FeatureKind::ExtrudeSketch { sketch_id, .. } | FeatureKind::RevolveSketch { sketch_id, .. } => {
                let dist = if matches!(self.kind, FeatureKind::RevolveSketch { .. }) { 1.0 } else { self.dist };
                let host = match session.doc.find(sketch_id) {
                    Some(doc::SceneNode::Sketch(sk)) => sk.host_id.as_deref().and_then(host_solid),
                    _ => None,
                };
                self.bool_mode.resolve(dist, host.is_some()).and(host)
            }
            FeatureKind::FaceExtrude { solid_id, .. } => {
                let host = host_solid(solid_id);
                self.bool_mode.resolve(self.dist, host.is_some()).and(host)
            }
            FeatureKind::TextExtrude { host_id, .. } => {
                let host = host_id.as_deref().and_then(host_solid);
                self.bool_mode.resolve(self.dist, host.is_some()).and(host)
            }
            _ => None,
        }
    }

    /// 預覽幾何與它的世界矩陣：布林結果在 host 座標系，必須用 session 回的
    /// world 渲染，不能再套草圖矩陣（否則預覽會連同實體跑位）。
    /// 至少有一個；只有一起切到別的實體時才會更多。
    pub fn preview_request_geoms(&self, session: &Session, i18n: &I18n) -> Result<Vec<(geom::Geom, DMat4)>, String> {
        let cmd = self.build_command(i18n)?;
        let mut solids = session.preview_solids_for(&cmd)?;
        // 擠出線段時，沒相接的線各自是一個曲面
        if !matches!(self.kind, FeatureKind::ExtrudeLines { .. }) {
            solids.truncate(1 + self.through.len());
        }
        if solids.is_empty() { Err(i18n.t("err.feature.preview_failed").into()) } else { Ok(solids) }
    }

    /// 取得 3D 拖拉箭頭的設定（起點、方向與比例尺）。
    /// 微調邊緣有 X/Y/Z 三支世界軸箭頭（紅/綠/藍），起點在 anchor＋完整 Δ；
    /// 其他特徵維持單支方向箭頭，旋轉成形沒有箭頭。
    pub fn arrow_draws(&self, camera: &Camera, viewport_h: f32) -> Vec<FeatureArrowDraw> {
        if let FeatureKind::EdgeTweak { anchor_world, .. } = &self.kind {
            let tip = *anchor_world
                + GVec3::new(self.tweak_delta[0] as f32, self.tweak_delta[1] as f32, self.tweak_delta[2] as f32);
            let scale = (camera.world_per_px(tip, viewport_h) * 84.0).clamp(6.0, 220.0);
            return (0..3)
                .map(|a| FeatureArrowDraw {
                    origin: tip,
                    dir: if self.tweak_delta[a] < -0.1 { -AXIS_DIRS[a] } else { AXIS_DIRS[a] },
                    scale,
                    color: AXIS_COLORS[a],
                    hovered: self.arrow_hovered == Some(a)
                        || (self.arrow_dragging && self.drag_axis == Some(a)),
                    axis: Some(a),
                })
                .collect();
        }
        let (origin, dir, offset_along_dir, color) = match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, normal_world, .. }
            | FeatureKind::ExtrudeLines { anchor_world, normal_world, .. }
            | FeatureKind::FaceExtrude { anchor_world, normal_world, .. }
            | FeatureKind::TextExtrude { anchor_world, normal_world, .. } => {
                let d = normal_world.normalize_or(GVec3::Z);
                (*anchor_world, d, self.dist as f32, [0.14, 0.51, 0.94])
            }
            FeatureKind::Shell { anchor_world, normal_world, .. } => {
                let d = normal_world.normalize_or(GVec3::Z);
                (*anchor_world, d, self.thickness as f32, [0.85, 0.48, 0.10])
            }
            FeatureKind::Fillet { anchor_world, .. } | FeatureKind::Chamfer { anchor_world, .. } => {
                (*anchor_world, GVec3::Z, self.radius as f32, [0.16, 0.68, 0.36])
            }
            FeatureKind::EdgeTweak { .. } => unreachable!("微調邊緣已在上方處理"),
            FeatureKind::RevolveSketch { .. } => return Vec::new(),
        };
        let tip = origin + dir * offset_along_dir;
        let wpp = camera.world_per_px(tip, viewport_h);
        let scale = (wpp * 84.0).clamp(6.0, 220.0);
        vec![FeatureArrowDraw {
            origin: tip,
            dir: if offset_along_dir < -0.1 { -dir } else { dir },
            scale,
            color,
            hovered: self.arrow_hovered == Some(0) || self.arrow_dragging,
            axis: None,
        }]
    }

    pub fn arrow_dim_overlays(&self, camera: &Camera, viewport_h: f32, i18n: &I18n) -> Vec<DimOverlay> {
        let draws = self.arrow_draws(camera, viewport_h);
        if let FeatureKind::EdgeTweak { anchor_world, .. } = &self.kind {
            // 三個標籤沿各自箭頭分開；尺寸線畫該軸分量（起點＝完整 Δ 扣掉該軸分量）
            let tip = *anchor_world
                + GVec3::new(self.tweak_delta[0] as f32, self.tweak_delta[1] as f32, self.tweak_delta[2] as f32);
            return (0..3)
                .map(|a| DimOverlay {
                    from: tip - AXIS_DIRS[a] * self.tweak_delta[a] as f32,
                    to: tip,
                    anchor: tip + draws[a].dir * draws[a].scale * 0.6,
                    text: format!("d{} {} {}", ["X", "Y", "Z"][a], self.unit.format_mm(self.tweak_delta[a]), self.unit.code()),
                })
                .collect();
        }
        let Some(fa) = draws.first() else {
            return Vec::new();
        };
        let (base_p, text) = match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, .. }
            | FeatureKind::ExtrudeLines { anchor_world, .. }
            | FeatureKind::FaceExtrude { anchor_world, .. }
            | FeatureKind::TextExtrude { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.depth_hint", &[("v", &self.unit.format_mm(self.dist)), ("unit", self.unit.code())])),
            FeatureKind::Shell { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.thick_hint", &[("v", &self.unit.format_mm(self.thickness)), ("unit", self.unit.code())])),
            FeatureKind::Fillet { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.radius_hint", &[("v", &self.unit.format_mm(self.radius)), ("unit", self.unit.code())])),
            FeatureKind::Chamfer { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.chamfer_hint", &[("v", &self.unit.format_mm(self.radius)), ("unit", self.unit.code())])),
            FeatureKind::EdgeTweak { .. } => unreachable!("微調邊緣已在上方處理"),
            FeatureKind::RevolveSketch { .. } => return Vec::new(),
        };
        vec![DimOverlay {
            from: base_p,
            to: fa.origin,
            anchor: fa.origin,
            text,
        }]
    }

    fn current_drag_scalar(&self, axis: Option<usize>) -> f64 {
        match &self.kind {
            FeatureKind::ExtrudeSketch { .. }
            | FeatureKind::ExtrudeLines { .. }
            | FeatureKind::FaceExtrude { .. }
            | FeatureKind::TextExtrude { .. } => self.dist,
            FeatureKind::Shell { .. } => self.thickness,
            FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. } => self.radius,
            FeatureKind::EdgeTweak { .. } => self.tweak_delta[axis.unwrap_or(2)],
            FeatureKind::RevolveSketch { .. } => 0.0,
        }
    }

    /// 只寫微調 Δ 的單一軸（值與面板欄位同步）；有變化回 `true`。
    fn set_tweak_axis(&mut self, axis: usize, v: f64) -> bool {
        if (v - self.tweak_delta[axis]).abs() <= 1e-4 {
            return false;
        }
        self.tweak_delta[axis] = v;
        self.tweak_bufs[axis] = self.unit.format_mm(v);
        true
    }

    fn drag_axis_world(&self, axis: Option<usize>) -> Option<(GVec3, GVec3)> {
        match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, normal_world, .. }
            | FeatureKind::ExtrudeLines { anchor_world, normal_world, .. }
            | FeatureKind::FaceExtrude { anchor_world, normal_world, .. }
            | FeatureKind::TextExtrude { anchor_world, normal_world, .. }
            | FeatureKind::Shell { anchor_world, normal_world, .. } => {
                Some((*anchor_world, normal_world.normalize_or(GVec3::Z)))
            }
            FeatureKind::Fillet { anchor_world, .. } | FeatureKind::Chamfer { anchor_world, .. } => {
                Some((*anchor_world, GVec3::Z))
            }
            // 世界軸方向（不翻向）：沿 +軸拖 Δ 變大、沿 -軸拖變小，
            // 與箭頭翻向顯示無關、與面板 Δ 語義一致
            FeatureKind::EdgeTweak { anchor_world, .. } => {
                Some((*anchor_world, AXIS_DIRS[axis.unwrap_or(2)]))
            }
            FeatureKind::RevolveSketch { .. } => None,
        }
    }

    pub fn begin_arrow_drag(&mut self, camera: &Camera, lx: f32, ly: f32, w: f32, h: f32, axis: Option<usize>) {
        let Some((origin, dir)) = self.drag_axis_world(axis) else {
            return;
        };
        let (ro, rd) = camera.ray_from_screen(lx, ly, w, h);
        self.drag_start_t = gizmo_line_param(ro, rd, origin, dir).unwrap_or(0.0);
        self.drag_start_val = self.current_drag_scalar(axis);
        self.drag_axis = axis;
        self.arrow_dragging = true;
    }

    pub fn update_arrow_drag(&mut self, camera: &Camera, lx: f32, ly: f32, w: f32, h: f32, snap_step: f64) -> bool {
        let Some((origin, dir)) = self.drag_axis_world(self.drag_axis) else {
            return false;
        };
        let (ro, rd) = camera.ray_from_screen(lx, ly, w, h);
        let Some(cur_t) = gizmo_line_param(ro, rd, origin, dir) else {
            return false;
        };
        let raw = self.drag_start_val + (cur_t - self.drag_start_t) as f64;
        let v = if snap_step > 0.0 { (raw / snap_step).round() * snap_step } else { (raw * 10.0).round() / 10.0 };
        match &self.kind {
            FeatureKind::ExtrudeSketch { .. }
            | FeatureKind::ExtrudeLines { .. }
            | FeatureKind::FaceExtrude { .. }
            | FeatureKind::TextExtrude { .. } => {
                let next = if v.abs() < 0.5 { if v >= 0.0 { 1.0 } else { -1.0 } } else { v };
                if (next - self.dist).abs() > 1e-4 {
                    self.dist = next;
                    self.dist_buf = self.unit.format_mm(next);
                    return true;
                }
            }
            FeatureKind::Shell { .. } => {
                let next = v.max(0.2);
                if (next - self.thickness).abs() > 1e-4 {
                    self.thickness = next;
                    self.thick_buf = self.unit.format_mm(next);
                    return true;
                }
            }
            FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. } => {
                let next = v.max(0.2);
                if (next - self.radius).abs() > 1e-4 {
                    self.radius = next;
                    self.radius_buf = self.unit.format_mm(next);
                    return true;
                }
            }
            FeatureKind::EdgeTweak { .. } => {
                return self.set_tweak_axis(self.drag_axis.unwrap_or(2), v);
            }
            FeatureKind::RevolveSketch { .. } => {}
        }
        false
    }

    pub fn end_arrow_drag(&mut self) {
        self.arrow_dragging = false;
        self.drag_axis = None;
    }

    /// 繪製參數化特徵面板，回傳是否需重算預覽／確認／取消。
    pub fn panel_ui(&mut self, ui: &mut Ui, busy: bool, i18n: &I18n, unit: LengthUnit) -> FeaturePanelAction {
        self.sync_unit(unit);
        let mut act = FeaturePanelAction::None;
        let mut entered = false;
        Frame::new()
            .fill(Color32::from_rgb(248, 250, 253))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                // 固定寬：auto-size 面板寬度會被布林按鈕列換行回饋，來回震盪抖動
                ui.set_width(280.0);
                ui.horizontal(|ui| {
                    ui.strong(self.title(i18n));
                    if self.preview_req_id.is_some() || busy {
                        ui.spinner();
                    }
                });
                ui.separator();

                match &self.kind {
                    FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                        let (d_opt, r) = num_field_length(ui, i18n.t("panel.feature.dist"), &mut self.dist_buf, 74.0, self.unit);
                        main_field(ui, &r, &self.dist_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = d_opt && v.abs() > 1e-5 {
                            self.dist = v;
                            act = FeaturePanelAction::Changed;
                        }
                        let (dr_opt, _) = num_field_unit(ui, i18n.t("panel.feature.draft"), &mut self.draft_buf, 74.0, "°");
                        if let Some(v) = dr_opt && v.abs() < 89.0 {
                            self.draft = v;
                            act = FeaturePanelAction::Changed;
                        }
                        self.bool_mode_ui(ui, &mut act, i18n);
                    }
                    FeatureKind::ExtrudeLines { lines, .. } => {
                        let (d_opt, r) = num_field_length(ui, i18n.t("panel.feature.dist"), &mut self.dist_buf, 74.0, self.unit);
                        main_field(ui, &r, &self.dist_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = d_opt && v.abs() > 1e-5 {
                            self.dist = v;
                            act = FeaturePanelAction::Changed;
                        }
                        if !lines.is_empty() && ui.checkbox(&mut self.connected, i18n.t("panel.feature.connected")).changed() {
                            act = FeaturePanelAction::Changed;
                        }
                    }
                    FeatureKind::RevolveSketch { custom_axis, .. } => {
                        let (a_opt, r) = num_field_unit(ui, i18n.t("panel.feature.angle"), &mut self.angle_buf, 74.0, "°");
                        main_field(ui, &r, &self.angle_buf, &mut self.focus_main, &mut entered);
                        // 打字中就更新預覽，不必等 Enter 或離開欄位
                        let typed = r.changed().then(|| self.angle_buf.trim().parse::<f64>().ok()).flatten();
                        if let Some(v) = a_opt.or(typed) && v.is_finite() && v.abs() > 0.1 {
                            self.angle_deg = v.clamp(-360.0, 360.0);
                            act = FeaturePanelAction::Changed;
                        }
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("panel.feature.axis")).size(12.0).color(LIGHT_CAD.muted));
                            for m in [RevolveAxisMode::SketchY, RevolveAxisMode::SketchX] {
                                if toolbar_button(ui, m.label(i18n), self.axis_mode == m).clicked() {
                                    self.axis_mode = m;
                                    act = FeaturePanelAction::Changed;
                                }
                            }
                            if custom_axis.is_some()
                                && toolbar_button(ui, RevolveAxisMode::CustomEdge.label(i18n), self.axis_mode == RevolveAxisMode::CustomEdge).clicked()
                            {
                                self.axis_mode = RevolveAxisMode::CustomEdge;
                                act = FeaturePanelAction::Changed;
                            }
                        });
                        ui.label(egui::RichText::new(i18n.t("panel.feature.axis_hint")).size(11.5).color(LIGHT_CAD.muted));
                        self.bool_mode_ui(ui, &mut act, i18n);
                    }
                    FeatureKind::Fillet { edges, .. } => {
                        ui.label(egui::RichText::new(i18n.t_args("panel.feature.edges_selected", &[("count", &edges.len().to_string())])).size(11.5).color(LIGHT_CAD.muted));
                        let (r_opt, r) = num_field_length(ui, i18n.t("panel.feature.radius"), &mut self.radius_buf, 74.0, self.unit);
                        main_field(ui, &r, &self.radius_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = r_opt && v > 0.05 {
                            self.radius = v;
                            act = FeaturePanelAction::Changed;
                        }
                    }
                    FeatureKind::Chamfer { edges, .. } => {
                        ui.label(egui::RichText::new(i18n.t_args("panel.feature.edges_selected", &[("count", &edges.len().to_string())])).size(11.5).color(LIGHT_CAD.muted));
                        let (d_opt, r) = num_field_length(ui, i18n.t("panel.feature.chamfer_dist"), &mut self.radius_buf, 74.0, self.unit);
                        main_field(ui, &r, &self.radius_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = d_opt && v > 0.05 {
                            self.radius = v;
                            act = FeaturePanelAction::Changed;
                        }
                    }
                    FeatureKind::Shell { faces, .. } => {
                        ui.label(egui::RichText::new(i18n.t_args("panel.feature.faces_removed", &[("count", &faces.len().to_string())])).size(11.5).color(LIGHT_CAD.muted));
                        let (t_opt, r) = num_field_length(ui, i18n.t("panel.feature.thickness"), &mut self.thick_buf, 74.0, self.unit);
                        main_field(ui, &r, &self.thick_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = t_opt && v > 0.05 {
                            self.thickness = v;
                            act = FeaturePanelAction::Changed;
                        }
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("panel.feature.direction")).size(12.0).color(LIGHT_CAD.muted));
                            for d in [ShellDir::In, ShellDir::Out, ShellDir::Both] {
                                if toolbar_button(ui, shell_dir_label(d, i18n), self.shell_dir == d).clicked() {
                                    self.shell_dir = d;
                                    act = FeaturePanelAction::Changed;
                                }
                            }
                        });
                    }
                    FeatureKind::EdgeTweak { edges, points, .. } => {
                        let label = if edges.is_empty() {
                            i18n.t_args("panel.feature.points_selected", &[("count", &points.len().to_string())])
                        } else if points.is_empty() {
                            i18n.t_args("panel.feature.edges_selected", &[("count", &edges.len().to_string())])
                        } else {
                            i18n.t_args("panel.feature.edges_points_selected", &[("edges", &edges.len().to_string()), ("points", &points.len().to_string())])
                        };
                        ui.label(egui::RichText::new(label).size(11.5).color(LIGHT_CAD.muted));
                        for (ax, lbl) in [(0, "ΔX"), (1, "ΔY"), (2, "ΔZ")] {
                            let (v_opt, r) = num_field_length(ui, lbl, &mut self.tweak_bufs[ax], 66.0, self.unit);
                            if ax == 0 {
                                main_field(ui, &r, &self.tweak_bufs[0], &mut self.focus_main, &mut entered);
                            } else {
                                entered |= enter_pressed(ui, &r);
                            }
                            if let Some(v) = v_opt && (v - self.tweak_delta[ax]).abs() > 1e-4 {
                                self.tweak_delta[ax] = v;
                                act = FeaturePanelAction::Changed;
                            }
                        }
                    }
                    FeatureKind::TextExtrude { .. } => {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("panel.feature.text")).size(12.0).color(LIGHT_CAD.muted));
                            if ui.add_sized([155.0, 22.0], egui::TextEdit::singleline(&mut self.text_buf)).changed() {
                                act = FeaturePanelAction::Changed;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(i18n.t("panel.feature.font")).size(12.0).color(LIGHT_CAD.muted));
                            egui::ComboBox::from_id_salt("text_font")
                                .selected_text(font_label(self.text_font, i18n))
                                .width(120.0)
                                .show_ui(ui, |ui| {
                                    for i in 0..platform::text_fonts().len() {
                                        if ui.selectable_value(&mut self.text_font, i, font_label(i, i18n)).changed() {
                                            act = FeaturePanelAction::Changed;
                                        }
                                    }
                                });
                            if ui.button(i18n.t("panel.feature.load_font")).clicked() {
                                act = FeaturePanelAction::LoadFont;
                            }
                        });
                        if let Some(v) = num_field_length(ui, i18n.t("panel.feature.text_size"), &mut self.text_size_buf, 68.0, self.unit).0 {
                            self.text_size = v;
                            self.text_size_auto = false;
                            act = FeaturePanelAction::Changed;
                        }
                        let (d_opt, r) = num_field_length(ui, i18n.t("panel.feature.extrude_depth"), &mut self.dist_buf, 68.0, self.unit);
                        main_field(ui, &r, &self.dist_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = d_opt && v.abs() > 1e-5 {
                            self.dist = v;
                            act = FeaturePanelAction::Changed;
                        }
                        self.bool_mode_ui(ui, &mut act, i18n);
                    }
                }

                if let Some(err) = &self.err_msg {
                    ui.colored_label(LIGHT_CAD.err_red, crate::core_msg::localize_all(i18n, err));
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let can_apply = self.verify_req_id.is_none();
                    if ui.add_enabled(can_apply, egui::Button::new(i18n.t("panel.feature.apply_finish"))).clicked() {
                        act = FeaturePanelAction::Apply;
                    }
                    if ui.button(i18n.t("panel.button.cancel")).clicked() {
                        act = FeaturePanelAction::Cancel;
                    }
                });
            });
        // 欄位內按 Enter 直接套用（比照 V16）
        if entered && self.verify_req_id.is_none() {
            act = FeaturePanelAction::Apply;
        }
        act
    }

    fn bool_mode_ui(&mut self, ui: &mut Ui, act: &mut FeaturePanelAction, i18n: &I18n) {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(i18n.t("panel.feature.bool")).size(12.0).color(LIGHT_CAD.muted));
            for m in [
                FeatureBoolMode::Auto,
                FeatureBoolMode::New,
                FeatureBoolMode::Union,
                FeatureBoolMode::Cut,
            ] {
                if toolbar_button(ui, bool_mode_label(m, i18n), self.bool_mode == m).clicked() {
                    self.bool_mode = m;
                    *act = FeaturePanelAction::Changed;
                }
            }
        });
    }
}

/// 以所選字型產生文字輪廓。後備順序：所選字型（可為使用者載入的字型）→
/// Windows 的微軟正黑體與 Arial（若存在）→ 內建字型。
/// 內建字型一定存在，所以最後一定有字型可用；字元在前面的字型缺字時，`text_contours` 會往後找。
fn system_text_contours(font: usize, text: &str, height: f64, i18n: &I18n) -> Result<Vec<Vec<Vec2>>, String> {
    let fonts = platform::text_fonts();
    if fonts.is_empty() {
        return Err(i18n.t("err.feature.no_system_font").into());
    }
    let chosen = font.min(fonts.len() - 1);
    // 內建字型以 file 為空識別（上傳字型接在清單後面，不保證它在最後）
    let builtin = fonts.iter().position(|f| f.file.is_empty());
    let mut order: Vec<usize> = vec![chosen];
    for (i, f) in fonts.iter().enumerate() {
        if matches!(f.file.as_str(), "msjh.ttc" | "arial.ttf") && !order.contains(&i) {
            order.push(i);
        }
    }
    if let Some(b) = builtin && !order.contains(&b) {
        order.push(b);
    }
    let loaded: Vec<Arc<Vec<u8>>> = order.iter().filter_map(|&i| fonts[i].bytes()).collect();
    if loaded.is_empty() {
        return Err(i18n.t("err.feature.no_system_font").into());
    }
    let refs: Vec<&[u8]> = loaded.iter().map(|b| b.as_slice()).collect();
    text_contours(&refs, text, height, 0.0)
}

/// 布林模式的顯示文字；session 內的 `display_name` 是寫死的中文，這裡改用翻譯 key。
fn bool_mode_label(m: FeatureBoolMode, i18n: &I18n) -> &str {
    i18n.t(match m {
        FeatureBoolMode::Auto => "panel.feature.bool_auto",
        FeatureBoolMode::New => "panel.feature.bool_new",
        FeatureBoolMode::Union => "panel.feature.bool_union",
        FeatureBoolMode::Cut => "panel.feature.bool_cut",
        FeatureBoolMode::Common => "panel.feature.bool_common",
    })
}

/// 殼體方向的顯示文字（同上，改用翻譯 key）。
fn shell_dir_label(d: ShellDir, i18n: &I18n) -> &str {
    i18n.t(match d {
        ShellDir::In => "panel.feature.shell_in",
        ShellDir::Out => "panel.feature.shell_out",
        ShellDir::Both => "panel.feature.shell_both",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tweak_session(delta: [f64; 3]) -> FeatureSession {
        let mut fs = FeatureSession::new(FeatureKind::EdgeTweak {
            solid_id: "s_1".into(),
            edges: vec![0],
            points: Vec::new(),
            anchor_world: GVec3::new(10.0, 20.0, 30.0),
            world: DMat4::IDENTITY,
        });
        fs.tweak_delta = delta;
        fs
    }

    #[test]
    fn edge_tweak_has_three_axis_arrows_at_displaced_anchor() {
        let fs = tweak_session([0.0, 2.0, 13.0]);
        let draws = fs.arrow_draws(&Camera::default(), 600.0);
        assert_eq!(draws.len(), 3);
        for (a, d) in draws.iter().enumerate() {
            assert_eq!(d.axis, Some(a));
            assert_eq!(d.dir, AXIS_DIRS[a], "軸 {a} 方向");
            assert_eq!(d.color, AXIS_COLORS[a], "軸 {a} 顏色");
            // 起點 = anchor + 完整 Δ，三支共用
            assert_eq!(d.origin, GVec3::new(10.0, 22.0, 43.0), "軸 {a} 起點");
        }
    }

    #[test]
    fn edge_tweak_negative_axis_arrow_flips() {
        let fs = tweak_session([-5.0, 0.0, 0.0]);
        let draws = fs.arrow_draws(&Camera::default(), 600.0);
        assert_eq!(draws[0].dir, GVec3::NEG_X);
        assert_eq!(draws[0].origin, GVec3::new(5.0, 20.0, 30.0));
        assert_eq!(draws[1].dir, GVec3::Y);
        assert_eq!(draws[2].dir, GVec3::Z);
    }

    #[test]
    fn other_features_single_arrow_revolve_none() {
        let cam = Camera::default();
        let extrude = FeatureSession::new(FeatureKind::ExtrudeSketch {
            sketch_id: "k_1".into(),
            point: [0.0, 0.0],
            anchor_world: GVec3::ZERO,
            normal_world: GVec3::Z,
        });
        let draws = extrude.arrow_draws(&cam, 600.0);
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].axis, None);

        let fillet = FeatureSession::new(FeatureKind::Fillet {
            solid_id: "s_1".into(),
            edges: vec![0],
            anchor_world: GVec3::ZERO,
        });
        let draws = fillet.arrow_draws(&cam, 600.0);
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].axis, None);

        let revolve = FeatureSession::new(FeatureKind::RevolveSketch {
            sketch_id: "k_1".into(),
            point: [0.0, 0.0],
            sketch_world: DMat4::IDENTITY,
            custom_axis: None,
        });
        assert!(revolve.arrow_draws(&cam, 600.0).is_empty());
    }

    #[test]
    fn set_tweak_axis_only_touches_that_axis() {
        let mut fs = tweak_session([1.0, 2.0, 3.0]);
        fs.tweak_bufs = ["1".into(), "2".into(), "3".into()];
        assert!(fs.set_tweak_axis(1, 7.5));
        assert_eq!(fs.tweak_delta, [1.0, 7.5, 3.0]);
        assert_eq!(fs.tweak_bufs, ["1".to_string(), "7.5".to_string(), "3".to_string()]);
        assert!(!fs.set_tweak_axis(1, 7.5), "同值不算變化");
    }

    #[test]
    fn feature_panel_width_is_stable_across_frames() {
        // 固定寬面板：寬度逐幀不變（布林按鈕列不再換行震盪）。
        // 高度首幀是 egui auto-size 的一次性 layout settle（macOS 實測
        // 173→182 後連續穩定），不是來回震盪；故高度自第二幀起斷言不變，
        // 寬度則含首幀全部斷言，仍抓得到寬度回饋震盪與高度持續變化。
        let i18n = I18n::with_external_dir("en", None);
        let mut fs = FeatureSession::new(FeatureKind::ExtrudeSketch {
            sketch_id: "k_1".into(),
            point: [0.0, 0.0],
            anchor_world: GVec3::ZERO,
            normal_world: GVec3::Z,
        });
        let ctx = egui::Context::default();
        let mut sizes = Vec::new();
        for _ in 0..8 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let resp = egui::Area::new(egui::Id::unique("feature_panel_test"))
                    .fixed_pos(egui::pos2(12.0, 12.0))
                    .show(ui.ctx(), |ui| {
                        let _ = fs.panel_ui(ui, false, &i18n, LengthUnit::Mm);
                    });
                sizes.push(resp.response.rect.size());
            });
            // 測試不渲染，TexturesDelta 必須 clear 才能 drop（同 project_files 測試跑法）
            output.textures_delta.clear();
        }
        assert!(
            sizes.iter().all(|s| s.x == sizes[0].x),
            "面板寬應逐幀不變（含首幀）：{sizes:?}"
        );
        assert!(
            sizes[1..].iter().all(|s| s.y == sizes[1].y),
            "面板高 settle 後應逐幀不變：{sizes:?}"
        );
        assert!(sizes[0].x >= 280.0, "面板寬應至少 280：{:?}", sizes[0]);
    }

    #[test]
    fn suggested_text_height_shrinks_on_small_face() {
        // 30mm 寬小面放預設字串（11 半形字）：字高應明顯小於舊預設 20
        let h = suggested_text_height(30.0, 30.0, "Drawing123D");
        assert!(h < 5.0, "小面字高應縮小，得到 {h}");
        // 整串估算寬度不超過面寬
        assert!(h * 0.6 * 11.0 <= 30.0);
        // 全形字更寬：8 個全形字（寬單位 8）比 11 個半形字（寬單位 6.6）更寬，
        // 同面寬字高更小（6 個全形字寬單位只有 6，反而比半形串窄）
        assert!(suggested_text_height(30.0, 30.0, "測試文字測試文字") < h);
    }

    #[test]
    fn suggested_text_height_caps_at_default_and_handles_bad_input() {
        assert_eq!(suggested_text_height(500.0, 500.0, "A"), TEXT_HEIGHT_DEFAULT);
        assert_eq!(suggested_text_height(0.0, 30.0, "A"), TEXT_HEIGHT_DEFAULT);
        assert_eq!(suggested_text_height(30.0, 0.0, "A"), TEXT_HEIGHT_DEFAULT);
        assert_eq!(suggested_text_height(30.0, 30.0, ""), TEXT_HEIGHT_DEFAULT);
        // 面高是瓶頸時以面高為準
        assert!((suggested_text_height(500.0, 10.0, "A") - 6.0).abs() < 1e-9);
    }

    #[test]
    fn face_text_span_projects_bounds_onto_frame_axes() {
        // 頂面（法向 +Z）：frame X 沿世界 X、Y 沿世界 Y（frame_from_face 的慣例）
        let frame = DMat4::from_cols_array(&viewport::subpick::frame_from_face(GVec3::ZERO, GVec3::Z));
        let (w, h) = face_text_span(GVec3::new(0.0, 0.0, 10.0), GVec3::new(40.0, 25.0, 10.0), frame);
        assert!((w - 40.0).abs() < 1e-6, "w={w}");
        assert!((h - 25.0).abs() < 1e-6, "h={h}");
        // 前面（法向 -Y）：文字寬沿世界 X、高沿世界 Z
        let frame = DMat4::from_cols_array(&viewport::subpick::frame_from_face(GVec3::ZERO, GVec3::NEG_Y));
        let (w, h) = face_text_span(GVec3::new(0.0, 0.0, 0.0), GVec3::new(40.0, 0.0, 25.0), frame);
        assert!((w - 40.0).abs() < 1e-6, "w={w}");
        assert!((h - 25.0).abs() < 1e-6, "h={h}");
    }

    #[test]
    fn auto_text_height_applies_until_user_edits() {
        let mut fs = FeatureSession::new(FeatureKind::TextExtrude {
            t: Transform::default(),
            host_id: Some("s_1".into()),
            anchor_world: GVec3::ZERO,
            normal_world: GVec3::Z,
        });
        fs.apply_auto_text_height(Some((30.0, 30.0)));
        let small: f64 = fs.text_size_buf.parse().unwrap();
        assert!(small < 5.0, "小面自動字高 {small}");
        fs.apply_auto_text_height(None);
        assert_eq!(fs.text_size_buf, "20", "無 host 面維持預設");
        // 使用者手改後，移位不再覆寫
        fs.text_size_auto = false;
        fs.text_size_buf = "12".into();
        fs.apply_auto_text_height(Some((30.0, 30.0)));
        assert_eq!(fs.text_size_buf, "12");
    }

    #[test]
    fn extrude_boolean_preview_hides_host() {
        // 差集（自動負距離）／聯集預覽都要隱藏 host，否則預覽被原實體
        // 遮住；新建實體模式不隱藏。
        let mut session = Session::default();
        session
            .execute(Command::AddPrim {
                kind: geom::PrimKind::Box,
                params: geom::PrimKind::Box.default_params(),
                t: Transform::default(),
            })
            .unwrap();
        let host_id = session.selection[0].clone();
        session
            .execute(Command::AddSketch {
                t: Transform { p: [0.0, 0.0, 20.0], ..Transform::default() },
                host_id: Some(host_id.clone()),
                name: None,
                entities: vec![geom::SketchEntity::Circle { id: "e_1".into(), c: [0.0, 0.0], r: 2.0 }],
            })
            .unwrap();
        let sketch_id = session.selection[0].clone();
        let mut fs = FeatureSession::new(FeatureKind::ExtrudeSketch {
            sketch_id,
            point: [0.0, 0.0],
            anchor_world: GVec3::ZERO,
            normal_world: GVec3::Z,
        });
        fs.dist = -54.0;
        assert_eq!(fs.preview_host_id(&session).as_deref(), Some(host_id.as_str()), "差集預覽要隱藏 host");
        fs.dist = 10.0;
        assert_eq!(fs.preview_host_id(&session).as_deref(), Some(host_id.as_str()), "聯集預覽要隱藏 host");
        fs.bool_mode = FeatureBoolMode::New;
        assert_eq!(fs.preview_host_id(&session), None, "新建實體不隱藏");
        fs.bool_mode = FeatureBoolMode::Cut;
        fs.dist = 10.0;
        assert_eq!(fs.preview_host_id(&session).as_deref(), Some(host_id.as_str()), "手選差集要隱藏 host");
    }

    #[test]
    fn text_preview_signature_changes_with_anchor() {
        let mk = |p: [f64; 3]| {
            FeatureSession::new(FeatureKind::TextExtrude {
                t: Transform { p, ..Transform::default() },
                host_id: Some("s_1".into()),
                anchor_world: GVec3::ZERO,
                normal_world: GVec3::Z,
            })
            .preview_signature()
        };
        assert_ne!(mk([0.0, 0.0, 0.0]), mk([5.0, 0.0, 0.0]), "錨點移動必須觸發預覽重算");
    }
}
