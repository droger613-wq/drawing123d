//! 剖面重建：在網格上切一刀，把剖面擬合成草圖的直線、圓弧與圓，再接一般的草圖編輯與擠出。
//! 切割與擬合在 `meshfit`；這裡只管平面、容差、預覽與「建立草圖」。
//! 是「網格轉實體」面板的一個選項，狀態放在 `MeshTool` 內，原網格保留不動。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::panels::hint_text;
use egui::{Color32, Ui};
use geom::sketch::{new_entity_id, sample_entity};
use geom::{decode_mesh_b64, Geom, LengthUnit, SketchEntity, WeldedMesh};
use glam::{DMat4, DVec3, Vec3};
use i18n::I18n;
use meshfit::{fit_section, fit_section_spline, section_cut, SectionChain, DEFAULT_SECTION_TOLERANCE};
use ui_kit::num_field_value;
use viewport::subpick::frame_from_face;
use viewport_egui::ThickLineSegment;

mod loft;
#[cfg(test)]
mod tests;

const GOOD: Color32 = Color32::from_rgb(20, 130, 50);
const WARN: Color32 = Color32::from_rgb(176, 96, 0);
/// 容差輸入範圍（mm）。
const TOLERANCE_RANGE: std::ops::RangeInclusive<f64> = 0.001..=5.0;
/// 短於「容差 × 此倍數」的折線當碎屑，不擬合。
const MIN_LENGTH_FACTOR: f64 = 5.0;

const FRAME_LINE: [f32; 4] = [0.35, 0.45, 0.60, 0.80];
const CUT_LINE: [f32; 4] = [0.10, 0.12, 0.14, 0.90];
const FIT_STRAIGHT: [f32; 4] = [0.18, 0.44, 0.88, 1.0];
const FIT_ROUND: [f32; 4] = [1.0, 0.48, 0.09, 1.0];

/// 剖面平面：世界座標的三個軸向平面，朝向與新增草圖時的水平／正面／側面相同。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Plane {
    Xy,
    Xz,
    Yz,
}

/// 平面選項：（平面、名稱 key），顯示時才翻譯。
const PLANES: [(Plane, &str); 3] = [
    (Plane::Xy, "panel.mesh.section_plane_xy"),
    (Plane::Xz, "panel.mesh.section_plane_xz"),
    (Plane::Yz, "panel.mesh.section_plane_yz"),
];

impl Plane {
    /// 平面沿哪個世界軸移動。
    fn axis(self) -> usize {
        match self {
            Plane::Yz => 0,
            Plane::Xz => 1,
            Plane::Xy => 2,
        }
    }

    fn normal(self) -> Vec3 {
        match self {
            Plane::Xy => Vec3::Z,
            Plane::Xz => Vec3::NEG_Y,
            Plane::Yz => Vec3::X,
        }
    }
}

/// 一次擬合的結果。
#[derive(Default)]
struct Fitted {
    entities: Vec<SketchEntity>,
    /// 取樣點到圖元的最大誤差（mm）。
    max: f64,
    /// 擬合失敗、沒放進草圖的折線數。
    failed: usize,
    /// 太短而略過的折線數。
    dropped: usize,
}

impl Fitted {
    fn new(chains: &[SectionChain], tolerance: f64, spline: bool) -> Self {
        let mut seq = 0;
        let mut out = Self::default();
        for chain in chains {
            if chain.length() < MIN_LENGTH_FACTOR * tolerance {
                out.dropped += 1;
                continue;
            }
            let mut next = || new_entity_id(&mut seq);
            let fit = if spline {
                fit_section_spline(chain, tolerance, &mut next)
            } else {
                fit_section(chain, tolerance, &mut next)
            };
            match fit {
                Ok(fit) => {
                    out.max = out.max.max(fit.max);
                    out.entities.extend(fit.entities);
                }
                Err(_) => out.failed += 1,
            }
        }
        out
    }

    fn splines(&self) -> usize {
        self.entities.iter().filter(|e| matches!(e, SketchEntity::Spline { .. })).count()
    }

