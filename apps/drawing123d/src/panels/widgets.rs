//! 下方面板共用小元件：即時數值欄、面板標題、提示文字、底部浮動區容器。

use crate::chrome::floating_frame;
use egui::{Align2, Color32, Context, Id, Margin, Order, Rect, RichText, Ui, pos2, vec2};
use geom::LengthUnit;
use ui_kit::icons::Icons;
use ui_kit::{LIGHT_CAD, normalize_ime_digits, normalize_length_input};

pub(super) const TITLE: Color32 = Color32::from_rgb(29, 79, 148);

pub(super) fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}


/// 面板內的數值欄位：輸入當下即生效，中文輸入法的全形數字自動轉半形。
// 即時欄位與 ui-kit 的 num_field 不同：這裡輸入當下就生效（預覽即時變），
// 不等 Enter；解析失敗就維持舊值，不跳錯誤。
pub(super) fn live_field(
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
pub(super) fn live_field_length(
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

// 所有下方面板共用同一個浮動容器，位置與邊距一致，
// 面板之間切換時不會跳位。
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
