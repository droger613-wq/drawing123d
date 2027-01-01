//! 測量（I）與 3D 永久標註的工具狀態、取點、預覽、下方面板與畫面上的標籤。
//! 行為與文字對齊 V16 `appTools.ts`、`measureLayer.ts`。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::chrome::floating_frame;
use doc::annot::{self, AnnotationKind};
use doc::SceneNode;
use egui::{pos2, vec2, Align2, Color32, Context, Id, Margin, Order, Rect, RichText, Stroke};
use geom::{geom_key, Geom, PrimKind};
use glam::{DVec3, Vec3};
use i18n::I18n;
use session::Command;
use ui_kit::icons::Icons;
use viewport::measure::{pick_measure, MeasurePick, MeasureSnap};
use viewport_egui::{PointMarker, ThickLineSegment};

pub(crate) mod construct;

pub(crate) use construct::construct_lines;

type Point = [f64; 3];

const TITLE: Color32 = Color32::from_rgb(29, 79, 148);
const ACTIVE: Color32 = Color32::from_rgb(196, 90, 8);
const ANN_LINE: [f32; 4] = [0.11, 0.31, 0.58, 1.0];
const ACTIVE_LINE: [f32; 4] = [1.0, 0.48, 0.09, 1.0];
const FIRST_DOT: [f32; 4] = [0.18, 0.45, 0.82, 1.0];
const SECOND_DOT: [f32; 4] = [0.09, 0.64, 0.29, 1.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeasureMode {
    Measure,
    Dim,
    Radius,
    Angle,
    Note,
    /// 輔助線：和一條邊平行，或通過兩點。
    Construct,
    /// 量角器：通過一點、和一邊夾一個角度的輔助線。
    ConstructAngle,
}

impl MeasureMode {
    /// 面板標題的翻譯 key，顯示時才翻譯。
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Measure => "tool.measure.label",
            Self::Dim => "tool.dim.label",
            Self::Radius => "panel.measure.title_radius",
            Self::Angle => "tool.angle.label",
            Self::Note => "tool.note.label",
            Self::Construct => "tool.construct.label",
            Self::ConstructAngle => "tool.construct_angle.label",
        }
    }

    fn icon(self) -> &'static str {
        if self == Self::Note { "annotate" } else { "measure" }
    }

    fn constructs(self) -> bool {
        matches!(self, Self::Construct | Self::ConstructAngle)
    }
}

/// 跨次使用保留的輸入值與顯示設定。
pub(crate) struct AnnotationPrefs {
    pub visible: bool,
    label: String,
    note: String,
    /// 目前填進 `note` 的預設文字；用來分辨使用者有沒有改過。
    note_default: String,
    diameter: bool,
}

impl Default for AnnotationPrefs {
    fn default() -> Self {
        Self { visible: true, label: String::new(), note: String::new(), note_default: String::new(), diameter: false }
    }
}

impl AnnotationPrefs {
    /// 註解欄位還是預設值時換成目前語系的預設文字；使用者自己打的字不動。
    fn use_default_note(&mut self, text: &str) {
        if self.note == self.note_default {
            self.note = text.to_owned();
        }
        self.note_default = text.to_owned();
    }
}

#[derive(Clone, Copy, Debug)]
struct Picked {
    p: Point,
    normal: Option<Point>,
}

#[derive(Clone, Copy, Debug)]
struct Circle {
    center: Point,
    radius: f64,
    normal: Point,
}

pub(crate) struct MeasureTool {
    pub mode: MeasureMode,
    hover: Option<MeasurePick>,
    /// 拉出引線／弧線時，游標在該平面上的位置。
    pull: Option<Point>,
    /// 已點選的點：測量與距離最多兩點，角度為頂點與兩邊。
    points: Vec<Picked>,
    /// 測量模式第一點落在圓上時的圓，或半徑標註選定的圓。
    circle: Option<Circle>,
    focus_text: bool,
    /// 正在拉的輔助線。
    construct: construct::Pulling,
}

impl MeasureTool {
    fn new(mode: MeasureMode) -> Self {
        Self { mode, hover: None, pull: None, points: Vec::new(), circle: None, focus_text: mode == MeasureMode::Note, construct: Default::default() }
    }

    fn reset(&mut self) {
        self.points.clear();
        self.circle = None;
        self.pull = None;
        self.construct = Default::default();
    }