    /// 直線、圓弧、圓的數量。
    fn counts(&self) -> [usize; 3] {
        let mut n = [0; 3];
        for e in &self.entities {
            match e {
                SketchEntity::Line { .. } => n[0] += 1,
                SketchEntity::Arc { .. } => n[1] += 1,
                SketchEntity::Circle { .. } => n[2] += 1,
                // 樣條另外算
                _ => {}
            }
        }
        n
    }
}

pub(crate) struct SectionSketch {
    mesh: WeldedMesh,
    world: DMat4,
    /// 網格的世界外框。
    lo: DVec3,
    hi: DVec3,
    plane: Plane,
    /// 三個平面各自的位置（mm），切換平面後回來仍在原處。
    pos: DVec3,
    tolerance: f64,
    /// 曲線段用樣條，不用圓弧。
    spline: bool,
    chains: Vec<SectionChain>,
    /// `chains` 是哪個平面與位置切出來的。
    cut_at: Option<(Plane, f64)>,
    fitted: Option<Fitted>,
    /// 多剖面放樣的設定；`loft.on` 時面板改走這條。
    loft: loft::Loft,
    /// 按了 Enter：下一次畫面板時建立草圖。
    create_requested: bool,
}

impl SectionSketch {
    /// `world` 是網格的世界矩陣。網格解不開或沒有頂點時回傳 `None`。
    pub(crate) fn new(geom: &Geom, world: DMat4) -> Option<Self> {
        let Geom::Mesh { data, .. } = geom else { return None };
        let raw = decode_mesh_b64(data).ok()?;
        // 帶 UV 的網格同一點會有好幾個頂點，沒焊接就串不成封閉折線
        let mesh = geom::mesh_ops::weld(&raw.positions, &raw.indices);
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for p in mesh.positions.chunks_exact(3) {
            let w = world.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
            lo = lo.min(w);
            hi = hi.max(w);
        }
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let mut out = Self {
            mesh,
            world,
            lo,
            hi,
            plane: Plane::Xy,
            pos: (lo + hi) * 0.5,
            tolerance: DEFAULT_SECTION_TOLERANCE,
            spline: false,
            chains: Vec::new(),
            cut_at: None,
            fitted: None,
            create_requested: false,
            loft: loft::Loft::new(lo, hi),
        };
        out.refresh(false);
        Some(out)
    }

    /// 草圖平面的世界矩陣；原點在網格中心的投影，進草圖時鏡頭會對著網格。
    fn frame(&self) -> DMat4 {
        self.frame_at(self.pos[self.plane.axis()])
    }

    fn frame_at(&self, pos: f64) -> DMat4 {
        let mut origin = (self.lo + self.hi) * 0.5;
        origin[self.plane.axis()] = pos;
        let mut m = DMat4::from_cols_array(&frame_from_face(Vec3::ZERO, self.plane.normal()));
        m.w_axis = origin.extend(1.0);
        m
    }

    /// 平面動過就重切，擬合較慢，等拖曳放開（`dragging` 為假）才做。
    fn refresh(&mut self, dragging: bool) {
        let at = (self.plane, self.pos[self.plane.axis()]);
        if self.cut_at != Some(at) {
            let to_plane = (self.frame().inverse() * self.world).to_cols_array();
            self.chains = section_cut(&self.mesh, &to_plane, 0.0);
            self.cut_at = Some(at);
            self.fitted = None;
        }
        if self.fitted.is_none() && !dragging {
            self.fitted = Some(Fitted::new(&self.chains, self.tolerance, self.spline));
        }
    }

    pub(crate) fn request_create(&mut self) {
        self.create_requested = true;
    }

    pub(crate) fn take_create_request(&mut self) -> bool {
        std::mem::take(&mut self.create_requested)
    }

