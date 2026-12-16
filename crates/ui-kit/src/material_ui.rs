//! 材質球與色彩選擇元件（對接 geom::material 與 doc::MaterialSpec，零 OCCT 依賴）。
use crate::LIGHT_CAD;
use egui::{
    Color32, ColorImage, CornerRadius, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions,
    Ui, Vec2,
};
use geom::MaterialSpec;
use geom::material::{
    MATERIAL_CATEGORIES, MaterialCategory, MaterialPreset, MaterialTextureKind, PALETTE,
    hex_to_hsv, hsv_to_hex, hsv_to_rgb, material_preset, normalize_hex, parse_hex_color,
};
use std::collections::HashMap;

#[derive(Clone)]
pub struct MaterialPickerState {
    pub open: bool,
    pub preset: String,
    pub overlay: bool,
    /// 目前選取物體的自訂材質 id（0.29.0）；點 preset/改色時清除。
    pub custom: Option<String>,
    pub color_hex: String,
    pub hex_buf: String,
    pub h: f32,
    pub s: f32,
    pub v: f32,
    /// 個人材質庫（0.31.0）：呼叫端每幀填入，顯示在「預設」下方。
    pub library: Vec<LibraryMaterialItem>,
    drag_mode: Option<HsvDrag>,
    wheel_tex: Option<(f32, TextureHandle)>,
}

/// 個人材質庫一列（0.31.0，呼叫端由材質庫組裝；ui-kit 不依賴材質庫格式）。
#[derive(Clone)]
pub struct LibraryMaterialItem {
    pub id: String,
    pub name: String,
    /// 沒有縮圖時畫的底色 hex。
    pub hex: String,
    /// 底色貼圖縮圖。
    pub thumb: Option<TextureHandle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HsvDrag {
    Ring,
    Triangle,
}

impl Default for MaterialPickerState {
    fn default() -> Self {
        let hex = "#8aa4c2".to_owned();
        let (h, s, v) = hex_to_hsv(&hex);
        Self {
            open: false,
            preset: "default".into(),
            overlay: false,
            custom: None,
            color_hex: hex.clone(),
            hex_buf: hex,
            h,
            s,
            v,
            library: Vec::new(),
            drag_mode: None,
            wheel_tex: None,
        }
    }
}

pub enum MaterialPickerAction {
    None,
    Preview {
        mat: MaterialSpec,
        color: String,
    },
    Commit {
        mat: MaterialSpec,
        color: String,
    },
    /// 刪除未被使用的自訂材質定義（0.29.0）。
    DeleteCustom {
        id: String,
    },
    /// 套用內建程序貼圖（0.3 階段 C）：呼叫端建自訂材質定義並套用。
    ApplyBuiltin {
        builtin_id: String,
    },
    /// 開個人材質庫視窗（0.31.0）。
    OpenLibrary,
    /// 套用個人材質庫裡的材質到選取物體（0.31.0）。
    ApplyLibrary {
        id: String,
    },
    /// 匯入材質（JPG／PNG／PBR 貼圖組／GLB，0.31.0）：呼叫端開選檔對話框。
    ImportMaterial,
    /// 編輯自訂材質數值（滑桿放開時送出，連結更新全部已套用物體）。
    EditCustom {
        id: String,
        metallic: f32,
        roughness: f32,
        clearcoat: f32,
        texture_scale_mm: f32,
    },
}

/// 自訂材質清單一列（0.29.0，呼叫端由文件定義組裝；ui-kit 不依賴 doc）。
#[derive(Clone, Debug)]
pub struct CustomMaterialItem {
    pub id: String,
    pub name: String,
    /// 顯示色 hex（色票）。
    pub hex: String,
    pub metallic: f32,
    pub roughness: f32,
    pub clearcoat: f32,
    pub texture_scale_mm: f32,
    /// 仍被物體引用時不可刪除。
    pub used: bool,
}

/// 內建貼圖庫一列（呼叫端翻譯名稱後傳入）。
#[derive(Clone, Debug)]
pub struct BuiltinTextureItem {
    pub id: String,
    pub name: String,
    pub hex: String,
}

/// 材質視窗的固定文字，由呼叫端翻譯後傳入（ui-kit 不依賴 i18n）。
/// `current_fmt` 的佔位符為 `{name}`、`{metal}`、`{rough}`；`preset_hover_fmt` 為 `{category}`、`{name}`。
#[derive(Clone, Copy)]
pub struct MaterialTexts<'a> {
    pub window_title: &'a str,
    pub need_selection: &'a str,
    pub hex_label: &'a str,
    pub overlay_label: &'a str,
    pub overlay_hint: &'a str,
    pub palette_label: &'a str,
    pub current_fmt: &'a str,
    pub preset_hover_fmt: &'a str,
    /// 自訂材質清單標題（0.29.0）。
    pub custom_title: &'a str,
    /// 刪除自訂材質按鈕文字。
    pub custom_delete: &'a str,
    /// 內建貼圖庫標題（0.3 階段 C）。
    pub builtin_title: &'a str,
    /// 開材質庫按鈕文字（0.31.0）。
    pub open_library: &'a str,
    /// 材質球清單裡「我的材質」分類標題（0.31.0）。
    pub library_title: &'a str,
    /// 匯入材質按鈕文字（0.31.0）。
    pub import_material: &'a str,
    pub metallic_label: &'a str,
    pub roughness_label: &'a str,
    pub clearcoat_label: &'a str,
    /// 貼圖比例標籤（mm／張）。
    pub texture_scale_label: &'a str,
}

