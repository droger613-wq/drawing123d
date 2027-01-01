//! 浮動材質視窗：由 ui() 在停靠面板之後、視口之前呼叫，順序不變。

use eframe::egui;
use session::Command;
use ui_kit::material_ui::{
    BuiltinTextureItem, CustomMaterialItem, MaterialPickerAction, MaterialTexts,
    material_picker_stacked, material_window_ui,
};
use crate::input::Armed;
use crate::{UiProfile, inspector};
use super::brush_tools::BrushSource;
use super::state::{App};

impl App {
    /// 材質視窗文字每幀由 i18n 借出，預覽與提交分開：
    /// Preview 只改 mat_live_preview，Commit 才送 Command，Undo 才乾淨。
    /// 建築CAD模式的選擇器在托盤裡（`material_tray_ui`），這裡只剩材質庫與匯入對話框。
    pub(crate) fn material_window_block(&mut self, ctx: &egui::Context) {
        if self.profile == UiProfile::Industrial {
            self.material_picker_ui(ctx, None);
        }
        // 個人材質庫視窗與匯入對話框（0.31.0）
        self.material_library_ui(ctx);
    }

    pub(crate) fn material_tray_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.material_picker_ui(&ctx, Some(ui));
    }

    /// `host` 有值時直排畫進該面板，否則用浮動視窗。
    fn material_picker_ui(&mut self, ctx: &egui::Context, host: Option<&mut egui::Ui>) {
        // 浮動材質與顏色視窗
        // 語系改變時重建材質名稱表（與 inspector 各自一份，只在語系不同時重建）
        if self.mat.names_lang != self.i18n.current_lang() {
            self.mat.names = inspector::material_names(&self.i18n);
            self.mat.names_lang = self.i18n.current_lang().to_owned();
        }
        // 材質視窗文字每幀由 i18n 借出（&str，不配置字串）
        // 個人材質庫顯示在材質球清單的「預設」下方（0.31.0）
        if self.mat.picker.open {
            self.ensure_material_library();
            self.mat.picker.library = self.material_library_items(&ctx);
        }
        let mat_texts = MaterialTexts {
            window_title: self.i18n.t("dialog.material.title"),
            need_selection: self.i18n.t("dialog.material.need_selection"),
            hex_label: self.i18n.t("panel.inspector.hex"),
            overlay_label: self.i18n.t("panel.material.overlay"),
            overlay_hint: self.i18n.t("panel.material.overlay_hint"),
            palette_label: self.i18n.t("panel.material.palette"),
            current_fmt: self.i18n.t("panel.material.current"),
            preset_hover_fmt: self.i18n.t("panel.material.preset_hover"),
            custom_title: self.i18n.t("panel.material.custom_title"),
            custom_delete: self.i18n.t("panel.material.custom_delete"),
            builtin_title: self.i18n.t("panel.material.builtin_title"),
            open_library: self.i18n.t("panel.material.open_library"),
            library_title: self.i18n.t("panel.material.library_title"),
            import_material: self.i18n.t("panel.material.import_material"),
            metallic_label: self.i18n.t("panel.material.metallic"),
            roughness_label: self.i18n.t("panel.material.roughness"),
            clearcoat_label: self.i18n.t("panel.material.clearcoat"),
            texture_scale_label: self.i18n.t("panel.material.texture_scale"),
        };
        // 自訂材質清單（0.29.0）：名稱＋色票＋使用中標記，供套用/刪除
        let custom_items: Vec<CustomMaterialItem> = self
            .session
            .doc
            .custom_materials
            .iter()
            .map(|m| CustomMaterialItem {
                id: m.id.clone(),
                name: m.name.clone(),
                hex: m.display_hex(),
                metallic: m.metallic,
                roughness: m.roughness,
                clearcoat: m.clearcoat,
                texture_scale_mm: m.texture_scale_mm,
                used: self.session.doc.custom_material_ref_count(&m.id) > 0,
            })
            .collect();
        let builtin_items: Vec<BuiltinTextureItem> = geom::texture::BUILTIN_TEXTURES
            .iter()
            .map(|b| BuiltinTextureItem {
                id: b.id.to_owned(),
                name: self
                    .i18n
                    .t(&format!("panel.material.builtin.{}", b.id))
                    .to_owned(),
                hex: geom::CustomMaterial {
                    base_color: b.base_color,
                    ..Default::default()
                }
                .display_hex(),
            })
            .collect();
        // 顏料桶作用中：選材質是沾顏料，不改選取的物體
        let painting = self.input.armed == Some(Armed::Paint);
        let enabled = painting || !self.session.selection.is_empty();
        let action = match host {
            Some(ui) => {
                if painting {
                    self.face_paint_ui(ui);
                }
                material_picker_stacked(
                    ui, &mut self.mat.picker, enabled, &mat_texts, &self.mat.names, &custom_items, &builtin_items,
                )
            }
            None => material_window_ui(
                ctx, &mut self.mat.picker, enabled, &mat_texts, &self.mat.names, &custom_items, &builtin_items,
            ),
        };
        self.apply_material_action(action, painting);
    }

    fn apply_material_action(&mut self, action: MaterialPickerAction, painting: bool) {
        match action {
            MaterialPickerAction::Preview { .. } if painting => self.mat.brush = None,
            MaterialPickerAction::Commit { .. } if painting => self.load_brush(None),
            MaterialPickerAction::ApplyBuiltin { builtin_id } if painting => {
                self.load_brush(Some(BrushSource::Builtin(builtin_id)));
            }
            MaterialPickerAction::ApplyLibrary { id } if painting => self.load_brush(Some(BrushSource::Library(id))),
            MaterialPickerAction::Preview { mat, color } => {
                if !self.session.selection.is_empty() {
                    self.mat.live_preview = Some((self.session.selection.clone(), mat, color));
                }
            }
            MaterialPickerAction::Commit { mat, color } => {
                self.mat.live_preview = None;
                if !self.session.selection.is_empty() {
                    let ids = self.session.selection.clone();
                    self.exec(Command::SetMaterial {
                        ids,
                        mat,
                        color: Some(color),
                    });
                }
            }
            MaterialPickerAction::DeleteCustom { id } => {
                self.mat.live_preview = None;
                self.exec(Command::DeleteCustomMaterial { id });
            }
            MaterialPickerAction::ApplyBuiltin { builtin_id } => {
                self.mat.live_preview = None;
                self.apply_builtin_texture(&builtin_id, self.session.selection.clone());
            }
            MaterialPickerAction::OpenLibrary => {
                self.mat.live_preview = None;
                self.mat.library.open = true;
            }
            MaterialPickerAction::ApplyLibrary { id } => {
                self.mat.live_preview = None;
                self.apply_library_material(&id, self.session.selection.clone());
            }
            MaterialPickerAction::ImportMaterial => {
                self.mat.live_preview = None;
                self.pick_material_import_files();
            }
            MaterialPickerAction::EditCustom {
                id,
                metallic,
                roughness,
                clearcoat,
                texture_scale_mm,
            } => {
                if let Some(mut def) = self.session.doc.custom_material(&id).cloned() {
                    def.metallic = metallic;
                    def.roughness = roughness;
                    def.clearcoat = clearcoat;
                    def.texture_scale_mm = texture_scale_mm;
                    self.exec(Command::UpsertCustomMaterial {
                        material: def,
                        textures: Vec::new(),
                        apply_ids: Vec::new(),
                    });
                }
            }
            MaterialPickerAction::None => {}
        }
    }
}
