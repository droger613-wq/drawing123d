//! P3-B 參數化 B-rep 特徵工作流程（擠出、旋轉、推拉面、圓角、倒角、抽殼、微調邊、3D 文字與即時預覽）。

use doc::Doc;
use i18n::I18n;
use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use crate::platform;
use geom::text::text_contours;
use geom::{Axis3D, Transform, Vec2, Vec3};
use glam::{DMat4, DVec3, Vec3 as GVec3};
use session::{Command, FeatureBoolMode, Session, ShellDir};
use std::sync::Arc;
use ui_kit::{num_field_unit, toolbar_button, LIGHT_CAD};
use viewport::gizmo::gizmo_line_param;
use viewport::Camera;
use viewport_egui::DimOverlay;
use viewport_gpu::FeatureArrowDraw;

/// 字型的顯示名稱：中文字型名跟著介面語系，英文字型名（Arial 等）原樣顯示。
fn font_label(i: usize, i18n: &I18n) -> &str {
    let fonts = platform::text_fonts();
    let f = fonts.get(i).unwrap_or(&fonts[0]);
    match f.file {
        "msjh.ttc" => i18n.t("panel.font.jhenghei"),
        "msjhbd.ttc" => i18n.t("panel.font.jhenghei_bold"),
        "kaiu.ttf" => i18n.t("panel.font.kai"),
        _ => f.label.unwrap_or_else(|| i18n.t("panel.font.builtin")),
    }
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
}

/// 進行中的參數化特徵編輯狀態。
pub struct FeatureSession {
    pub kind: FeatureKind,
    pub dist: f64,
    pub draft: f64,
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
    /// `platform::text_fonts()` 的索引。
    pub text_font: usize,
    pub arrow_hovered: bool,
    pub arrow_dragging: bool,
    drag_start_t: f32,
    drag_start_val: f64,
    pub preview_sig: String,
    pub preview_req_id: Option<u64>,
    pub verify_req_id: Option<u64>,
    pub err_msg: Option<String>,
    /// 直接打數字時，下一次繪製面板讓主要數值欄取得焦點。
    pub focus_main: bool,
}

impl FeatureSession {
    pub fn new(kind: FeatureKind) -> Self {
        let mut s = Self {
            kind,
            dist: 20.0,
            draft: 0.0,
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
            text_font: 0,
            arrow_hovered: false,
            arrow_dragging: false,
            drag_start_t: 0.0,
            drag_start_val: 0.0,
            preview_sig: String::new(),
            preview_req_id: None,
            verify_req_id: None,
            err_msg: None,
            focus_main: false,
        };
        if matches!(s.kind, FeatureKind::TextExtrude { .. }) {
            s.dist = 5.0;
            s.dist_buf = "5".into();
        }
        s
    }

