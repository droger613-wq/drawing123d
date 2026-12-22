//! 多剖面放樣：沿切面方向等距切數刀，每刀取外輪廓擬合成一張草圖，再交給既有的放樣工具。

use super::{Fitted, Plane, SectionSketch, GOOD, TOLERANCE_RANGE, WARN};
use crate::panels::hint_text;
use egui::Ui;
use geom::{LengthUnit, SketchEntity};
use glam::{DMat4, DVec3};
use i18n::I18n;
use meshfit::{section_cut, SectionChain};
use ui_kit::num_field_value;
use viewport_egui::ThickLineSegment;

const DEFAULT_COUNT: usize = 3;
const COUNT_RANGE: std::ops::RangeInclusive<f64> = 2.0..=20.0;
/// 起點與終點預設往內縮的比例：貼著網格端面切不到東西。
const INSET: f64 = 0.05;

pub(super) struct Slice {
    pub pos: f64,
    frame: DMat4,
    chains: Vec<SectionChain>,
    /// 外輪廓擬合出的圖元；切不出封閉輪廓時是空的。
    pub entities: Vec<SketchEntity>,
    /// 沒放進草圖的其他折線數。
    pub others: usize,
}

pub(super) struct Loft {
    pub on: bool,
    pub count: usize,
    /// 各平面自己的起點與終點（mm）；索引見 `Plane::slot`。
    pub from: [f64; 4],
    pub to: [f64; 4],
    pub slices: Vec<Slice>,
    /// `slices` 是用哪組輸入算的。
    key: Option<(Plane, u64, u64, usize, u64, bool, u32)>,
}

impl Loft {
    pub(super) fn new(lo: DVec3, hi: DVec3) -> Self {
        let inset = (hi - lo) * INSET;
        Self { on: false, count: DEFAULT_COUNT, from: (lo + inset).extend(0.0).to_array(), to: (hi - inset).extend(0.0).to_array(), slices: Vec::new(), key: None }
    }

    /// 第 `slot` 個平面的可動範圍變了，起點與終點回到預設。
    pub(super) fn reset_slot(&mut self, slot: usize, lo: f64, hi: f64) {
        let inset = (hi - lo) * INSET;
        self.from[slot] = lo + inset;
        self.to[slot] = hi - inset;
    }

    pub(super) fn blocked_key(&self) -> Option<&'static str> {
        if self.slices.is_empty() {
            return Some("panel.mesh.section_moving");
        }
        let (first, last) = (self.slices.first()?.pos, self.slices.last()?.pos);
        if (last - first).abs() < 1e-6 {
            return Some("panel.mesh.loft_same");
        }
        self.slices.iter().any(|s| s.entities.is_empty()).then_some("panel.mesh.loft_bad_slice")
    }
}

