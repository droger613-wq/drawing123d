//! 偏差熱力圖視窗：選一個網格和一個實體，實體依到網格的距離分色。
//! 只讀文件，不改任何物件；入口在「測量/標註」工具列。

use viewport::deviation::{Deviation, DeviationError};
use egui::{Color32, Ui};
use glam::Vec3;
use i18n::I18n;
use ui_kit::num_field_value;
use viewport_egui::SketchFillOverlay;

#[cfg(test)]
mod tests;

const DEFAULT_TOLERANCE: f64 = 0.1;
const TOLERANCE_RANGE: std::ops::RangeInclusive<f64> = 0.001..=100.0;
/// 各色帶上限是容許偏差的幾倍；超過最後一帶算紅色。
const BANDS: [f64; 3] = [1.0, 2.0, 4.0];
const COLORS: [[f32; 3]; 4] = [[0.16, 0.66, 0.30], [0.96, 0.82, 0.12], [0.98, 0.50, 0.08], [0.86, 0.14, 0.14]];

/// 一次比對的結果。`signature` 是輸入的指紋，沒變就沿用。
pub(crate) struct Shown {
    pub signature: String,
    /// 原網格的節點 id。
    pub reference: String,
    pub result: Result<Deviation, DeviationError>,
}

pub(crate) struct DeviationState {
    pub open: bool,
    tolerance: f64,
    pub shown: Option<Shown>,
}

impl Default for DeviationState {
    fn default() -> Self {
        Self { open: false, tolerance: DEFAULT_TOLERANCE, shown: None }
    }
}

fn band(dist: f64, tolerance: f64) -> usize {
    BANDS.iter().position(|&k| dist <= k * tolerance).unwrap_or(BANDS.len())
}

impl DeviationState {
    pub(crate) fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.shown = None;
        }
    }

    fn deviation(&self) -> Option<&Deviation> {
        self.shown.as_ref()?.result.as_ref().ok()
    }

    /// 比對中要暫時不畫的物件（原網格）。
    pub(crate) fn hides(&self, top_id: &str) -> bool {
        self.open && self.deviation().is_some() && self.shown.as_ref().is_some_and(|s| s.reference == top_id)
    }

    /// 每個色帶一組半透明三角面。
    pub(crate) fn overlay(&self, fills: &mut Vec<SketchFillOverlay>) {
        let Some(d) = self.deviation().filter(|_| self.open) else { return };
        let mut tris: [Vec<[f32; 3]>; 4] = Default::default();
        for p in &d.patches {
            tris[band(p.dist, self.tolerance)].extend(p.tri.map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32).to_array()));
        }
        for (tris, [r, g, b]) in tris.into_iter().zip(COLORS) {
            if !tris.is_empty() {
                fills.push(SketchFillOverlay { tris, color: [r, g, b, 0.92] });
            }
        }
    }

    pub(crate) fn body(&mut self, ui: &mut Ui, i18n: &I18n, blocked: Option<&'static str>) {
        if let Some(key) = blocked {
            ui.label(i18n.t(key));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(i18n.t("analysis.deviation_tolerance"));
            if let (Some(v), _) = num_field_value(ui, "deviation_tolerance", self.tolerance, TOLERANCE_RANGE, 3, "mm", 64.0) {
                self.tolerance = v;
            }
        });
        let Some(d) = self.deviation() else { return };
        let t = self.tolerance;
        let ranges = [
            format!("≤ {t:.3} mm"),
            format!("{:.3} – {:.3} mm", t, 2.0 * t),
            format!("{:.3} – {:.3} mm", 2.0 * t, 4.0 * t),
            format!("> {:.3} mm", 4.0 * t),
        ];
        for (text, [r, g, b]) in ranges.iter().zip(COLORS) {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                let color = Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
                ui.painter().rect_filled(rect, 3.0, color);
                ui.label(text);
            });
        }
        let mm = |v: f64| format!("{v:.3} mm");
        ui.separator();
        ui.strong(i18n.t_args("analysis.deviation_within", &[("percent", &format!("{:.1}", d.within(t) * 100.0))]));
        ui.label(i18n.t_args("analysis.deviation_stats", &[("mean", &mm(d.mean)), ("max", &mm(d.max))]));
        ui.label(i18n.t_args("analysis.deviation_missing", &[("p95", &mm(d.missing_p95)), ("max", &mm(d.missing_max))]));
        ui.weak(i18n.t("analysis.deviation_hidden"));
    }
}