    pub fn title<'a>(&self, i18n: &'a I18n) -> &'a str {
        match &self.kind {
            FeatureKind::ExtrudeSketch { .. } => i18n.t("panel.kind.sketch_extrude"),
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
            FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } | FeatureKind::TextExtrude { .. } => &mut self.dist_buf,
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

    /// 計算特徵在「世界座標」中的預覽變換矩陣（與 `Session` 送交一致）。
    pub fn preview_world_matrix(&self, doc: &Doc) -> DMat4 {
        match &self.kind {
            FeatureKind::ExtrudeSketch { sketch_id, .. } => {
                doc.world_of(sketch_id).unwrap_or(DMat4::IDENTITY)
            }
            FeatureKind::RevolveSketch { sketch_world, .. } => *sketch_world,
            FeatureKind::FaceExtrude { solid_id, .. }
            | FeatureKind::Fillet { solid_id, .. }
            | FeatureKind::Chamfer { solid_id, .. }
            | FeatureKind::Shell { solid_id, .. }
            | FeatureKind::EdgeTweak { solid_id, .. } => {
                doc.world_of(solid_id).unwrap_or(DMat4::IDENTITY)
            }
            FeatureKind::TextExtrude { t, .. } => doc::t_to_mat(t),
        }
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
                let size_mm: f64 = self.text_size_buf.trim().parse().unwrap_or(20.0);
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
            FeatureKind::TextExtrude { .. } => {
                format!("txt:{}:{}:{}:{:.3}:{:?}", self.text_buf, self.text_font, self.text_size_buf, self.dist, self.bool_mode)
            }
        }
    }

    pub fn preview_request_geom(&self, session: &Session, i18n: &I18n) -> Result<geom::Geom, String> {
        let cmd = self.build_command(i18n)?;
        let geoms = session.preview_geoms_for(&cmd)?;
        geoms.into_iter().next().ok_or_else(|| i18n.t("err.feature.preview_failed").into())
    }

    /// 取得 3D 拖拉箭頭的設定（起點、方向與比例尺）。
    pub fn arrow_draw(&self, camera: &Camera, viewport_h: f32) -> Option<FeatureArrowDraw> {
        let (origin, dir, offset_along_dir, color) = match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, normal_world, .. }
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
            FeatureKind::EdgeTweak { anchor_world, .. } => {
                (*anchor_world, GVec3::Z, self.tweak_delta[2] as f32, [0.65, 0.32, 0.88])
            }
            FeatureKind::RevolveSketch { .. } => return None,
        };
        let tip = origin + dir * offset_along_dir;
        let wpp = camera.world_per_px(tip, viewport_h);
        let scale = (wpp * 84.0).clamp(6.0, 220.0);
        Some(FeatureArrowDraw {
            origin: tip,
            dir: if offset_along_dir < -0.1 { -dir } else { dir },
            scale,
            color,
            hovered: self.arrow_hovered || self.arrow_dragging,
        })
    }

    pub fn arrow_dim_overlay(&self, camera: &Camera, viewport_h: f32, i18n: &I18n) -> Option<DimOverlay> {
        let fa = self.arrow_draw(camera, viewport_h)?;
        let (base_p, text) = match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, .. }
            | FeatureKind::FaceExtrude { anchor_world, .. }
            | FeatureKind::TextExtrude { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.depth_hint", &[("v", &format!("{:.1}", self.dist))])),
            FeatureKind::Shell { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.thick_hint", &[("v", &format!("{:.1}", self.thickness))])),
            FeatureKind::Fillet { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.radius_hint", &[("v", &format!("{:.1}", self.radius))])),
            FeatureKind::Chamfer { anchor_world, .. } => (*anchor_world, i18n.t_args("panel.feature.chamfer_hint", &[("v", &format!("{:.1}", self.radius))])),
            FeatureKind::EdgeTweak { anchor_world, .. } => (*anchor_world, format!("dZ {:.1} mm", self.tweak_delta[2])),
            FeatureKind::RevolveSketch { .. } => return None,
        };
        Some(DimOverlay {
            from: base_p,
            to: fa.origin,
            anchor: fa.origin,
            text,
        })
    }

    fn current_drag_scalar(&self) -> f64 {
        match &self.kind {
            FeatureKind::ExtrudeSketch { .. }
            | FeatureKind::FaceExtrude { .. }
            | FeatureKind::TextExtrude { .. } => self.dist,
            FeatureKind::Shell { .. } => self.thickness,
            FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. } => self.radius,
            FeatureKind::EdgeTweak { .. } => self.tweak_delta[2],
            FeatureKind::RevolveSketch { .. } => 0.0,
        }
    }

    fn drag_axis_world(&self) -> Option<(GVec3, GVec3)> {
        match &self.kind {
            FeatureKind::ExtrudeSketch { anchor_world, normal_world, .. }
            | FeatureKind::FaceExtrude { anchor_world, normal_world, .. }
            | FeatureKind::TextExtrude { anchor_world, normal_world, .. }
            | FeatureKind::Shell { anchor_world, normal_world, .. } => {
                Some((*anchor_world, normal_world.normalize_or(GVec3::Z)))
            }
            FeatureKind::Fillet { anchor_world, .. }
            | FeatureKind::Chamfer { anchor_world, .. }
            | FeatureKind::EdgeTweak { anchor_world, .. } => Some((*anchor_world, GVec3::Z)),
            FeatureKind::RevolveSketch { .. } => None,
        }
    }

    pub fn begin_arrow_drag(&mut self, camera: &Camera, lx: f32, ly: f32, w: f32, h: f32) {
        let Some((origin, dir)) = self.drag_axis_world() else {
            return;
        };
        let (ro, rd) = camera.ray_from_screen(lx, ly, w, h);
        self.drag_start_t = gizmo_line_param(ro, rd, origin, dir).unwrap_or(0.0);
        self.drag_start_val = self.current_drag_scalar();
        self.arrow_dragging = true;
    }

    pub fn update_arrow_drag(&mut self, camera: &Camera, lx: f32, ly: f32, w: f32, h: f32, snap_step: f64) -> bool {
        let Some((origin, dir)) = self.drag_axis_world() else {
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
            | FeatureKind::FaceExtrude { .. }
            | FeatureKind::TextExtrude { .. } => {
                let next = if v.abs() < 0.5 { if v >= 0.0 { 1.0 } else { -1.0 } } else { v };
                if (next - self.dist).abs() > 1e-4 {
                    self.dist = next;
                    self.dist_buf = format!("{next:.1}").trim_end_matches('0').trim_end_matches('.').into();
                    return true;
                }
            }
            FeatureKind::Shell { .. } => {
                let next = v.max(0.2);
                if (next - self.thickness).abs() > 1e-4 {
                    self.thickness = next;
                    self.thick_buf = format!("{next:.1}").trim_end_matches('0').trim_end_matches('.').into();
                    return true;
                }
            }
            FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. } => {
                let next = v.max(0.2);
                if (next - self.radius).abs() > 1e-4 {
                    self.radius = next;
                    self.radius_buf = format!("{next:.1}").trim_end_matches('0').trim_end_matches('.').into();
                    return true;
                }
            }
            FeatureKind::EdgeTweak { .. } => {
                if (v - self.tweak_delta[2]).abs() > 1e-4 {
                    self.tweak_delta[2] = v;
                    self.tweak_bufs[2] = format!("{v:.1}").trim_end_matches('0').trim_end_matches('.').into();
                    return true;
                }
            }
            FeatureKind::RevolveSketch { .. } => {}
        }
        false
    }

    pub fn end_arrow_drag(&mut self) {
        self.arrow_dragging = false;
    }

    /// 繪製參數化特徵面板，回傳是否需重算預覽／確認／取消。
    pub fn panel_ui(&mut self, ui: &mut Ui, busy: bool, i18n: &I18n) -> FeaturePanelAction {
        let mut act = FeaturePanelAction::None;
        let mut entered = false;
        Frame::new()
            .fill(Color32::from_rgba_unmultiplied(248, 250, 253, 245))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(248.0);
                ui.horizontal(|ui| {
                    ui.strong(self.title(i18n));
                    if self.preview_req_id.is_some() || busy {
                        ui.spinner();
                    }
                });
                ui.separator();

                match &self.kind {
                    FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                        let (d_opt, r) = num_field_unit(ui, i18n.t("panel.feature.dist"), &mut self.dist_buf, 74.0, "mm");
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
                        let (r_opt, r) = num_field_unit(ui, i18n.t("panel.feature.radius"), &mut self.radius_buf, 74.0, "mm");
                        main_field(ui, &r, &self.radius_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = r_opt && v > 0.05 {
                            self.radius = v;
                            act = FeaturePanelAction::Changed;
                        }
                    }
                    FeatureKind::Chamfer { edges, .. } => {
                        ui.label(egui::RichText::new(i18n.t_args("panel.feature.edges_selected", &[("count", &edges.len().to_string())])).size(11.5).color(LIGHT_CAD.muted));
                        let (d_opt, r) = num_field_unit(ui, i18n.t("panel.feature.chamfer_dist"), &mut self.radius_buf, 74.0, "mm");
                        main_field(ui, &r, &self.radius_buf, &mut self.focus_main, &mut entered);
                        if let Some(v) = d_opt && v > 0.05 {
                            self.radius = v;
                            act = FeaturePanelAction::Changed;
                        }
                    }
                    FeatureKind::Shell { faces, .. } => {
                        ui.label(egui::RichText::new(i18n.t_args("panel.feature.faces_removed", &[("count", &faces.len().to_string())])).size(11.5).color(LIGHT_CAD.muted));
                        let (t_opt, r) = num_field_unit(ui, i18n.t("panel.feature.thickness"), &mut self.thick_buf, 74.0, "mm");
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
                            let (v_opt, r) = num_field_unit(ui, lbl, &mut self.tweak_bufs[ax], 66.0, "mm");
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
                                .show_ui(ui, |ui| {
                                    for i in 0..platform::text_fonts().len() {
                                        if ui.selectable_value(&mut self.text_font, i, font_label(i, i18n)).changed() {
                                            act = FeaturePanelAction::Changed;
                                        }
                                    }
                                });
                        });
                        if num_field_unit(ui, i18n.t("panel.feature.text_size"), &mut self.text_size_buf, 68.0, "mm").0.is_some() {
                            act = FeaturePanelAction::Changed;
                        }
                        let (d_opt, r) = num_field_unit(ui, i18n.t("panel.feature.extrude_depth"), &mut self.dist_buf, 68.0, "mm");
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

/// 以所選字型產生文字輪廓。後備順序：所選字型 → Windows 的微軟正黑體與 Arial（若存在）→ 內建字型。
/// 內建字型一定存在，所以最後一定有字型可用；字元在前面的字型缺字時，`text_contours` 會往後找。
fn system_text_contours(font: usize, text: &str, height: f64, i18n: &I18n) -> Result<Vec<Vec<Vec2>>, String> {
    let fonts = platform::text_fonts();
    let chosen = fonts.get(font).unwrap_or(&fonts[0]);
    let builtin = &fonts[fonts.len() - 1];
    let mut order: Vec<&platform::TextFont> = vec![chosen];
    for f in fonts.iter().filter(|f| matches!(f.file, "msjh.ttc" | "arial.ttf")) {
        if !std::ptr::eq(f, chosen) {
            order.push(f);
        }
    }
    if !std::ptr::eq(chosen, builtin) {
        order.push(builtin);
    }
    let loaded: Vec<Arc<Vec<u8>>> = order.iter().filter_map(|f| f.bytes()).collect();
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
