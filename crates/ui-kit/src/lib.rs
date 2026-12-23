//! V17 獨立 UI 元件庫與主題系統（參考 SolidCraft ui-kit／theme 分離設計，零 OCCT 依賴）。
mod anim_icons;
mod icon_names;
pub mod icons;
pub mod material_ui;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Vec2};
use std::sync::Arc;

pub struct ThemeTokens {
    pub panel_bg: Color32,
    pub panel_stroke: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_bg: Color32,
    pub ok_green: Color32,
    pub err_red: Color32,
}

pub const LIGHT_CAD: ThemeTokens = ThemeTokens {
    panel_bg: Color32::from_rgb(248, 250, 253),
    panel_stroke: Color32::from_rgb(208, 218, 230),
    text: Color32::from_rgb(30, 41, 59),
    muted: Color32::from_rgb(100, 116, 139),
    accent: Color32::from_rgb(37, 99, 235),
    accent_bg: Color32::from_rgb(219, 234, 254),
    ok_green: Color32::from_rgb(23, 180, 42),
    err_red: Color32::from_rgb(220, 38, 38),
};

/// 內嵌精簡版思源黑體 TC（Regular，子集化至繁體中文常用字；SIL OFL，授權見 assets/fonts/SourceHanSansTC-LICENSE.txt）。
pub const CJK_EMBEDDED_TC: &[u8] = include_bytes!("../assets/fonts/SourceHanSansTC-Regular-subset.otf");

