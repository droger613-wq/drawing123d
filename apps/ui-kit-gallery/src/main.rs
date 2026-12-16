//! 獨立 UI 元件預覽器（零 OCCT 依賴，驗證字型、主題、材質球／色環與 IME 數值元件用）。
use eframe::egui;
use ui_kit::material_ui::{
    MaterialNames, MaterialPickerAction, MaterialPickerState, MaterialTexts,
    material_picker_contents,
};
use ui_kit::{LIGHT_CAD, configure_style_and_fonts, num_field_unit, toolbar_button};

// 預覽器沒有語系切換，直接傳入繁體中文（與其他預覽文字一致）
const MATERIAL_TEXTS: MaterialTexts<'static> = MaterialTexts {
    window_title: "材質與顏色",
    need_selection: "請先選取至少一個物體再調整材質或顏色。",
    hex_label: "色碼",
    overlay_label: "套用顏色疊加",
    overlay_hint: "勾選後以上面顏色覆蓋材質；預設材質一律使用此顏色。",
    palette_label: "常用色盤",
    current_fmt: "目前：{name}（金屬 {metal}% / 粗糙 {rough}%）",
    preset_hover_fmt: "{category}：{name}",
    custom_title: "自訂材質",
    custom_delete: "刪除",
    builtin_title: "內建貼圖",
    open_library: "材質庫…",
    library_title: "我的材質",
    import_material: "匯入材質…",
    metallic_label: "金屬度",
    roughness_label: "粗糙度",
    clearcoat_label: "清漆",
    texture_scale_label: "貼圖比例（mm／張）",
};

struct GalleryApp {
    val_text: String,
    last_committed: Option<f64>,
    active_tool: usize,
    mat_picker: MaterialPickerState,
    mat_status: String,
}

impl Default for GalleryApp {
    fn default() -> Self {
        Self {
            val_text: "20".into(),
            last_committed: None,
            active_tool: 0,
            mat_picker: MaterialPickerState::default(),
            mat_status: "尚未套用材質變更".into(),
        }
    }
}

impl eframe::App for GalleryApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Drawing123D V17 — UI Kit 預覽器（無 OCCT 快速迭代）");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (idx, name) in ["方塊", "圓柱", "球體", "螺紋", "聯集", "差集"]
                    .iter()
                    .enumerate()
                {
                    if toolbar_button(ui, name, self.active_tool == idx).clicked() {
                        self.active_tool = idx;
                    }
                }
            });
            ui.separator();
            let (committed, _) = num_field_unit(ui, "寬度", &mut self.val_text, 72.0, "mm");
            if let Some(v) = committed {
                self.last_committed = Some(v);
            }
            if let Some(v) = self.last_committed {
                ui.label(
                    egui::RichText::new(format!("已確認數值：{v} mm")).color(LIGHT_CAD.ok_green),
                );
            }
            ui.separator();
            ui.strong("材質球與 HSV 色環元件預覽");
            match material_picker_contents(
                ui,
                &mut self.mat_picker,
                true,
                &MATERIAL_TEXTS,
                &MaterialNames::default(),
                &[],
                &[],
            ) {
                MaterialPickerAction::Commit { mat, color } => {
                    self.mat_status = format!(
                        "已套用：{} / {}（疊加：{}）",
                        mat.preset, color, mat.overlay
                    );
                }
                MaterialPickerAction::Preview { mat, color } => {
                    self.mat_status = format!("預覽中：{} / {}", mat.preset, color);
                }
                MaterialPickerAction::DeleteCustom { .. } => {}
                MaterialPickerAction::ApplyBuiltin { builtin_id } => {
                    self.mat_status = format!("內建貼圖：{builtin_id}");
                }
                MaterialPickerAction::OpenLibrary
                | MaterialPickerAction::ImportMaterial
                | MaterialPickerAction::ApplyLibrary { .. } => {}
                MaterialPickerAction::EditCustom { .. } => {}
                MaterialPickerAction::None => {}
            }
            ui.label(egui::RichText::new(&self.mat_status).color(LIGHT_CAD.accent));
        });
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions::default();
    eframe::run_native(
        "UI Kit Gallery",
        opts,
        Box::new(|cc| {
            configure_style_and_fonts(&cc.egui_ctx);
            Ok(Box::new(GalleryApp::default()))
        }),
    )
}