    /// 正在拉出引線或弧線（此時游標不取點）。
    fn pulling(&self) -> bool {
        match self.mode {
            MeasureMode::Radius => self.circle.is_some(),
            MeasureMode::Angle => self.points.len() == 3,
            _ => false,
        }
    }

    /// 游標拉出時所在的平面（原點、法向）。
    fn pull_plane(&self) -> Option<(Point, Point)> {
        match (self.mode, self.circle, self.points.as_slice()) {
            (MeasureMode::Radius, Some(c), _) => Some((c.center, c.normal)),
            (MeasureMode::Angle, _, [v, a, b]) => {
                let o = DVec3::from_array(v.p);
                let n = (DVec3::from_array(a.p) - o).cross(DVec3::from_array(b.p) - o);
                Some((v.p, n.to_array()))
            }
            _ => None,
        }
    }

    fn radius_annotation(&self, cursor: Point, diameter: bool) -> Option<AnnotationKind> {
        let c = self.circle?;
        let (rim, label_pos) = annot::radial_pull(c.center, c.radius, cursor, Some(c.normal));
        Some(AnnotationKind::Radius { center: c.center, rim, label_pos, radius: c.radius, diameter, normal: Some(c.normal) })
    }

    fn angle_annotation(&self, third: Option<Point>, cursor: Option<Point>) -> Option<AnnotationKind> {
        let (vertex, arm1) = (self.points.first()?.p, self.points.get(1)?.p);
        let arm2 = self.points.get(2).map(|p| p.p).or(third)?;
        let arc_radius = cursor.map_or_else(
            || annot::default_arc_radius(vertex, arm1, arm2),
            |c| annot::angle_pull_radius(vertex, arm1, arm2, c),
        );
        Some(AnnotationKind::Angle { vertex, arm1, arm2, arc_radius })
    }

    /// 橘色預覽內容。
    fn preview(&self, prefs: &AnnotationPrefs) -> Option<AnnotationKind> {
        let hover = self.hover.as_ref().map(|h| h.point.as_dvec3().to_array());
        let kind = match self.mode {
            MeasureMode::Measure | MeasureMode::Dim => {
                let a = self.points.first()?.p;
                let b = self.points.get(1).map(|p| p.p).or(hover)?;
                let dim = self.mode == MeasureMode::Dim;
                AnnotationKind::Dim {
                    a,
                    b,
                    offset: Some(if dim { annot::DIM_OFFSET } else { 0.0 }),
                    label: dim.then(|| prefs.label.trim().to_owned()),
                }
            }
            MeasureMode::Radius => self.radius_annotation(self.pull?, prefs.diameter)?,
            MeasureMode::Angle => self.angle_annotation(hover, self.pull)?,
            MeasureMode::Note | MeasureMode::Construct | MeasureMode::ConstructAngle => return None,
        };
        kind.validate().ok().map(|()| kind)
    }

    pub(crate) fn hint<'a>(&self, i18n: &'a I18n) -> &'a str {
        i18n.t(self.hint_key())
    }

    /// 操作提示的翻譯 key，顯示時才翻譯。
    fn hint_key(&self) -> &'static str {
        match self.mode {
            MeasureMode::Measure => match self.points.len() {
                0 => "panel.measure.hint_measure_start",
                1 => "panel.measure.hint_measure_end",
                _ => "panel.measure.hint_measure_new",
            },
            MeasureMode::Dim => {
                if self.points.is_empty() { "panel.measure.hint_dim_start" } else { "panel.measure.hint_dim_end" }
            }
            MeasureMode::Radius => {
                if self.circle.is_none() { "panel.measure.hint_radius_pick" } else { "panel.measure.hint_radius_pull" }
            }
            MeasureMode::Angle => match self.points.len() {
                0 => "panel.measure.hint_angle_1",
                1 => "panel.measure.hint_angle_2",
                2 => "panel.measure.hint_angle_3",
                _ => "panel.measure.hint_angle_4",
            },
            MeasureMode::Note => "panel.measure.hint_note",
            MeasureMode::Construct | MeasureMode::ConstructAngle => self.construct_hint(),
        }
    }

    pub(crate) fn status_hint<'a>(&self, i18n: &'a I18n) -> &'a str {
        i18n.t(self.status_key())
    }

    /// 狀態列提示的翻譯 key。
    fn status_key(&self) -> &'static str {
        match self.mode {
            MeasureMode::Measure => "msg.measure.status_measure",
            MeasureMode::Dim => "msg.measure.status_dim",
            MeasureMode::Radius => "msg.measure.status_radius",
            MeasureMode::Angle => "msg.measure.status_angle",
            MeasureMode::Note => "msg.measure.status_note",
            MeasureMode::Construct => "msg.measure.status_construct",
            MeasureMode::ConstructAngle => "msg.measure.status_construct_angle",
        }
    }

    pub(crate) fn cursor_hint<'a>(&self, i18n: &'a I18n) -> &'a str {
        match &self.hover {
            Some(h) => i18n.t(snap_hint_key(h.snap)),
            None => self.hint(i18n),
        }
    }

    pub(crate) fn leave(&mut self) {
        self.hover = None;
    }
}