/// 載入跨平台繁體中文字型與淺色 CAD 介面樣式。
pub fn configure_style_and_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // 內嵌字型優先於系統字型，三平台外觀一致；系統字型僅作為子集外字元的後備。
    fonts.font_data.insert("cjk_embedded".into(), Arc::new(FontData::from_static(CJK_EMBEDDED_TC)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            list.push("cjk_embedded".into());
        }
    }
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\msjh.ttc",
        r"C:\Windows\Fonts\msjhl.ttc",
        r"C:\Windows\Fonts\mingliu.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansTC-Regular.otf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("cjk".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.push("cjk".into());
            }
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.push("cjk".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
    // 主題釘死 Light：介面是淺色 CAD 配色，不跟隨系統深色模式。
    ctx.set_theme(egui::ThemePreference::Light);

    let mut style = (*ctx.style_of(egui::Theme::Light)).clone();
    style.visuals = egui::Visuals::light();
    style.visuals.window_fill = LIGHT_CAD.panel_bg;
    style.visuals.panel_fill = LIGHT_CAD.panel_bg;
    style.visuals.window_stroke = Stroke::new(1.0, LIGHT_CAD.panel_stroke);
    style.visuals.window_corner_radius = CornerRadius::same(8);
    style.visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    style.visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    style.visuals.widgets.active.corner_radius = CornerRadius::same(6);
    style.visuals.selection.bg_fill = LIGHT_CAD.accent_bg;
    style.visuals.selection.stroke = Stroke::new(1.0, LIGHT_CAD.accent);
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    // Dark 槽同套淺色 style：即使主題偏好被系統/持久化狀態翻轉，面板也不會變黑底。
    // 面板填色一律不透明（panel_bg alpha=255）：半透明填色在 WebGPU canvas
    // alpha 合成異常的環境會變黑，造成黑底黑字。
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

/// 將中文輸入法的全形數字與符號轉為標準半形數值字串（比照 V16 fieldLogic.ts）。
pub fn normalize_ime_digits(s: &str) -> String {
    s.chars()
        .filter_map(|ch| match ch {
            '０'..='９' => char::from_u32(('0' as u32) + (ch as u32 - '０' as u32)),
            '．' | '。' => Some('.'),
            '－' | '−' => Some('-'),
            '＋' => Some('+'),
            '0'..='9' | '.' | '-' | '+' => Some(ch),
            _ => None,
        })
        .collect()
}

/// IME 友善數值輸入欄：支援全形轉半形，按 Enter 送出確認。
pub fn num_field(ui: &mut egui::Ui, label: &str, buf: &mut String, width: f32) -> Option<f64> {
    num_field_unit(ui, label, buf, width, "").0
}

/// 長度輸入專用 normalize（0.26.0）：全形轉半形，並保留單位字母與 `'`、`"`
/// 讓 `2in`、`5cm`、`3"` 這類後綴覆寫打得進去；其餘字元剔除。
pub fn normalize_length_input(s: &str) -> String {
    s.chars()
        .filter_map(|ch| match ch {
            '０'..='９' => char::from_u32(('0' as u32) + (ch as u32 - '０' as u32)),
            '．' | '。' => Some('.'),
            '－' | '−' => Some('-'),
            '＋' => Some('+'),
            '0'..='9' | '.' | '-' | '+' | 'a'..='z' | 'A'..='Z' | '\'' | '"' | ' ' => Some(ch),
            _ => None,
        })
        .collect()
}

/// 長度欄位（0.26.0）：buffer 存「目前顯示單位」的字串，確認時回傳內部 mm。
/// 輸入中不重寫 buffer（避免捨入寫回與游標跳動）；呼叫端在單位切換或
/// 外部值同步時，以 `unit.format_mm(mm)` 重填 buffer。標籤旁顯示單位代號。
/// 輸入可帶後綴覆寫（`2in`、`5cm`），不帶後綴以目前單位解讀。
pub fn num_field_length(
    ui: &mut egui::Ui,
    label: &str,
    buf: &mut String,
    width: f32,
    unit: geom::LengthUnit,
) -> (Option<f64>, egui::Response) {
    let mut committed = None;
    let mut edit_resp = None;
    ui.horizontal(|ui| {
        let label_id = (!label.is_empty()).then(|| {
            ui.label(egui::RichText::new(label).color(LIGHT_CAD.muted).size(12.0)).id
        });
        let mut resp = ui.add_sized([width, 22.0], egui::TextEdit::singleline(buf));
        if let Some(id) = label_id {
            resp = resp.labelled_by(id);
        }
        disable_ime_while_focused(ui, &resp);
        if resp.changed() {
            let norm = normalize_length_input(buf);
            if norm != *buf {
                *buf = norm;
            }
        }
        let focus_id = resp.id.with("num_field_length_focus");
        let focused = resp.has_focus();
        let was_focused = ui.data_mut(|data| {
            let previous = data.get_temp::<bool>(focus_id).unwrap_or(false);
            data.insert_temp(focus_id, focused);
            previous
        });
        if was_focused && !focused && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            committed = geom::units::parse_length(buf, unit);
        }
        ui.label(egui::RichText::new(unit.code()).color(LIGHT_CAD.muted).size(11.5));
        edit_resp = Some(resp);
    });
    (committed, edit_resp.unwrap())
}

