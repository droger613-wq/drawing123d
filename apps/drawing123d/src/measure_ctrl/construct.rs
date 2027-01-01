//! 輔助線（捲尺、量角器）：點選邊或點、跟著游標拉開、輸入距離或角度，再放下。

use super::{ACTIVE, MeasureMode, MeasureTool, Picked, Point, TITLE, label_area};
use crate::arrange_ctrl::{ArrangeCore, ArrangeCtx};
use doc::annot::{self, AnnotationKind};
use doc::{Doc, construction};
use egui::{Context, Id, Key, Pos2, RichText};
use geom::LengthUnit;
use glam::DVec3;
use i18n::I18n;
use ui_kit::{num_field_length, num_field_unit};
use viewport::Camera;
use viewport::measure::{MeasurePick, MeasureSnap};
use viewport_egui::ThickLineSegment;

pub(super) const LINE: [f32; 4] = [0.42, 0.36, 0.62, 0.85];

/// 量角器跟著游標時每次跳的角度。
const ANGLE_STEP: f64 = 15.0;

/// 正在拉的輔助線。
#[derive(Default)]
pub(super) struct Pulling {
    /// 第一下點在直線邊上時那條邊的方向。
    along: Option<Point>,
    cursor: Option<Point>,
    /// 游標沒有吸到點或邊，距離與角度可以靠向整數。
    free: bool,
    typed: String,
    focus: bool,
}

/// 文件裡的輔助線（通過的點與單位方向）。
pub(crate) fn construct_lines(doc: &Doc) -> impl Iterator<Item = (Point, Point)> + '_ {
    doc.annotations.iter().filter_map(|a| match &a.kind {
        AnnotationKind::Construct { p, dir } => {
            DVec3::from_array(*dir).try_normalize().map(|d| (*p, d.to_array()))
        }
        _ => None,
    })
}

/// 線上離鏡頭注視點最近的位置。
fn near_target(camera: &Camera, p: Point, dir: Point) -> DVec3 {
    let (p, d) = (DVec3::from_array(p), DVec3::from_array(dir));
    p + d * (camera.target.as_dvec3() - p).dot(d)
}

/// 看起來沒有盡頭的線；鏡頭後面的部分先切掉，否則投影會翻面。
pub(super) fn long_line(camera: &Camera, p: Point, dir: Point, color: [f32; 4]) -> Option<ThickLineSegment> {
    let eye = camera.pos.as_dvec3();
    let view = camera.target.as_dvec3() - eye;
    let dist = view.length().max(1.0);
    let fwd = view.try_normalize()?;
    let (mid, d) = (near_target(camera, p, dir), DVec3::from_array(dir));
    let (mut lo, mut hi) = (-60.0 * dist, 60.0 * dist);
    let (slope, start) = (d.dot(fwd), (mid - eye).dot(fwd) - dist * 0.02);
    if slope.abs() < 1e-9 {
        if start <= 0.0 {
            return None;
        }
    } else if slope > 0.0 {
        lo = lo.max(-start / slope);
    } else {
        hi = hi.min(-start / slope);
    }
    let at = |t: f64| (mid + d * t).as_vec3();
    (lo < hi).then(|| ThickLineSegment { a: at(lo), b: at(hi), color, width_px: 1.4, depth_test: false })
}