/// 材質分類與材質名稱的翻譯表，由呼叫端依目前語系建立（ui-kit 不依賴 i18n）。
/// 表裡沒有的 id 退回 geom 的中文名稱，所以預設值就是原本的顯示。
#[derive(Clone, Default)]
pub struct MaterialNames {
    categories: HashMap<&'static str, String>,
    presets: HashMap<&'static str, String>,
}

impl MaterialNames {
    pub fn new(
        categories: HashMap<&'static str, String>,
        presets: HashMap<&'static str, String>,
    ) -> Self {
        Self {
            categories,
            presets,
        }
    }

    pub fn category_name<'a>(&'a self, cat: &MaterialCategory) -> &'a str {
        self.categories.get(cat.id).map_or(cat.name, String::as_str)
    }

    pub fn preset_name<'a>(&'a self, preset: &MaterialPreset) -> &'a str {
        self.presets
            .get(preset.id)
            .map_or(preset.name, String::as_str)
    }
}

impl MaterialPickerState {
    pub fn sync_from(&mut self, mat: Option<&MaterialSpec>, color: &str) {
        if self.drag_mode.is_some() {
            return;
        }
        let next_preset = mat.map_or("default", |m| m.preset.as_str());
        let next_overlay = mat.is_some_and(|m| m.overlay);
        let next_custom = mat.and_then(|m| m.custom.clone());
        let norm_color = normalize_hex(color).unwrap_or_else(|| "#8aa4c2".into());
        if self.preset != next_preset
            || self.overlay != next_overlay
            || self.custom != next_custom
            || self.color_hex != norm_color
        {
            self.preset = next_preset.to_owned();
            self.overlay = next_overlay;
            self.custom = next_custom;
            self.color_hex = norm_color.clone();
            self.hex_buf = norm_color.clone();
            let (h, s, v) = hex_to_hsv(&norm_color);
            self.h = h;
            self.s = s;
            self.v = v;
        }
    }

    pub fn current_spec(&self) -> MaterialSpec {
        MaterialSpec {
            preset: self.preset.clone(),
            overlay: self.overlay,
            custom: self.custom.clone(),
        }
    }

    fn set_hsv(&mut self, h: f32, s: f32, v: f32) {
        // 改色即離開自訂材質（數值編輯不在 0.29 範圍，D-G5）
        self.custom = None;
        self.h = h.rem_euclid(360.0);
        self.s = s.clamp(0.0, 1.0);
        self.v = v.clamp(0.0, 1.0);
        self.color_hex = hsv_to_hex(self.h, self.s, self.v);
        self.hex_buf = self.color_hex.clone();
        if self.preset != "default" {
            self.overlay = true;
        }
    }
}