/// 數值欄位取得焦點時關閉輸入法（比照 V16「不受輸入法影響的數值欄位」），
/// 否則中文輸入法的組字事件會清掉欄位內容。需在該欄位繪製之後呼叫。
///
/// WASM（網頁版）除外：手機虛擬鍵盤只有在 egui 回報 IME 輸出時才會開啟
/// （eframe 會把隱藏的 input 元素 focus）；這裡若把 `o.ime` 清掉，eframe
/// 會把隱藏 input blur 掉、焦點回到 canvas，鍵盤永遠不跳出來。WASM 上
/// 欄位內容改由 `normalize_ime_digits` 過濾（全形轉半形、非數字剔除），
/// 桌面版行為不變。
pub fn disable_ime_while_focused(ui: &egui::Ui, resp: &egui::Response) {
    // WASM 上必須保留 IME 輸出，否則手機點數字欄位不會跳出虛擬鍵盤。
    #[cfg(not(target_arch = "wasm32"))]
    if resp.has_focus() {
        ui.ctx().output_mut(|o| o.ime = None);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (ui, resp);
}

/// 讓文字欄位取得焦點；`select_all` 為真時全選既有內容，否則游標移到結尾（接續打字用）。
pub fn focus_field(ctx: &egui::Context, resp: &egui::Response, len: usize, select_all: bool) {
    use egui::text::{CCursor, CCursorRange};
    resp.request_focus();
    let mut state = egui::TextEdit::load_state(ctx, resp.id).unwrap_or_default();
    let end = CCursor::new(len);
    let range = if select_all { CCursorRange::two(CCursor::default(), end) } else { CCursorRange::one(end) };
    state.cursor.set_char_range(Some(range));
    state.store(ctx, resp.id);
}

/// 帶單位顯示的 IME 友善數值輸入欄（按 Enter 或失焦且非 Esc 時可回傳確認數值）。
pub fn num_field_unit(
    ui: &mut egui::Ui,
    label: &str,
    buf: &mut String,
    width: f32,
    unit: &str,
) -> (Option<f64>, egui::Response) {
    let mut committed = None;
    let mut edit_resp = None;
    ui.horizontal(|ui| {
        let label_id = (!label.is_empty()).then(|| {
            ui.label(egui::RichText::new(label).color(LIGHT_CAD.muted).size(12.0)).id
        });
        let mut resp = ui.add_sized([width, 22.0], egui::TextEdit::singleline(buf));
        if let Some(id) = label_id {
            resp = resp.labelled_by(id);
        }
        disable_ime_while_focused(ui, &resp);
        if resp.changed() {
            let norm = normalize_ime_digits(buf);
            if norm != *buf {
                *buf = norm;
            }
        }
        // egui 可能連續兩幀回報 lost_focus，這裡只處理第一次離開焦點。
        let focus_id = resp.id.with("num_field_focus");
        let focused = resp.has_focus();
        let was_focused = ui.data_mut(|data| {
            let previous = data.get_temp::<bool>(focus_id).unwrap_or(false);
            data.insert_temp(focus_id, focused);
            previous
        });
        if was_focused && !focused && !ui.input(|i| i.key_pressed(egui::Key::Escape))
            && let Ok(v) = buf.trim().parse::<f64>()
            && v.is_finite()
        {
            committed = Some(v);
        }
        if !unit.is_empty() {
            ui.label(egui::RichText::new(unit).color(LIGHT_CAD.muted).size(11.5));
        }
        edit_resp = Some(resp);
    });
    (committed, edit_resp.unwrap())
}

/// 長度 DragValue（0.26.0）：`mm` 永遠是內部 mm，顯示目前單位值，
/// 拖曳速度與範圍依單位縮放；`suffix` 為真時欄位內帶單位代號。
pub fn drag_value_length(
    ui: &mut egui::Ui,
    mm: &mut f64,
    speed_mm: f64,
    range_mm: std::ops::RangeInclusive<f64>,
    unit: geom::LengthUnit,
    suffix: bool,
) -> egui::Response {
    let mut shown = unit.from_mm(*mm);
    let mut dv = egui::DragValue::new(&mut shown)
        .speed(speed_mm / unit.mm_per_unit())
        .range(unit.from_mm(*range_mm.start())..=unit.from_mm(*range_mm.end()))
        .max_decimals(unit.decimals());
    if suffix {
        dv = dv.suffix(format!(" {}", unit.code()));
    }
    let resp = ui.add(dv);
    if resp.changed() {
        *mm = unit.to_mm(shown);
    }
    resp
}

pub fn toolbar_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let text = egui::RichText::new(label).size(13.0).color(if active { LIGHT_CAD.accent } else { LIGHT_CAD.text });
    let btn = egui::Button::new(text)
        .fill(if active { LIGHT_CAD.accent_bg } else { Color32::WHITE })
        .stroke(Stroke::new(1.0, if active { LIGHT_CAD.accent } else { LIGHT_CAD.panel_stroke }));
    ui.add(btn)
}

/// 解析數值欄輸入：無效或非有限回傳 None（呼叫端還原原值），有效值夾到範圍內。
fn parse_num_field_value(buf: &str, range: &std::ops::RangeInclusive<f64>) -> Option<f64> {
    let v = buf.trim().parse::<f64>().ok()?;
    v.is_finite().then(|| v.clamp(*range.start(), *range.end()))
}