impl MeasureTool {
    pub(super) fn construct_hint(&self) -> &'static str {
        match (self.mode, self.points.len()) {
            (MeasureMode::ConstructAngle, 0) => "panel.measure.hint_construct_vertex",
            (MeasureMode::ConstructAngle, 1) => "panel.measure.hint_construct_arm",
            (MeasureMode::ConstructAngle, _) => "panel.measure.hint_construct_turn",
            (_, 0) => "panel.measure.hint_construct_start",
            _ if self.construct.along.is_some() => "panel.measure.hint_construct_pull",
            _ => "panel.measure.hint_construct_second",
        }
    }

    pub(super) fn construct_hover(&mut self, hover: Option<&MeasurePick>) {
        if let Some(h) = hover.filter(|_| self.mode.constructs()) {
            self.construct.cursor = Some(h.point.as_dvec3().to_array());
            self.construct.free = matches!(h.snap, MeasureSnap::Surface | MeasureSnap::Ground);
        }
    }

    /// 可以輸入數值的階段：平行線的距離或量角器的角度。
    fn construct_takes_number(&self) -> bool {
        match self.mode {
            MeasureMode::Construct => self.points.len() == 1 && self.construct.along.is_some(),
            MeasureMode::ConstructAngle => self.points.len() == 2,
            _ => false,
        }
    }

    /// 目前會放下的輔助線，和它的距離（mm）或角度（度）。
    pub(super) fn construct_preview(&self, core: &ArrangeCore) -> Option<(AnnotationKind, f64)> {
        let c = &self.construct;
        let snapping = c.free && core.snap_enabled;
        match (self.mode, self.points.as_slice()) {
            (MeasureMode::Construct, [first]) => {
                let cursor = c.cursor?;
                let Some(along) = c.along else {
                    return construction::through(first.p, cursor).map(|k| (k, annot::distance(first.p, cursor)));
                };
                let typed = geom::units::parse_length(&c.typed, core.unit);
                construction::parallel(first.p, along, cursor, typed, if snapping { core.snap_step } else { 0.0 })
            }
            (MeasureMode::ConstructAngle, [vertex, arm]) => {
                let typed = c.typed.trim().parse().ok();
                let normal = vertex.normal.unwrap_or([0.0, 0.0, 1.0]);
                let cursor = c.cursor.unwrap_or(arm.p);
                construction::angled(vertex.p, arm.p, normal, cursor, typed, if snapping { ANGLE_STEP } else { 0.0 })
            }
            _ => None,
        }
    }

    /// 面板上的距離或角度欄；按 Enter 或「放置」回 `true`。
    pub(super) fn construct_field(&mut self, ui: &mut egui::Ui, i18n: &I18n, unit: LengthUnit) -> bool {
        if !self.construct_takes_number() {
            return false;
        }
        let c = &mut self.construct;
        let (value, resp) = if self.mode == MeasureMode::Construct {
            num_field_length(ui, i18n.t("panel.measure.construct_distance"), &mut c.typed, 80.0, unit)
        } else {
            num_field_unit(ui, i18n.t("panel.measure.construct_angle"), &mut c.typed, 56.0, "°")
        };
        if std::mem::take(&mut c.focus) {
            ui_kit::focus_field(ui.ctx(), &resp, c.typed.chars().count(), false);
        }
        let entered = value.is_some() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.button(i18n.t("panel.measure.construct_place")).clicked() || entered
    }
}