enum PanelAction {
    Place(AnnotationKind),
    PullRadius { diameter: bool },
    PlaceConstruct,
    Restart,
    ToggleVisible,
    ClearAll,
    Close,
}

// Measure 工具狀態在 Arrange::Measure 變體內；標註偏好是
// 唯一額外借入的可變狀態（面板與點擊同步讀寫）。
impl ArrangeCtx<'_> {
    fn measure_tool(&mut self) -> Option<&mut MeasureTool> {
        match &mut *self.arrange {
            Some(Arrange::Measure(t)) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn toggle_measure(&mut self, mode: MeasureMode) {
        if self.measure_tool().is_some_and(|t| t.mode == mode) {
            *self.arrange = None;
            return;
        }
        if mode == MeasureMode::Note {
            let text = self.core.i18n.t("panel.note_default.text").to_owned();
            self.annotation_prefs.use_default_note(&text);
        }
        self.exits.push(ArrangeExit::Enter(Arrange::Measure(Box::new(MeasureTool::new(mode)))));
    }

    fn measure_pick_at(&self, x: f32, y: f32, w: f32, h: f32) -> Option<MeasurePick> {
        let solids = self.core.solid_pick_targets();
        let sketches = self.core.sketch_pick_targets();
        let grid = if self.core.snap_enabled { self.core.snap_step } else { 0.0 };
        pick_measure(&self.core.camera, w, h, x, y, &solids, &sketches, grid)
    }

    /// 取點所在的圓：邊線／草圖圓弧直接取得，圓柱面與球面由基本形體參數推得。
    fn circle_at(&self, pick: &MeasurePick) -> Option<Circle> {
        if let Some(c) = pick.circle {
            return Some(Circle {
                center: c.center.as_dvec3().to_array(),
                radius: f64::from(c.radius),
                normal: c.normal.as_dvec3().to_array(),
            });
        }
        if pick.snap != MeasureSnap::Surface {
            return None;
        }
        let id = pick.solid_id.as_deref()?;
        let Some(SceneNode::Solid(sol)) = self.core.doc.find(id) else { return None };
        let Geom::Prim { kind, params } = &sol.geom else { return None };
        let world = self.core.doc.world_of(id)?;
        let scale = [DVec3::X, DVec3::Y, DVec3::Z].map(|v| world.transform_vector3(v).length());
        if (scale[0] - scale[1]).abs() > 1e-6 {
            return None;
        }
        let bbox = self.core.meshes.get(&geom_key(&sol.geom))?.bbox;
        let mid = (DVec3::from_array(bbox.min) + DVec3::from_array(bbox.max)) * 0.5;
        let radius = params.get("r").copied()? * scale[0];
        let point = pick.point.as_dvec3();
        let (center, normal) = match kind {
            PrimKind::Cylinder => {
                // 圓柱的上下蓋是平面，只有側面算
                let axis = world.transform_vector3(DVec3::Z).normalize_or(DVec3::Z);
                let base = world.transform_point3(mid);
                let center = base + axis * (point - base).dot(axis);
                if pick.normal.is_some_and(|n| n.as_dvec3().dot(axis).abs() > 0.9) {
                    return None;
                }
                (center, axis)
            }
            PrimKind::Sphere | PrimKind::Hemisphere => {
                if (scale[0] - scale[2]).abs() > 1e-6 {
                    return None;
                }
                let local = if *kind == PrimKind::Sphere { mid } else { DVec3::new(mid.x, mid.y, bbox.min[2]) };
                let center = world.transform_point3(local);
                (center, (point - center).normalize_or(DVec3::Z))
            }
            _ => return None,
        };
        Some(Circle { center: center.to_array(), radius, normal: normal.to_array() })
    }

    /// 游標射線與拉出平面的交點；視線幾乎平行該平面時改用正對相機的平面。
    fn point_on_plane(&self, orig: Vec3, dir: Vec3, origin: Point, normal: Point) -> Option<Point> {
        let forward = (self.core.camera.target - self.core.camera.pos).normalize_or(Vec3::NEG_Z);
        let mut n = DVec3::from_array(normal).as_vec3().normalize_or(-forward);
        if dir.dot(n).abs() < 0.08 {
            n = -forward;
        }
        let o = DVec3::from_array(origin).as_vec3();
        let denom = dir.dot(n);
        if denom.abs() < 1e-6 {
            return None;
        }
        let t = (o - orig).dot(n) / denom;
        (t > 0.0).then(|| (orig + dir * t).as_dvec3().to_array())
    }

    pub(crate) fn measure_hover(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        self.exits.push(ArrangeExit::ClearHover);
        let Some(t) = self.measure_tool() else { return };
        let plane = if t.pulling() { t.pull_plane() } else { None };
        let (hover, pull) = match plane {
            Some((o, n)) => (None, self.point_on_plane(orig, dir, o, n)),
            None => (self.measure_pick_at(x, y, w, h), None),
        };
        if let Some(t) = self.measure_tool() {
            t.construct_hover(hover.as_ref());
            t.hover = hover;
            t.pull = pull;
        }
    }

    pub(crate) fn measure_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let Some(t) = self.measure_tool() else { return };
        let mode = t.mode;
        if t.pulling() {
            let Some((o, n)) = t.pull_plane() else { return };
            let Some(cursor) = self.point_on_plane(orig, dir, o, n) else { return };
            let diameter = self.annotation_prefs.diameter;
            let Some(t) = self.measure_tool() else { return };
            let kind = match mode {
                MeasureMode::Radius => t.radius_annotation(cursor, diameter),
                _ => t.angle_annotation(None, Some(cursor)),
            };
            t.reset();
            if let Some(kind) = kind {
                self.place_annotation(kind);
            }
            return;
        }
        let Some(pick) = self.measure_pick_at(x, y, w, h) else { return };
        if mode.constructs() {
            self.construct_click(&pick);
            return;
        }
        let circle = self.circle_at(&pick);
        let picked = Picked { p: pick.point.as_dvec3().to_array(), normal: pick.normal.map(|n| n.as_dvec3().to_array()) };
        let note = self.annotation_prefs.note.trim().to_owned();
        let label = Some(self.annotation_prefs.label.trim().to_owned()).filter(|l| !l.is_empty());
        let Some(t) = self.measure_tool() else { return };
        match mode {
            MeasureMode::Measure => {
                if t.points.len() != 1 {
                    t.reset();
                    t.circle = circle;
                }
                t.points.push(picked);
            }
            MeasureMode::Dim => {
                let Some(first) = t.points.first().copied() else {
                    t.points.push(picked);
                    return;
                };
                if annot::distance(first.p, picked.p) >= 1e-6 {
                    t.reset();
                }
                self.place_annotation(AnnotationKind::Dim { a: first.p, b: picked.p, offset: Some(annot::DIM_OFFSET), label });
            }
            MeasureMode::Radius => match circle {
                Some(c) => {
                    t.circle = Some(c);
                    t.pull = Some(picked.p);
                    t.hover = None;
                }
                None => self.set_err(self.core.i18n.t("err.measure.need_circle").to_owned()),
            },
            MeasureMode::Angle => {
                let problem = match t.points.as_slice() {
                    [v] if annot::distance(v.p, picked.p) < 1e-4 => Some("err.measure.arm_at_vertex"),
                    [v, a] if annot::angle_3pt_deg(v.p, a.p, picked.p) < 0.1 => Some("err.measure.arms_collinear"),
                    _ => None,
                };
                match problem {
                    Some(key) => self.set_err(self.core.i18n.t(key).to_owned()),
                    None => t.points.push(picked),
                }
            }
            MeasureMode::Note => {
                let offset = annot::note_offset(picked.normal.unwrap_or([0.0, 0.0, 1.0]));
                self.place_annotation(AnnotationKind::Note { p: picked.p, offset, text: note });
            }
            MeasureMode::Construct | MeasureMode::ConstructAngle => {}
        }
    }

    fn place_annotation(&mut self, kind: AnnotationKind) {
        self.annotation_prefs.visible = true;
        self.exec(Command::AddAnnotation { kind });
    }


    /// 標註文字（附刪除鈕）與量測中的數值標籤。
    pub(crate) fn annotation_labels_ui(&mut self, ctx: &Context, stage: Rect) {
        let screen = |p: Point| {
            let s = self.core.camera.world_to_screen(DVec3::from_array(p).as_vec3(), stage.width(), stage.height())?;
            let at = stage.min + vec2(s[0], s[1]);
            stage.shrink(8.0).contains(at).then_some(at)
        };
        let mut remove = None;
        if self.annotation_prefs.visible {
            for x in &self.core.doc.annotations {
                let Some(shape) = x.kind.shape_with_unit(self.core.unit) else { continue };
                let Some(at) = screen(shape.label) else { continue };
                label_area(ctx, Id::unique(("annotation", x.id.as_str())), at, TITLE, true, |ui| {
                    ui.label(RichText::new(&shape.text).size(12.5).color(TITLE));
                    if ui.small_button("×").on_hover_text(self.core.i18n.t("panel.measure.delete_tip")).clicked() {
                        remove = Some(x.id.clone());
                    }
                });
            }
        }
        if let Some(Arrange::Measure(t)) = &*self.arrange
            && let Some(shape) = t.preview(&self.annotation_prefs).and_then(|k| k.shape_with_unit(self.core.unit))
            && let Some(at) = screen(shape.label)
        {
            label_area(ctx, Id::unique("measure_badge"), at, ACTIVE, false, |ui| {
                ui.label(RichText::new(&shape.text).size(13.0).strong().color(ACTIVE));
            });
        }
        self.construct_labels(ctx, &screen, &mut remove);
        if let Some(id) = remove {
            self.exec(Command::RemoveAnnotation { id });
        }
    }

    pub(crate) fn measure_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let unit = self.core.unit;
        let mut prefs = std::mem::take(&mut *self.annotation_prefs);
        let mut t = match self.arrange.take() {
            Some(Arrange::Measure(t)) => t,
            other => {
                *self.arrange = other;
                *self.annotation_prefs = prefs;
                return;
            }
        };
        let i18n = self.core.i18n;
        let constructs = t.mode.constructs();
        let has_annotations = self.core.doc.annotations.iter().any(|a| a.kind.is_construct() == constructs);
        let mut action = None;
        egui::Area::new(Id::unique("measure_panel"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(stage.center().x, stage.bottom() - 14.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    if t.mode == MeasureMode::Measure
                        && let Some(text) = result_text(&t, i18n, unit)
                    {
                        ui.horizontal(|ui| ui.label(RichText::new(text).color(TITLE)));
                    }
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                        icons.paint(ui, r, t.mode.icon(), 1.0);
                        ui.label(RichText::new(i18n.t(t.mode.title())).strong().color(TITLE));
                        match t.mode {
                            MeasureMode::Measure => measure_buttons(ui, i18n, &t, &mut action),
                            MeasureMode::Dim => {
                                ui.label(i18n.t("panel.measure.label"));
                                ui.add(egui::TextEdit::singleline(&mut prefs.label).hint_text(i18n.t("panel.measure.label_hint")).desired_width(110.0));
                            }
                            MeasureMode::Radius => {
                                for (diameter, text) in [(false, "panel.measure.kind_radius"), (true, "panel.measure.kind_diameter")] {
                                    if ui.selectable_label(prefs.diameter == diameter, i18n.t(text)).clicked() {
                                        prefs.diameter = diameter;
                                    }
                                }
                            }
                            MeasureMode::Angle => {}
                            MeasureMode::Construct | MeasureMode::ConstructAngle => {
                                if t.construct_field(ui, i18n, unit) {
                                    action = Some(PanelAction::PlaceConstruct);
                                }
                            }
                            MeasureMode::Note => {
                                ui.label(i18n.t("panel.measure.note"));
                                let r = ui.add(egui::TextEdit::singleline(&mut prefs.note).desired_width(150.0));
                                if std::mem::take(&mut t.focus_text) {
                                    ui_kit::focus_field(ui.ctx(), &r, prefs.note.chars().count(), true);
                                }
                            }
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(t.hint(i18n)).size(12.0).weak());
                        if t.mode != MeasureMode::Measure {
                            if ui.button(i18n.t(if prefs.visible { "panel.measure.hide" } else { "panel.measure.show" })).clicked() {
                                action = Some(PanelAction::ToggleVisible);
                            }
                            if ui.add_enabled(has_annotations, egui::Button::new(i18n.t("panel.measure.clear_all"))).clicked() {
                                action = Some(PanelAction::ClearAll);
                            }
                        }
                        if ui.button(i18n.t("panel.button.done")).clicked() {
                            action = Some(PanelAction::Close);
                        }
                    });
                });
            });
        *self.annotation_prefs = prefs;
        *self.arrange = Some(Arrange::Measure(t));
        match action {
            Some(PanelAction::Place(kind)) => self.place_annotation(kind),
            Some(PanelAction::PullRadius { diameter }) => {
                self.annotation_prefs.diameter = diameter;
                if let Some(t) = self.measure_tool() {
                    let (circle, at) = (t.circle, t.points.first().map(|p| p.p));
                    *t = MeasureTool::new(MeasureMode::Radius);
                    t.circle = circle;
                    t.pull = at;
                }
            }
            Some(PanelAction::Restart) => {
                if let Some(t) = self.measure_tool() {
                    t.reset();
                }
            }
            Some(PanelAction::ToggleVisible) => self.annotation_prefs.visible ^= true,
            Some(PanelAction::PlaceConstruct) => self.construct_place(),
            Some(PanelAction::ClearAll) => {
                self.exec(if constructs { Command::ClearConstruct } else { Command::ClearAnnotations });
            }
            Some(PanelAction::Close) => *self.arrange = None,
            None => {}
        }
    }
}