/// 折線圍出的面積（不分方向）。
fn area(chain: &SectionChain) -> f64 {
    let p = &chain.points;
    let twice: f64 = (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    twice.abs() * 0.5
}

impl SectionSketch {
    /// 輸入有變且沒有在拖曳時，重切並擬合所有剖面。
    pub(super) fn refresh_loft(&mut self, dragging: bool) {
        let slot = self.plane.slot();
        let (from, to) = (self.loft.from[slot], self.loft.to[slot]);
        let (tol, turned) = (self.tolerance.to_bits(), self.tilted.rev);
        let key = (self.plane, from.to_bits(), to.to_bits(), self.loft.count, tol, self.spline, turned);
        if self.loft.key == Some(key) {
            return;
        }
        if dragging {
            self.loft.slices.clear();
            self.loft.key = None;
            return;
        }
        let steps = (self.loft.count - 1) as f64;
        self.loft.slices = (0..self.loft.count).map(|i| self.slice_at(from + (to - from) * i as f64 / steps)).collect();
        self.loft.key = Some(key);
    }

    fn slice_at(&self, pos: f64) -> Slice {
        let frame = self.frame_at(pos);
        let chains = section_cut(&self.mesh, &(frame.inverse() * self.world).to_cols_array(), 0.0);
        let outer = chains.iter().filter(|c| c.closed).max_by(|a, b| area(a).total_cmp(&area(b)));
        let entities = outer.map_or_else(Vec::new, |c| Fitted::new(std::slice::from_ref(c), self.tolerance, self.spline).entities);
        let others = chains.len().saturating_sub(usize::from(!entities.is_empty()));
        Slice { pos, frame, chains, entities, others }
    }

    /// 由起點到終點的各張草圖（放樣依這個順序）。
    pub(super) fn loft_sketches(&self) -> Vec<(geom::Transform, Vec<SketchEntity>)> {
        self.loft.slices.iter().map(|s| (doc::mat_to_t(s.frame), s.entities.clone())).collect()
    }

    pub(crate) fn create_label_key(&self) -> &'static str {
        if self.loft.on { "panel.mesh.loft_create" } else { "panel.mesh.section_create" }
    }

    pub(super) fn loft_ui(&mut self, ui: &mut Ui, i18n: &I18n, unit: LengthUnit, width: f32) {
        let slot = self.plane.slot();
        let name = self.plane.position_name(i18n);
        let (lo, hi) = self.range[slot];
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.mesh.loft_count"));
            if let (Some(v), _) = num_field_value(ui, "loft_count", self.loft.count as f64, COUNT_RANGE, 0, "", 48.0) {
                self.loft.count = v.round() as usize;
            }
        });
        let range = unit.from_mm(lo)..=unit.from_mm(hi);
        for (key, salt, value) in [
            ("panel.mesh.loft_from", "loft_from", &mut self.loft.from[slot]),
            ("panel.mesh.loft_to", "loft_to", &mut self.loft.to[slot]),
        ] {
            ui.horizontal(|ui| {
                ui.label(i18n.t_args(key, &[("axis", name)]));
                ui.spacing_mut().slider_width = (width - 190.0).clamp(90.0, 320.0);
                let mut slid = *value;
                if ui.add(egui::Slider::new(&mut slid, lo..=hi).show_value(false).max_decimals(2)).changed() {
                    *value = slid.clamp(lo, hi);
                }
                if let (Some(v), _) =
                    num_field_value(ui, (salt, slot), unit.from_mm(*value), range.clone(), unit.decimals(), unit.code(), 72.0)
                {
                    *value = unit.to_mm(v).clamp(lo, hi);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(i18n.t("panel.mesh.section_tolerance")).on_hover_text(i18n.t("panel.mesh.section_tolerance_tip"));
            if let (Some(v), _) = num_field_value(ui, "section_tolerance", self.tolerance, TOLERANCE_RANGE, 3, "mm", 64.0) {
                self.tolerance = v;
                // 單一剖面的結果也要跟著重算
                self.fitted = None;
            }
        });
        self.refresh_loft(ui.input(|i| i.pointer.any_down()));
        ui.scope(|ui| {
            ui.set_max_width(width);
            self.loft_result_ui(ui, i18n, unit);
        });
    }

    fn loft_result_ui(&self, ui: &mut Ui, i18n: &I18n, unit: LengthUnit) {
        match self.loft.blocked_key() {
            Some(key) => {
                ui.colored_label(WARN, i18n.t(key));
                if let Some(s) = self.loft.slices.iter().find(|s| s.entities.is_empty()) {
                    let pos = format!("{:.*} {}", unit.decimals(), unit.from_mm(s.pos), unit.code());
                    hint_text(ui, i18n.t_args("panel.mesh.loft_bad_at", &[("pos", &pos)]));
                }
            }
            None => {
                let count = self.loft.slices.len().to_string();
                ui.colored_label(GOOD, i18n.t_args("panel.mesh.loft_ready", &[("count", &count)]));
            }
        }
        let others: usize = self.loft.slices.iter().map(|s| s.others).sum();
        if others > 0 {
            ui.colored_label(WARN, i18n.t_args("panel.mesh.loft_holes", &[("count", &others.to_string())]));
        }
    }

    pub(super) fn loft_overlays(&self, lines: &mut Vec<ThickLineSegment>) {
        for s in &self.loft.slices {
            self.draw_slice(lines, &s.frame, &s.chains, &s.entities);
        }
    }
}