impl ArrangeCtx<'_> {
    pub(super) fn construct_click(&mut self, pick: &MeasurePick) {
        let picked = Picked {
            p: pick.point.as_dvec3().to_array(),
            normal: pick.normal.map(|n| n.as_dvec3().to_array()),
        };
        let Some(t) = self.measure_tool() else { return };
        t.construct_hover(Some(pick));
        match (t.mode, t.points.len()) {
            (MeasureMode::Construct, 0) => {
                // 點在端點上就拉兩點的線，點在邊上才拉平行線
                let on_edge = matches!(pick.snap, MeasureSnap::Edge | MeasureSnap::Mid);
                t.construct.along = pick.dir.filter(|_| on_edge).map(|d| d.as_dvec3().to_array());
                t.points.push(picked);
            }
            (MeasureMode::ConstructAngle, 0) => t.points.push(picked),
            (MeasureMode::ConstructAngle, 1) => {
                if annot::distance(t.points[0].p, picked.p) < 1e-4 {
                    self.set_err(self.core.i18n.t("err.measure.arm_at_vertex").to_owned());
                } else {
                    t.points.push(picked);
                }
            }
            _ => self.construct_place(),
        }
    }

    pub(super) fn construct_place(&mut self) {
        let Some(crate::arrange_ctrl::Arrange::Measure(t)) = &*self.arrange else { return };
        match t.construct_preview(&self.core) {
            Some((kind, _)) => {
                if let Some(t) = self.measure_tool() {
                    t.reset();
                }
                self.place_annotation(kind);
            }
            None => self.set_err(self.core.i18n.t("err.measure.construct_direction").to_owned()),
        }
    }

    /// 沒有欄位在輸入時直接打數字；不在拉輔助線時回 `false`。
    pub(crate) fn construct_type(&mut self, text: &str) -> bool {
        let Some(t) = self.measure_tool().filter(|t| t.construct_takes_number()) else { return false };
        t.construct.typed = text.to_owned();
        t.construct.focus = true;
        true
    }

    /// 拉線時的距離或角度；工具開著時每條輔助線多一個刪除鈕。
    pub(super) fn construct_labels(&self, ctx: &Context, screen: &impl Fn(Point) -> Option<Pos2>, remove: &mut Option<String>) {
        let Some(crate::arrange_ctrl::Arrange::Measure(t)) = &*self.arrange else { return };
        if !t.mode.constructs() {
            return;
        }
        for a in self.core.doc.annotations.iter().filter(|_| self.annotation_prefs.visible && t.points.is_empty()) {
            let AnnotationKind::Construct { p, dir } = a.kind else { continue };
            let Some(at) = screen(near_target(&self.core.camera, p, dir).to_array()) else { continue };
            label_area(ctx, Id::unique(("construct", a.id.as_str())), at, TITLE, true, |ui| {
                if ui.small_button("×").on_hover_text(self.core.i18n.t("panel.measure.delete_construct_tip")).clicked() {
                    *remove = Some(a.id.clone());
                }
            });
        }
        let Some((_, value)) = t.construct_preview(&self.core) else { return };
        let Some(at) = t.construct.cursor.and_then(screen) else { return };
        let text = if t.mode == MeasureMode::ConstructAngle {
            format!("{}°", annot::fmt_deg(value))
        } else {
            format!("{} {}", self.core.unit.format_mm(value), self.core.unit.code())
        };
        label_area(ctx, Id::unique("construct_badge"), at, ACTIVE, false, |ui| {
            ui.label(RichText::new(text).size(13.0).strong().color(ACTIVE));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// 方塊頂面的前緣拉一條平行線，輸入 7 就離 7 mm。
    #[test]
    fn pulling_a_guide_line_from_a_box_edge() {
        use crate::app::App;
        use crate::arrange_ctrl::Arrange;
        use session::Command;
        let (w, h) = (1000.0, 700.0);
        let mut app = App::new();
        app.exec(Command::AddPrim { kind: geom::PrimKind::Box, params: Default::default(), t: Default::default() });
        crate::select_tests::fill_display_meshes(&mut app);
        app.toggle_measure(MeasureMode::Construct);
        let click = |app: &mut App, p: Vec3, press: bool| {
            let s = app.camera.world_to_screen(p, w, h).expect("要在畫面內");
            let (orig, dir) = app.camera.ray_from_screen(s[0], s[1], w, h);
            app.arrange_hover(orig, dir, s[0], s[1], w, h);
            if press {
                app.arrange_click(orig, dir, s[0], s[1], w, h);
            }
        };
        click(&mut app, Vec3::new(4.0, -10.0, 20.0), true);
        click(&mut app, Vec3::new(4.0, 3.0, 20.0), false);
        app.pattern_type("7");
        click(&mut app, Vec3::new(4.0, 3.0, 20.0), true);
        let (p, dir) = construct_lines(app.doc()).next().unwrap_or_else(|| panic!("要放下輔助線：{}", app.status()));
        assert!((p[1] + 3.0).abs() < 1e-3 && (p[2] - 20.0).abs() < 1e-3, "{p:?}");
        assert!(dir[0].abs() > 0.999, "{dir:?}");
        assert!(matches!(&app.arrange, Some(Arrange::Measure(t)) if t.points.is_empty()), "放下後可以接著拉下一條");
        app.exec(Command::ClearAnnotations);
        assert_eq!(construct_lines(app.doc()).count(), 1, "清除標註不動輔助線");
        app.exec(Command::ClearConstruct);
        assert_eq!(construct_lines(app.doc()).count(), 0);
    }

    #[test]
    fn long_line_never_reaches_behind_the_camera() {
        let camera = Camera::default();
        let fwd = (camera.target - camera.pos).normalize();
        for dir in [DVec3::X, DVec3::Y, DVec3::Z, fwd.as_dvec3()] {
            let s = long_line(&camera, [0.0; 3], dir.to_array(), LINE).expect("通過畫面中間的線要看得到");
            for p in [s.a, s.b] {
                assert!((p - camera.pos).dot(fwd) > 0.0, "{dir:?}：{p:?}");
            }
            assert!(Vec3::distance(s.a, s.b) > camera.pos.distance(camera.target));
        }
    }
}