/// 單擊即可輸入的數值欄：給「值由文件／草稿衍生、確認才寫回」的欄位用，
/// buffer 由 egui 暫存自管，呼叫端不必保管字串。未取得焦點時顯示格式化
/// 的目前值；單擊取得焦點並全選，直接打字即取代；Enter 或失焦確認
/// （回傳夾到 `range` 內的值），Esc 取消，輸入無效不回傳（顯示還原原值）。
/// 取代 DragValue 的理由：DragValue 預設拖曳改值、雙擊才進文字編輯，
/// 單擊打數字進不去，還會被全域數字輸入接走；TextEdit 焦點則受
/// `egui_wants_keyboard_input` 守門保護。`salt` 須在同一面板內穩定唯一
/// （列表列請帶列 id），否則輸入中的 buffer 會跳到別列。
pub fn num_field_value(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    suffix: &str,
    width: f32,
) -> (Option<f64>, egui::Response) {
    let mut committed = None;
    let mut edit_resp = None;
    ui.push_id(salt, |ui| {
        ui.horizontal(|ui| {
            let buf_id = ui.scope_id().with("num_field_value_buf");
            let focus_id = ui.scope_id().with("num_field_value_focus");
            let was_focused = ui.data_mut(|d| d.get_temp::<bool>(focus_id).unwrap_or(false));
            // 焦點中保留使用者輸入；未焦點（或剛取消／確認完）顯示目前值。
            let mut buf = if was_focused {
                ui.data_mut(|d| d.get_temp::<String>(buf_id))
                    .unwrap_or_else(|| format!("{value:.decimals$}"))
            } else {
                format!("{value:.decimals$}")
            };
            let resp = ui.add_sized([width, 22.0], egui::TextEdit::singleline(&mut buf));
            disable_ime_while_focused(ui, &resp);
            if resp.gained_focus() {
                // 單擊全選，直接打字即取代（比照草圖尺寸欄）。
                focus_field(ui.ctx(), &resp, buf.chars().count(), true);
            }
            if resp.changed() {
                let norm = normalize_ime_digits(&buf);
                if norm != buf {
                    buf = norm;
                }
            }
            let focused = resp.has_focus();
            if was_focused && !focused && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                committed = parse_num_field_value(&buf, &range);
            }
            ui.data_mut(|d| {
                d.insert_temp(focus_id, focused);
                d.insert_temp(buf_id, buf);
            });
            if !suffix.is_empty() {
                ui.label(egui::RichText::new(suffix).color(LIGHT_CAD.muted).size(11.5));
            }
            edit_resp = Some(resp);
        });
    });
    (committed, edit_resp.unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_normalization_keeps_unit_suffix() {
        assert_eq!(normalize_length_input("２in"), "2in");
        assert_eq!(normalize_length_input("5 cm"), "5 cm");
        assert_eq!(normalize_length_input("3\""), "3\"");
        assert_eq!(normalize_length_input("－１．５ft"), "-1.5ft");
    }

    #[test]
    fn num_field_value_parsing_clamps_and_rejects() {
        assert_eq!(parse_num_field_value("4.5", &(0.1..=600.0)), Some(4.5));
        assert_eq!(parse_num_field_value("9999", &(0.1..=600.0)), Some(600.0));
        assert_eq!(parse_num_field_value("-3", &(0.0..=1.0)), Some(0.0));
        assert_eq!(parse_num_field_value("", &(0.0..=1.0)), None);
        assert_eq!(parse_num_field_value("abc", &(0.0..=1.0)), None);
        assert_eq!(parse_num_field_value("inf", &(0.0..=1.0)), None);
    }

    #[test]
    fn ime_fullwidth_normalization() {
        assert_eq!(normalize_ime_digits("－３５．５"), "-35.5");
        assert_eq!(normalize_ime_digits("abc１２．０"), "12.0");
    }
}