    /// 現在不能建立草圖的原因（翻譯 key）；可以建立時是 `None`。
    pub(crate) fn blocked_key(&self) -> Option<&'static str> {
        if self.loft.on {
            return self.loft.blocked_key();
        }
        match &self.fitted {
            _ if self.chains.is_empty() => Some("panel.mesh.section_no_cut"),
            None => Some("panel.mesh.section_moving"),
            Some(f) if f.entities.is_empty() => Some("panel.mesh.section_not_fitted"),
            Some(_) => None,
        }
    }

    /// 平面、位置與容差的輸入，以及目前剖面的結果。`width` 是面板可用寬度。
    pub(crate) fn ui(&mut self, ui: &mut Ui, i18n: &I18n, unit: LengthUnit, width: f32) {
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.loft.on, false, i18n.t("panel.mesh.loft_single"));
            ui.radio_value(&mut self.loft.on, true, i18n.t("panel.mesh.loft_multi"));
        });
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.mesh.section_plane"));
            for (plane, label) in PLANES {
                ui.radio_value(&mut self.plane, plane, i18n.t(label));
            }
        });
        if ui.checkbox(&mut self.spline, i18n.t("panel.mesh.section_spline"))
            .on_hover_text(i18n.t("panel.mesh.section_spline_tip"))
            .changed()
        {
            self.fitted = None;
        }
        if self.loft.on {
            self.loft_ui(ui, i18n, unit, width);
            return;
        }
        self.position_row(ui, i18n, unit, width);
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.mesh.section_tolerance")).on_hover_text(i18n.t("panel.mesh.section_tolerance_tip"));
            if let (Some(v), _) = num_field_value(ui, "section_tolerance", self.tolerance, TOLERANCE_RANGE, 3, "mm", 64.0)
                && v != self.tolerance
            {
                self.tolerance = v;
                self.fitted = None;
            }
        });
        self.refresh(ui.input(|i| i.pointer.any_down()));
        ui.scope(|ui| {
            // 說明文字很長，限制寬度讓它自己換行，免得撐寬整個面板
            ui.set_max_width(width);
            self.result_ui(ui, i18n);
        });
    }

    fn position_row(&mut self, ui: &mut Ui, i18n: &I18n, unit: LengthUnit, width: f32) {
        let axis = self.plane.axis();
        let (lo, hi) = (self.lo[axis], self.hi[axis]);
        ui.horizontal(|ui| {
            ui.label(i18n.t_args("panel.mesh.section_position", &[("axis", ["X", "Y", "Z"][axis])]));
            ui.spacing_mut().slider_width = (width - 190.0).clamp(90.0, 320.0);
            let mut slid = self.pos[axis];
            if ui.add(egui::Slider::new(&mut slid, lo..=hi).show_value(false).max_decimals(2)).changed() {
                self.pos[axis] = slid.clamp(lo, hi);
            }
            let shown = unit.from_mm(self.pos[axis]);
            let range = unit.from_mm(lo)..=unit.from_mm(hi);
            // 三個平面各用自己的欄位，切換平面時輸入到一半的數字不會跑到別的軸
            if let (Some(v), _) =
                num_field_value(ui, ("section_position", axis), shown, range, unit.decimals(), unit.code(), 72.0)
            {
                self.pos[axis] = unit.to_mm(v).clamp(lo, hi);
            }
        });
    }

    fn result_ui(&self, ui: &mut Ui, i18n: &I18n) {
        let open = self.chains.iter().filter(|c| !c.closed).count();
        if let Some(f) = &self.fitted
            && !f.entities.is_empty()
        {
            let [lines, arcs, circles] = f.counts().map(|n| n.to_string());
            let max = format!("{:.3}", f.max);
            let text = i18n.t_args(
                "panel.mesh.section_result",
                &[("lines", &lines), ("arcs", &arcs), ("circles", &circles), ("max", &max)],
            );
            ui.colored_label(GOOD, text);
            if f.splines() > 0 {
                let count = f.splines().to_string();
                ui.colored_label(GOOD, i18n.t_args("panel.mesh.section_splines", &[("count", &count)]));
            }
        }
        if let Some(key) = self.blocked_key() {
            ui.colored_label(WARN, i18n.t(key));
        }
        if open > 0 {
            ui.colored_label(WARN, i18n.t_args("panel.mesh.section_open", &[("count", &open.to_string())]));
        }
        let (failed, dropped) = self.fitted.as_ref().map_or((0, 0), |f| (f.failed, f.dropped));
        if failed > 0 {
            ui.colored_label(WARN, i18n.t_args("panel.mesh.section_failed", &[("count", &failed.to_string())]));
        }
        if dropped > 0 {
            hint_text(ui, i18n.t_args("panel.mesh.section_dropped", &[("count", &dropped.to_string())]));
        }
        hint_text(ui, i18n.t("panel.mesh.section_hint"));
    }

    /// 平面外框、切出的折線，以及擬合後的直線（藍）與圓弧、圓（橘）。
    fn overlays(&self, lines: &mut Vec<ThickLineSegment>) {
        if self.loft.on {
            self.loft_overlays(lines);
            return;
        }
        let entities = self.fitted.as_ref().map_or(&[][..], |f| &f.entities);
        self.draw_slice(lines, &self.frame(), &self.chains, entities);
    }

    /// 一個剖面：平面外框、切出的折線與擬合結果。
    fn draw_slice(
        &self,
        lines: &mut Vec<ThickLineSegment>,
        frame: &DMat4,
        chains: &[SectionChain],
        entities: &[SketchEntity],
    ) {
        let mut path = |pts: &[[f64; 2]], closed: bool, color: [f32; 4], width_px: f32| {
            let at = |p: &[f64; 2]| frame.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3();
            let mut push = |a: &[f64; 2], b: &[f64; 2]| {
                lines.push(ThickLineSegment { a: at(a), b: at(b), color, width_px, depth_test: false });
            };
            pts.windows(2).for_each(|w| push(&w[0], &w[1]));
            if closed && let (Some(a), Some(b)) = (pts.last(), pts.first()) {
                push(a, b);
            }
        };
        path(&self.outline(frame), true, FRAME_LINE, 1.0);
        for c in chains {
            path(&c.points, c.closed, CUT_LINE, 1.0);
        }
        for e in entities {
            let color = if matches!(e, SketchEntity::Line { .. }) { FIT_STRAIGHT } else { FIT_ROUND };
            path(&sample_entity(e, 64), false, color, 3.0);
        }
    }

    /// 平面外框的四角（草圖局部座標），比網格外框大一成，薄網格也看得出平面在哪。
    fn outline(&self, frame: &DMat4) -> [[f64; 2]; 4] {
        let size = self.hi - self.lo;
        let half = frame.inverse().transform_vector3(size).abs() * 0.5 + DVec3::splat(size.max_element() * 0.05);
        [[-half.x, -half.y], [half.x, -half.y], [half.x, half.y], [-half.x, half.y]]
    }
}

impl ArrangeCtx<'_> {
    /// 建立草圖並進入編輯；不能建立時說明原因並回傳 `false`，工具留著。
    pub(crate) fn section_create(&mut self, s: &SectionSketch, now_sec: f64) -> bool {
        if let Some(key) = s.blocked_key() {
            self.set_err(self.core.i18n.t(key).to_owned());
            return false;
        }
        if s.loft.on {
            self.exits.push(ArrangeExit::CreateLoftSketches { sketches: s.loft_sketches() });
            return true;
        }
        let entities = s.fitted.as_ref().map(|f| f.entities.clone()).unwrap_or_default();
        self.exits.push(ArrangeExit::CreateSketch { t: doc::mat_to_t(s.frame()), entities, now_sec });
        true
    }
}

impl ArrangeView<'_> {
    pub(crate) fn section_overlays(&self, lines: &mut Vec<ThickLineSegment>) {
        if let Some(Arrange::Mesh(t)) = &self.arrange
            && let Some(s) = t.active_section()
        {
            s.overlays(lines);
        }
    }
}
