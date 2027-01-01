//! 移動或旋轉時順便複製：拖把手時按住 Ctrl（Mac 為 Cmd）或勾「移動時複製」，
//! 放開後還能改距離、往外多排幾份，或在原件與複本之間等分。

use super::state::App;
use doc::pattern::{MAX_COPIES, Pattern, PatternDir};
use doc::t_to_mat;
use eframe::egui::{self, Align2, Id, Margin, Rect, vec2};
use glam::{DMat4, DVec3};
use session::Command;
use ui_kit::{num_field_length, num_field_unit};

#[derive(Clone, Copy, Debug, PartialEq)]
enum CopyStep {
    Move(DVec3),
    Turn { axis: [f64; 3], deg: f64, pivot: [f64; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Amount,
    Times,
}

/// 剛做完、還能修改的一次複製。
pub(crate) struct CopySeries {
    /// 原件。
    ids: Vec<String>,
    step: CopyStep,
    times: u32,
    /// 在原件與最遠那一份之間等分；否則照同樣間距往外排。
    split: bool,
    /// 複製完成時的文件版次，文件又改過就不能再調整。
    rev: u64,
    amount_buf: String,
    times_buf: String,
    focus: Option<Field>,
}

impl CopySeries {
    /// 把移動或旋轉指令改成複製；縮放不適用。
    fn from_command(cmd: &Command) -> Option<Self> {
        let (ids, step) = match cmd {
            Command::Translate { ids, delta } => (ids, CopyStep::Move(DVec3::from_array(*delta))),
            Command::Rotate { ids, axis, angle_deg, pivot } => {
                (ids, CopyStep::Turn { axis: *axis, deg: *angle_deg, pivot: *pivot })
            }
            _ => return None,
        };
        Some(Self {
            ids: ids.clone(),
            step,
            times: 1,
            split: false,
            rev: 0,
            amount_buf: String::new(),
            times_buf: "1".into(),
            focus: None,
        })
    }

    fn amount(&self) -> f64 {
        match self.step {
            CopyStep::Move(d) => d.length(),
            CopyStep::Turn { deg, .. } => deg,
        }
    }

    /// 換成新的距離或角度，方向不變；沒有意義的值回 `false`。
    fn set_amount(&mut self, v: f64) -> bool {
        if !v.is_finite() || v.abs() < 1e-9 {
            return false;
        }
        match &mut self.step {
            CopyStep::Move(d) => *d = d.normalize_or_zero() * v,
            CopyStep::Turn { deg, .. } => *deg = v,
        }
        true
    }

    /// 換成陣列指令；繞超過一圈會疊在一起，回錯誤的翻譯 key。
    fn pattern(&self) -> Result<Pattern, &'static str> {
        let n = self.times;
        if n == 0 || n as usize > MAX_COPIES {
            return Err("err.copy_series.times");
        }
        let share = if self.split { 1.0 / f64::from(n) } else { 1.0 };
        match self.step {
            CopyStep::Move(d) => Ok(Pattern::Rect {
                dirs: vec![PatternDir { dir: d.normalize_or_zero().to_array(), spacing: d.length() * share, count: n + 1 }],
            }),
            CopyStep::Turn { axis, deg, pivot } => {
                let total = deg * share * f64::from(n);
                // 剛好一圈時最後一份和原件重疊，少放一份
                let full = (total.abs() - 360.0).abs() < 1e-6;
                if total.abs() > 360.0 + 1e-6 || (full && n < 2) {
                    return Err("err.copy_series.over_turn");
                }
                let count = if full { n } else { n + 1 };
                Ok(Pattern::Circular { point: pivot, axis, count, angle_deg: total })
            }
        }
    }
}

impl App {
    /// 把手放開：複製中就留下原件、在新位置放一份，否則照常移動。
    pub(super) fn finish_gizmo_drag(&mut self) {
        let copying = std::mem::take(&mut self.gizmo.copying);
        let Some(cmd) = self.gizmo.end_drag(self.doc_rev) else { return };
        match CopySeries::from_command(&cmd).filter(|_| copying) {
            Some(series) => self.run_copy_series(series, false),
            None => self.exec_gizmo(cmd),
        }
    }

    fn run_copy_series(&mut self, mut series: CopySeries, replace: bool) {
        let pattern = match series.pattern() {
            Ok(p) => p,
            Err(key) => {
                self.set_err(self.tr(key).to_owned());
                return;
            }
        };
        if replace {
            self.exec(Command::Undo);
        }
        self.exec(Command::Pattern { ids: series.ids.clone(), pattern });
        if self.status_is_err() {
            self.copy_series = None;
            return;
        }
        // 接下來多半要再動複本，不是原件
        self.session.selection.retain(|id| !series.ids.contains(id));
        series.rev = self.doc_rev;
        series.amount_buf = match series.step {
            CopyStep::Move(_) => self.unit().format_mm(series.amount()),
            CopyStep::Turn { .. } => doc::annot::fmt_deg(series.amount()),
        };
        series.times_buf = series.times.to_string();
        series.focus = None;
        self.copy_series = Some(series);
    }