// 永久標註疊圖不依賴工具是否開啟，view 每幀都畫。
impl ArrangeView<'_> {
    /// 永久標註與量測預覽的 3D 線段與點。
    pub(crate) fn annotation_overlays(&self, lines: &mut Vec<ThickLineSegment>, points: &mut Vec<PointMarker>) {
        let v = |p: Point| DVec3::from_array(p).as_vec3();
        let dot = |p: Point, color, size_px| PointMarker { pos: v(p), color, size_px, depth_test: false };
        let draw = |lines: &mut Vec<ThickLineSegment>, segments: &[[Point; 2]], color, width_px| {
            lines.extend(segments.iter().map(|s| ThickLineSegment { a: v(s[0]), b: v(s[1]), color, width_px, depth_test: false }));
        };
        if self.annotation_prefs.visible {
            for shape in self.core.doc.annotations.iter().filter_map(|x| x.kind.shape_with_unit(self.core.unit)) {
                draw(lines, &shape.segments, ANN_LINE, 1.6);
                if let Some(p) = shape.dot {
                    points.push(dot(p, ANN_LINE, 8.0));
                }
            }
            for (p, dir) in construct_lines(self.core.doc) {
                lines.extend(construct::long_line(&self.core.camera, p, dir, construct::LINE));
            }
        }
        let Some(Arrange::Measure(t)) = &self.arrange else { return };
        if let Some((AnnotationKind::Construct { p, dir }, _)) = t.construct_preview(&self.core) {
            lines.extend(construct::long_line(&self.core.camera, p, dir, ACTIVE_LINE));
        }
        match t.preview(&self.annotation_prefs).and_then(|k| k.shape_with_unit(self.core.unit)) {
            Some(shape) => draw(lines, &shape.segments, ACTIVE_LINE, 2.2),
            // 角度的第一邊還沒有夾角，只拉一條線
            None => {
                if let (MeasureMode::Angle, [vertex], Some(h)) = (t.mode, t.points.as_slice(), &t.hover) {
                    draw(lines, &[[vertex.p, h.point.as_dvec3().to_array()]], ACTIVE_LINE, 2.2);
                }
            }
        }
        if let Some(c) = t.circle {
            points.push(dot(c.center, FIRST_DOT, 10.0));
        }
        for (i, p) in t.points.iter().enumerate() {
            points.push(dot(p.p, if i == 0 { FIRST_DOT } else { SECOND_DOT }, 10.0));
        }
        if let Some(h) = &t.hover {
            points.push(PointMarker { pos: h.point, color: ACTIVE_LINE, size_px: 11.0, depth_test: false });
        }
    }
}