fn color32_from_rgb_f32(rgb: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// 繪製 15 色快速色盤，點擊時回傳所選十六進位色碼。
pub fn palette_swatches(ui: &mut Ui, current_hex: &str) -> Option<String> {
    let mut picked = None;
    let cur = normalize_hex(current_hex).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for &hex in PALETTE {
            let rgb = parse_hex_color(hex);
            let fill = color32_from_rgb_f32(rgb);
            let active = cur == hex;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            let stroke = if active {
                Stroke::new(2.0, LIGHT_CAD.accent)
            } else if resp.hovered() {
                Stroke::new(1.5, LIGHT_CAD.text)
            } else {
                Stroke::new(1.0, LIGHT_CAD.panel_stroke)
            };
            ui.painter().rect(
                rect,
                CornerRadius::same(4),
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
            if resp.on_hover_text(hex).clicked() {
                picked = Some(hex.to_owned());
            }
        }
    });
    picked
}

/// 繪製擬真材質球預覽圖示（金屬高光／木紋／拉絲／玻璃透明度）。
pub fn paint_material_ball(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    preset: &MaterialPreset,
) {
    let rgb = parse_hex_color(preset.color);
    let base = color32_from_rgb_f32(rgb);
    let dark = Color32::from_rgb(
        (rgb[0] * 115.0) as u8,
        (rgb[1] * 115.0) as u8,
        (rgb[2] * 115.0) as u8,
    );
    painter.circle_filled(center, radius, dark);
    painter.circle_filled(
        center + Vec2::new(-radius * 0.08, -radius * 0.08),
        radius * 0.88,
        base,
    );

    match preset.texture {
        MaterialTextureKind::Brushed => {
            for k in -2..=2 {
                let y = center.y + k as f32 * (radius * 0.30);
                let hw = (radius * radius - (y - center.y).powi(2)).max(0.0).sqrt() * 0.85;
                painter.line_segment(
                    [Pos2::new(center.x - hw, y), Pos2::new(center.x + hw, y)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 85)),
                );
            }
        }
        MaterialTextureKind::Wood => {
            for k in -2..=2 {
                let y = center.y + k as f32 * (radius * 0.32);
                let hw = (radius * radius - (y - center.y).powi(2)).max(0.0).sqrt() * 0.85;
                painter.line_segment(
                    [
                        Pos2::new(center.x - hw, y),
                        Pos2::new(center.x + hw, y + 1.5),
                    ],
                    Stroke::new(1.2, Color32::from_rgba_unmultiplied(80, 45, 20, 75)),
                );
            }
        }
        MaterialTextureKind::Frosted => {
            painter.circle_filled(
                center,
                radius * 0.72,
                Color32::from_rgba_unmultiplied(255, 255, 255, 70),
            );
        }
        MaterialTextureKind::None => {}
    }

    let hi_alpha = if preset.metalness > 0.5 || preset.clearcoat > 0.4 {
        220
    } else if preset.roughness < 0.3 {
        190
    } else {
        110
    };
    let hi_r = radius * (0.28 + (1.0 - preset.roughness) * 0.14);
    painter.circle_filled(
        center + Vec2::new(-radius * 0.32, -radius * 0.34),
        hi_r,
        Color32::from_rgba_unmultiplied(255, 255, 255, hi_alpha),
    );
    if preset.opacity < 0.95 {
        painter.circle_stroke(
            center,
            radius * 0.82,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 160)),
        );
    }
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.0, Color32::from_rgb(160, 174, 190)),
    );
}

const WHEEL_SIZE: usize = 160;
const RO: f32 = 76.0;
const RI: f32 = 60.0;

fn tri_verts(hue_deg: f32) -> [[f32; 2]; 3] {
    let a = hue_deg.to_radians();
    let r = RI - 3.0;
    let pt = |k: usize| {
        let ang = a + (k as f32) * std::f32::consts::FRAC_PI_3;
        [r * ang.cos(), -r * ang.sin()]
    };
    [pt(0), pt(2), pt(4)]
}