    /// 還能調整剛才那次複製。
    pub(crate) fn copy_series_open(&self) -> bool {
        self.copy_series.as_ref().is_some_and(|s| s.rev == self.doc_rev)
            && self.gizmo.enabled
            && self.sketch_session.is_none()
            && self.feature_session.is_none()
            && self.arrange.is_none()
    }

    /// 剛複製完直接打字：數字改距離，`x5` 往外排五份，`/5` 中間等分成五段。
    pub(crate) fn copy_series_type(&mut self, text: &str) {
        let Some(s) = self.copy_series.as_mut() else { return };
        let text = text.trim();
        let digits = text.trim_start_matches(['x', 'X', '*', '/', '×', '÷']);
        if digits.len() == text.len() {
            s.amount_buf = text.to_owned();
            s.focus = Some(Field::Amount);
        } else {
            s.split = text.starts_with(['/', '÷']);
            s.times_buf = digits.trim().to_owned();
            s.focus = Some(Field::Times);
        }
    }

    /// 拖拉複製中：原件留在原位，這裡給各最上層物體複本的位移。
    pub(super) fn copy_ghosts(&self) -> Vec<(String, Vec<DMat4>)> {
        if !self.gizmo.copying {
            return Vec::new();
        }
        let ghost = |n: &doc::SceneNode| {
            let moved = self.gizmo.preview_top_matrix(n)?;
            Some((n.id().to_owned(), vec![moved * t_to_mat(n.transform()).inverse()]))
        };
        self.session.doc.nodes.iter().filter_map(ghost).collect()
    }

    /// 左下角的複製列：勾選「移動時複製」，複製完可改距離與份數。
    pub(super) fn copy_series_ui(&mut self, ctx: &egui::Context, stage: Rect) {
        let open = self.copy_series_open();
        if !self.gizmo.enabled || self.selection().is_empty() || self.feature_session.is_some() {
            return;
        }
        let unit = self.unit();
        let mut series = self.copy_series.take();
        let mut change = false;
        egui::Area::new(Id::unique("copy_series"))
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(stage.left_bottom() + vec2(12.0, -10.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                crate::chrome::floating_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.gizmo.copy_mode, self.i18n.t("panel.copy.toggle"))
                            .on_hover_text(self.i18n.t_args("panel.copy.toggle_tip", &[("mod", i18n::MOD_KEY)]));
                        if let Some(s) = series.as_mut().filter(|_| open) {
                            ui.separator();
                            change = s.fields_ui(ui, &self.i18n, unit);
                        }
                    });
                });
            });
        match series {
            Some(s) if change => {
                self.copy_series = Some(s.clone_for_retry());
                self.run_copy_series(s, true);
            }
            other => self.copy_series = other,
        }
    }
}

impl CopySeries {
    /// 份數不合理時保留原本那次，使用者改個數字就好。
    fn clone_for_retry(&self) -> Self {
        Self {
            ids: self.ids.clone(),
            amount_buf: self.amount_buf.clone(),
            times_buf: self.times_buf.clone(),
            focus: None,
            ..*self
        }
    }

    /// 距離（角度）、份數與排法；有改動回 `true`。
    fn fields_ui(&mut self, ui: &mut egui::Ui, i18n: &i18n::I18n, unit: geom::LengthUnit) -> bool {
        let mut change = false;
        let (amount, resp) = match self.step {
            CopyStep::Move(_) => num_field_length(ui, i18n.t("panel.copy.distance"), &mut self.amount_buf, 72.0, unit),
            CopyStep::Turn { .. } => num_field_unit(ui, i18n.t("panel.copy.angle"), &mut self.amount_buf, 48.0, "°"),
        };
        if self.focus == Some(Field::Amount) {
            ui_kit::focus_field(ui.ctx(), &resp, self.amount_buf.chars().count(), false);
        }
        if let Some(v) = amount
            && (v - self.amount()).abs() > 1e-6
        {
            change |= self.set_amount(v);
        }
        let (times, resp) =
            num_field_unit(ui, i18n.t("panel.copy.times"), &mut self.times_buf, 40.0, i18n.t("panel.copy.times_unit"));
        let typed = self.focus == Some(Field::Times);
        if typed {
            ui_kit::focus_field(ui.ctx(), &resp, self.times_buf.chars().count(), false);
        }
        self.focus = None;
        for (split, key, tip) in [
            (false, "panel.copy.outward", "panel.copy.outward_tip"),
            (true, "panel.copy.between", "panel.copy.between_tip"),
        ] {
            if ui.selectable_label(self.split == split, i18n.t(key)).on_hover_text(i18n.t(tip)).clicked() && self.split != split {
                self.split = split;
                change |= self.times > 1;
            }
        }
        if let Some(v) = times.filter(|v| *v >= 0.0 && *v <= 1e6) {
            let n = v.round() as u32;
            change |= n != self.times;
            self.times = n;
        }
        change
    }
}

#[cfg(test)]
#[path = "copy_series_tests.rs"]
mod tests;