/// 吸附類型的提示 key（對應 `viewport::MeasureSnap`，不改 viewport crate）。
fn snap_hint_key(snap: MeasureSnap) -> &'static str {
    match snap {
        MeasureSnap::Vertex => "msg.measure.snap_vertex",
        MeasureSnap::Mid => "msg.measure.snap_mid",
        MeasureSnap::Center => "msg.measure.snap_center",
        MeasureSnap::FaceCenter => "msg.measure.snap_face_center",
        MeasureSnap::Edge => "msg.measure.snap_edge",
        MeasureSnap::Surface => "msg.measure.snap_surface",
        MeasureSnap::Ground => "msg.measure.snap_ground",
    }
}

fn result_text(t: &MeasureTool, i18n: &I18n, unit: geom::LengthUnit) -> Option<String> {
    match (t.points.as_slice(), t.circle) {
        ([a, b], _) => {
            let d = [0, 1, 2].map(|i| unit.format_mm((b.p[i] - a.p[i]).abs()));
            let dist = unit.format_mm(annot::distance(a.p, b.p));
            let mut text = i18n.t_args(
                "panel.measure.result_dist",
                &[("dist", &dist), ("dx", &d[0]), ("dy", &d[1]), ("dz", &d[2]), ("unit", unit.code())],
            );
            if let (Some(n1), Some(n2)) = (a.normal, b.normal) {
                let angle = annot::fmt_deg(annot::angle_between_deg(n1, n2));
                text.push_str(&i18n.t_args("panel.measure.result_face_angle", &[("angle", &angle)]));
            }
            Some(text)
        }
        ([_], Some(c)) => Some(i18n.t_args(
            "panel.measure.result_radius",
            &[("radius", &unit.format_mm(c.radius)), ("diameter", &unit.format_mm(c.radius * 2.0)), ("unit", unit.code())],
        )),
        _ => None,
    }
}