fn build_wheel_image(hue_deg: f32) -> ColorImage {
    let mut pixels = vec![Color32::TRANSPARENT; WHEEL_SIZE * WHEEL_SIZE];
    let half = WHEEL_SIZE as f32 * 0.5;
    let [a, b, c] = tri_verts(hue_deg);
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    let hue_rgb = hsv_to_rgb(hue_deg, 1.0, 1.0);

    for py in 0..WHEEL_SIZE {
        for px in 0..WHEEL_SIZE {
            let x = px as f32 + 0.5 - half;
            let y = py as f32 + 0.5 - half;
            let dist = (x * x + y * y).sqrt();
            if dist >= RI && dist <= RO {
                let ang = (-y).atan2(x).to_degrees().rem_euclid(360.0);
                let rgb = hsv_to_rgb(ang, 1.0, 1.0);
                let edge_aa = ((dist - RI).min(RO - dist)).clamp(0.0, 1.2) / 1.2;
                let col = color32_from_rgb_f32(rgb);
                pixels[py * WHEEL_SIZE + px] = Color32::from_rgba_unmultiplied(
                    col.r(),
                    col.g(),
                    col.b(),
                    (edge_aa * 255.0) as u8,
                );
            } else if dist <= RI - 2.0 && det.abs() > 1e-6 {
                let wa = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
                let wb = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
                let wc = 1.0 - wa - wb;
                if wa >= -0.015 && wb >= -0.015 && wc >= -0.015 {
                    let ca = wa.clamp(0.0, 1.0);
                    let cb = wb.clamp(0.0, 1.0);
                    let r = (ca * hue_rgb[0] + cb).clamp(0.0, 1.0);
                    let g = (ca * hue_rgb[1] + cb).clamp(0.0, 1.0);
                    let bl = (ca * hue_rgb[2] + cb).clamp(0.0, 1.0);
                    pixels[py * WHEEL_SIZE + px] = color32_from_rgb_f32([r, g, bl]);
                }
            }
        }
    }
    ColorImage::new([WHEEL_SIZE, WHEEL_SIZE], pixels)
}

fn hsv_wheel_widget(ui: &mut Ui, state: &mut MaterialPickerState) -> (bool, bool) {
    let mut live = false;
    let mut commit = false;

    let rebuild = state
        .wheel_tex
        .as_ref()
        .is_none_or(|(cached_h, _)| (cached_h - state.h).abs() > 0.2);
    if rebuild {
        let img = build_wheel_image(state.h);
        if let Some((cached_h, tex)) = &mut state.wheel_tex {
            tex.set(img, TextureOptions::LINEAR);
            *cached_h = state.h;
        } else {
            let tex = ui
                .ctx()
                .load_texture("d123_hsv_wheel", img, TextureOptions::LINEAR);
            state.wheel_tex = Some((state.h, tex));
        }
    }

    let (rect, resp) =
        ui.allocate_exact_size(Vec2::splat(WHEEL_SIZE as f32), Sense::click_and_drag());
    if let Some((_, tex)) = &state.wheel_tex {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    let center = rect.center();
    if resp.drag_started() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let x = pos.x - center.x;
            let y = pos.y - center.y;
            state.drag_mode = Some(if x.hypot(y) >= RI - 3.0 {
                HsvDrag::Ring
            } else {
                HsvDrag::Triangle
            });
        }
    }

    if let Some(mode) = state.drag_mode
        && (resp.dragged() || resp.clicked())
        && let Some(pos) = ui
            .input(|i| i.pointer.interact_pos())
            .or_else(|| resp.interact_pointer_pos())
    {
        let x = pos.x - center.x;
        let y = pos.y - center.y;
        match mode {
            HsvDrag::Ring => {
                let h = (-y).atan2(x).to_degrees().rem_euclid(360.0);
                state.set_hsv(h, state.s, state.v);
            }
            HsvDrag::Triangle => {
                let [a, b, c] = tri_verts(state.h);
                let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                if det.abs() > 1e-6 {
                    let mut wa =
                        (((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det).max(0.0);
                    let mut wb =
                        (((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det).max(0.0);
                    let sum = wa + wb;
                    if sum > 1.0 {
                        wa /= sum;
                        wb /= sum;
                    }
                    let v = (wa + wb).clamp(0.0, 1.0);
                    let s = if v > 1e-6 { wa / v } else { 0.0 };
                    state.set_hsv(state.h, s, v);
                }
            }
        }
        live = true;
    }

    if state.drag_mode.is_some()
        && (resp.drag_stopped() || resp.clicked() || ui.input(|i| i.pointer.any_released()))
    {
        state.drag_mode = None;
        commit = true;
    }

    // 繪製色相環游標與三角形選色圈
    let ha = state.h.to_radians();
    let p_in = Pos2::new(center.x + RI * ha.cos(), center.y - RI * ha.sin());
    let p_out = Pos2::new(center.x + RO * ha.cos(), center.y - RO * ha.sin());
    ui.painter()
        .line_segment([p_in, p_out], Stroke::new(2.5, Color32::WHITE));

    let [a, b, c] = tri_verts(state.h);
    let av = state.s * state.v;
    let bv = (1.0 - state.s) * state.v;
    let cv = 1.0 - state.v;
    let mx = av * a[0] + bv * b[0] + cv * c[0];
    let my = av * a[1] + bv * b[1] + cv * c[1];
    let marker_stroke = if state.v > 0.55 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    ui.painter().circle_stroke(
        Pos2::new(center.x + mx, center.y + my),
        4.5,
        Stroke::new(1.8, marker_stroke),
    );

    (live, commit)
}

/// 「我的材質」分類：個人材質庫的縮圖格（0.31.0），點一下套用到選取物體。
fn library_tiles(
    ui: &mut Ui,
    state: &mut MaterialPickerState,
    texts: &MaterialTexts<'_>,
    action: &mut MaterialPickerAction,
) {
    if state.library.is_empty() {
        return;
    }
    ui.label(
        egui::RichText::new(texts.library_title)
            .strong()
            .size(12.0)
            .color(LIGHT_CAD.text),
    );
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for item in &state.library {
            let selected = state.custom.as_deref() == Some(item.id.as_str());
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(66.0, 52.0), Sense::click());
            let bg = if selected {
                LIGHT_CAD.accent_bg
            } else if resp.hovered() {
                Color32::from_rgb(238, 244, 252)
            } else {
                Color32::WHITE
            };
            let stroke = Stroke::new(
                if selected { 1.5 } else { 1.0 },
                if selected {
                    LIGHT_CAD.accent
                } else {
                    LIGHT_CAD.panel_stroke
                },
            );
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                bg,
                stroke,
                egui::StrokeKind::Inside,
            );
            let thumb_rect = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + 18.0),
                Vec2::splat(26.0),
            );
            match &item.thumb {
                Some(tex) => {
                    ui.painter().image(
                        tex.id(),
                        thumb_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => {
                    ui.painter().rect_filled(
                        thumb_rect,
                        CornerRadius::same(4),
                        color32_from_rgb_f32(parse_hex_color(&item.hex)),
                    );
                }
            }
            ui.painter().rect_stroke(
                thumb_rect,
                CornerRadius::same(4),
                Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                egui::StrokeKind::Inside,
            );
            let mut job = egui::text::LayoutJob::simple_singleline(
                item.name.clone(),
                egui::FontId::proportional(10.5),
                LIGHT_CAD.text,
            );
            job.wrap = egui::text::TextWrapping {
                max_width: rect.width() - 4.0,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let galley = ui.painter().layout_job(job);
            let center = Pos2::new(rect.center().x, rect.bottom() - 10.0);
            ui.painter()
                .galley(center - galley.size() / 2.0, galley, LIGHT_CAD.text);
            let resp = resp.on_hover_text(&item.name);
            if resp.clicked() {
                picked = Some(item.id.clone());
            }
        }
    });
    ui.add_space(4.0);
    if let Some(id) = picked {
        *action = MaterialPickerAction::ApplyLibrary { id };
    }
}