fn measure_buttons(ui: &mut egui::Ui, i18n: &I18n, t: &MeasureTool, action: &mut Option<PanelAction>) {
    match (t.points.as_slice(), t.circle) {
        ([a, b], _) => {
            let dim = AnnotationKind::Dim { a: a.p, b: b.p, offset: Some(annot::DIM_OFFSET), label: None };
            if ui.add_enabled(dim.validate().is_ok(), egui::Button::new(i18n.t("panel.measure.pin"))).clicked() {
                *action = Some(PanelAction::Place(dim));
            }
            if let (Some(n1), Some(n2)) = (a.normal, b.normal)
                && let Some(angle) = annot::face_angle(a.p, n1, b.p, n2)
                && ui.button(i18n.t("panel.measure.pin_angle")).clicked()
            {
                *action = Some(PanelAction::Place(angle));
            }
        }
        ([_], Some(_)) => {
            for (diameter, text) in [(false, "panel.measure.pull_radius"), (true, "panel.measure.pull_diameter")] {
                if ui.button(i18n.t(text)).clicked() {
                    *action = Some(PanelAction::PullRadius { diameter });
                }
            }
        }
        _ => return,
    }
    if ui.button(i18n.t("panel.measure.restart")).clicked() {
        *action = Some(PanelAction::Restart);
    }
}

/// 以 `at` 為中心的小標籤。量測中的數值標籤常在游標正下方，`interactive` 須為 false 才不會吃掉點擊。
fn label_area(ctx: &Context, id: Id, at: egui::Pos2, edge: Color32, interactive: bool, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(id).order(Order::Background).interactable(interactive).pivot(Align2::CENTER_CENTER).fixed_pos(at).show(ctx, |ui| {
        egui::Frame::NONE
            .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 235))
            .stroke(Stroke::new(1.0, edge))
            .corner_radius(5.0)
            .inner_margin(Margin::symmetric(6, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    add(ui);
                });
            });
    });
}