/// 嵌入面板或浮動視窗內的材質球與色彩選擇器內容。
pub fn material_picker_contents(
    ui: &mut Ui,
    state: &mut MaterialPickerState,
    enabled: bool,
    texts: &MaterialTexts<'_>,
    names: &MaterialNames,
    customs: &[CustomMaterialItem],
    builtins: &[BuiltinTextureItem],
) -> MaterialPickerAction {
    let mut action = MaterialPickerAction::None;

    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_top(|ui| {
            // 左欄：分類材質球清單
            egui::ScrollArea::vertical()
                .id_salt("mat_presets_scroll")
                .max_height(310.0)
                .min_scrolled_width(210.0)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(215.0);
                        for cat in MATERIAL_CATEGORIES {
                            ui.label(
                                egui::RichText::new(names.category_name(cat))
                                    .strong()
                                    .size(12.0)
                                    .color(LIGHT_CAD.text),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                for item in cat.items {
                                    let selected =
                                        state.custom.is_none() && state.preset == item.id;
                                    let (rect, resp) = ui
                                        .allocate_exact_size(Vec2::new(66.0, 52.0), Sense::click());
                                    let bg = if selected {
                                        LIGHT_CAD.accent_bg
                                    } else if resp.hovered() {
                                        Color32::from_rgb(238, 244, 252)
                                    } else {
                                        Color32::WHITE
                                    };
                                    let stroke = Stroke::new(
                                        if selected { 1.5 } else { 1.0 },
                                        if selected {
                                            LIGHT_CAD.accent
                                        } else {
                                            LIGHT_CAD.panel_stroke
                                        },
                                    );
                                    ui.painter().rect(
                                        rect,
                                        CornerRadius::same(6),
                                        bg,
                                        stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                    paint_material_ball(
                                        ui.painter(),
                                        Pos2::new(rect.center().x, rect.top() + 18.0),
                                        12.0,
                                        item,
                                    );
                                    // 名稱超出材質球寬度時以「…」省略（完整名稱見懸停提示）；
                                    // 英文名稱較長，不截斷會蓋到相鄰的材質球
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        names.preset_name(item).to_owned(),
                                        egui::FontId::proportional(10.5),
                                        LIGHT_CAD.text,
                                    );
                                    job.wrap = egui::text::TextWrapping {
                                        max_width: rect.width() - 4.0,
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                    };
                                    let galley = ui.painter().layout_job(job);
                                    let center = Pos2::new(rect.center().x, rect.bottom() - 10.0);
                                    ui.painter().galley(
                                        center - galley.size() / 2.0,
                                        galley,
                                        LIGHT_CAD.text,
                                    );
                                    // 只在懸停時才組提示字串，避免每幀為每個色票配置字串
                                    let resp = if resp.hovered() {
                                        let tip = texts
                                            .preset_hover_fmt
                                            .replace("{category}", names.category_name(cat))
                                            .replace("{name}", names.preset_name(item));
                                        resp.on_hover_text(tip)
                                    } else {
                                        resp
                                    };
                                    if resp.clicked() {
                                        state.custom = None;
                                        state.preset = item.id.to_owned();
                                        if item.id == "default" {
                                            state.overlay = false;
                                        }
                                        action = MaterialPickerAction::Commit {
                                            mat: state.current_spec(),
                                            color: state.color_hex.clone(),
                                        };
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            if cat.id == "default" {
                                library_tiles(ui, state, texts, &mut action);
                            }
                        }
                        // 自訂材質清單（0.29.0，D-G5 只清單套用/刪除未使用者）
                        if !customs.is_empty() {
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(texts.custom_title)
                                    .strong()
                                    .size(12.0)
                                    .color(LIGHT_CAD.text),
                            );
                            for item in customs {
                                let selected = state.custom.as_deref() == Some(item.id.as_str());
                                ui.horizontal(|ui| {
                                    let sw = color32_from_rgb_f32(parse_hex_color(&item.hex));
                                    let (sw_rect, _) = ui
                                        .allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                                    ui.painter().rect(
                                        sw_rect,
                                        CornerRadius::same(4),
                                        sw,
                                        Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                                        egui::StrokeKind::Inside,
                                    );
                                    let label = if selected {
                                        egui::RichText::new(&item.name)
                                            .strong()
                                            .color(LIGHT_CAD.accent)
                                    } else {
                                        egui::RichText::new(&item.name).color(LIGHT_CAD.text)
                                    };
                                    if ui
                                        .add(egui::Button::new(label).frame(selected))
                                        .on_hover_text(format!(
                                            "{} / {:.0}% / {:.0}%",
                                            item.hex,
                                            item.metallic * 100.0,
                                            item.roughness * 100.0
                                        ))
                                        .clicked()
                                    {
                                        state.custom = Some(item.id.clone());
                                        state.preset = "default".into();
                                        state.overlay = false;
                                        state.color_hex = item.hex.clone();
                                        state.hex_buf = item.hex.clone();
                                        let (h, s, v) = hex_to_hsv(&item.hex);
                                        state.h = h;
                                        state.s = s;
                                        state.v = v;
                                        action = MaterialPickerAction::Commit {
                                            mat: state.current_spec(),
                                            color: item.hex.clone(),
                                        };
                                    }
                                    if !item.used && ui.small_button(texts.custom_delete).clicked()
                                    {
                                        action = MaterialPickerAction::DeleteCustom {
                                            id: item.id.clone(),
                                        };
                                    }
                                });
                            }
                        }
                        // 內建貼圖庫（0.3 階段 C）：程序生成、triplanar 比例 mm
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(texts.builtin_title)
                                .strong()
                                .size(12.0)
                                .color(LIGHT_CAD.text),
                        );
                        for item in builtins {
                            ui.horizontal(|ui| {
                                let sw = color32_from_rgb_f32(parse_hex_color(&item.hex));
                                let (sw_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                                ui.painter().rect(
                                    sw_rect,
                                    CornerRadius::same(4),
                                    sw,
                                    Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                                    egui::StrokeKind::Inside,
                                );
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(&item.name).color(LIGHT_CAD.text),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    action = MaterialPickerAction::ApplyBuiltin {
                                        builtin_id: item.id.clone(),
                                    };
                                }
                            });
                        }
                    })
                });

            ui.separator();

            // 右欄：色環選色＋色碼＋疊加開關＋快速色盤
            ui.vertical(|ui| {
                ui.set_width(176.0);
                let (live, commit) = hsv_wheel_widget(ui, state);
                if commit {
                    action = MaterialPickerAction::Commit {
                        mat: state.current_spec(),
                        color: state.color_hex.clone(),
                    };
                } else if live {
                    action = MaterialPickerAction::Preview {
                        mat: state.current_spec(),
                        color: state.color_hex.clone(),
                    };
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let label = ui.label(
                        egui::RichText::new(texts.hex_label)
                            .size(12.0)
                            .color(LIGHT_CAD.muted),
                    );
                    let resp = ui
                        .add_sized([74.0, 22.0], egui::TextEdit::singleline(&mut state.hex_buf))
                        .labelled_by(label.id);
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some(norm) = normalize_hex(&state.hex_buf) {
                            state.custom = None;
                            state.color_hex = norm.clone();
                            state.hex_buf = norm.clone();
                            let (h, s, v) = hex_to_hsv(&norm);
                            state.h = h;
                            state.s = s;
                            state.v = v;
                            if state.preset != "default" {
                                state.overlay = true;
                            }
                            action = MaterialPickerAction::Commit {
                                mat: state.current_spec(),
                                color: norm,
                            };
                        } else {
                            state.hex_buf = state.color_hex.clone();
                        }
                    }
                    let sw = color32_from_rgb_f32(parse_hex_color(&state.color_hex));
                    let (sw_rect, _) =
                        ui.allocate_exact_size(Vec2::new(26.0, 20.0), Sense::hover());
                    ui.painter().rect(
                        sw_rect,
                        CornerRadius::same(4),
                        sw,
                        Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                        egui::StrokeKind::Inside,
                    );
                });

                if ui
                    .checkbox(&mut state.overlay, texts.overlay_label)
                    .changed()
                {
                    state.custom = None;
                    action = MaterialPickerAction::Commit {
                        mat: state.current_spec(),
                        color: state.color_hex.clone(),
                    };
                }
                ui.label(
                    egui::RichText::new(texts.overlay_hint)
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(texts.palette_label)
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
                if let Some(hex) = palette_swatches(ui, &state.color_hex) {
                    state.custom = None;
                    state.color_hex = hex.clone();
                    state.hex_buf = hex.clone();
                    let (h, s, v) = hex_to_hsv(&hex);
                    state.h = h;
                    state.s = s;
                    state.v = v;
                    if state.preset != "default" {
                        state.overlay = true;
                    }
                    action = MaterialPickerAction::Commit {
                        mat: state.current_spec(),
                        color: hex,
                    };
                }

                let cur_p = material_preset(&state.preset);
                ui.add_space(2.0);
                let cur_custom = state
                    .custom
                    .as_deref()
                    .and_then(|id| customs.iter().find(|c| c.id == id));
                let current = match cur_custom {
                    Some(c) => texts
                        .current_fmt
                        .replace("{name}", &c.name)
                        .replace("{metal}", &format!("{:.0}", c.metallic * 100.0))
                        .replace("{rough}", &format!("{:.0}", c.roughness * 100.0)),
                    None => texts
                        .current_fmt
                        .replace("{name}", names.preset_name(cur_p))
                        .replace("{metal}", &format!("{:.0}", cur_p.metalness * 100.0))
                        .replace("{rough}", &format!("{:.0}", cur_p.roughness * 100.0)),
                };
                ui.label(
                    egui::RichText::new(current)
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                // 自訂材質數值編輯（0.3 階段 C，D-R7）：滑桿放開才送出
                if let Some(c) = cur_custom {
                    let (mut metal, mut rough, mut coat, mut scale) =
                        (c.metallic, c.roughness, c.clearcoat, c.texture_scale_mm);
                    let mut released = false;
                    for (label, val, range) in [
                        (texts.metallic_label, &mut metal, 0.0..=1.0),
                        (texts.roughness_label, &mut rough, 0.03..=1.0),
                        (texts.clearcoat_label, &mut coat, 0.0..=1.0),
                    ] {
                        ui.label(egui::RichText::new(label).size(11.0).color(LIGHT_CAD.muted));
                        let resp = ui.add(egui::Slider::new(val, range).show_value(true));
                        released |= resp.drag_stopped() || (resp.changed() && !resp.dragged());
                    }
                    ui.label(
                        egui::RichText::new(texts.texture_scale_label)
                            .size(11.0)
                            .color(LIGHT_CAD.muted),
                    );
                    let resp = ui.add(
                        egui::Slider::new(&mut scale, 5.0..=1000.0)
                            .logarithmic(true)
                            .show_value(true),
                    );
                    released |= resp.drag_stopped() || (resp.changed() && !resp.dragged());
                    if released {
                        action = MaterialPickerAction::EditCustom {
                            id: c.id.clone(),
                            metallic: metal,
                            roughness: rough,
                            clearcoat: coat,
                            texture_scale_mm: scale,
                        };
                    }
                }
            });
        });
    });

    action
}

/// 浮動式「材質與顏色」視窗。
pub fn material_window_ui(
    ctx: &egui::Context,
    state: &mut MaterialPickerState,
    has_selection: bool,
    texts: &MaterialTexts<'_>,
    names: &MaterialNames,
    customs: &[CustomMaterialItem],
    builtins: &[BuiltinTextureItem],
) -> MaterialPickerAction {
    if !state.open {
        return MaterialPickerAction::None;
    }
    let mut open = state.open;
    let mut action = MaterialPickerAction::None;
    egui::Window::new(texts.window_title)
        .open(&mut open)
        .resizable(false)
        .collapsible(false)
        .default_width(418.0)
        .show(ctx, |ui| {
            // 材質庫與匯入不需要選取（0.31.0）
            let mut lib_action = MaterialPickerAction::None;
            ui.horizontal(|ui| {
                if ui.button(texts.open_library).clicked() {
                    lib_action = MaterialPickerAction::OpenLibrary;
                }
                if ui.button(texts.import_material).clicked() {
                    lib_action = MaterialPickerAction::ImportMaterial;
                }
            });
            ui.add_space(2.0);
            if !has_selection {
                ui.colored_label(LIGHT_CAD.muted, texts.need_selection);
                ui.add_space(4.0);
            }
            action =
                material_picker_contents(ui, state, has_selection, texts, names, customs, builtins);
            if !matches!(lib_action, MaterialPickerAction::None) {
                action = lib_action;
            }
        });
    state.open = open;
    action
}
