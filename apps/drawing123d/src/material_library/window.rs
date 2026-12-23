//! 材質庫視窗、清單列與刪除／編輯對話框。

use super::*;

impl<'a> MatlibCtx<'a> {
    /// 材質庫視窗與匯入／編輯對話框（每幀呼叫）。
    pub(crate) fn material_library_ui(&mut self, ctx: &egui::Context) {
        self.material_import_dialog_ui(ctx);
        self.material_edit_dialog_ui(ctx);
        self.material_delete_confirm_ui(ctx);
        if !self.state.open {
            return;
        }
        self.ensure_material_library();
        let mut open = true;
        let has_sel = !self.selection().is_empty();
        let can_edit = self.matlib_can_edit();

        let lib_rows = self.matlib_rows(has_sel);
        let file_rows = self.matlib_file_rows();
        let (lib_texts, file_texts) = self.matlib_texts();
        // 縮圖（底色貼圖），在 closure 外先準備
        let items: Vec<LibraryMaterial> = self.state.lib.materials.clone();
        let thumbs: Vec<Option<egui::TextureHandle>> =
            items.iter().map(|it| self.thumb_for(ctx, it)).collect();

        let mut search = std::mem::take(&mut self.state.search);
        let mut file_search = std::mem::take(&mut self.state.file_search);
        let mut lib_event = None;
        let mut file_event = None;
        let mut want_import = false;
        let mut want_export = false;
        let mut want_merge = false;
        let labels = self.matlib_labels();
        self.matlib_window(ctx, can_edit, has_sel, &lib_rows, &file_rows,
            &lib_texts, &file_texts, &thumbs, &labels, &mut open,
            &mut search, &mut file_search, &mut lib_event, &mut file_event,
            &mut want_import, &mut want_export, &mut want_merge);
        self.state.search = search;
        self.state.file_search = file_search;
        self.state.open = open;

        self.matlib_handle_events(want_import, want_export, want_merge,
            lib_event, file_event, &items, has_sel, &file_rows);
    }

    fn matlib_texts(&self) -> (DefTexts, DefTexts) {
        let lib_texts = DefTexts {
            heading: None,
            empty: self.tr("panel.matlib.empty").to_owned(),
            empty_hint: self.tr("panel.matlib.empty_hint").to_owned(),
            delete_use: String::new(),
            use_prefix: None,
            uses_empty: String::new(),
        };
        let file_texts = DefTexts {
            heading: Some(self.tr("panel.matlib.file_title").to_owned()),
            empty: self.tr("panel.matlib.file_empty").to_owned(),
            empty_hint: self.tr("panel.matlib.file_hint").to_owned(),
            delete_use: String::new(),
            use_prefix: None,
            uses_empty: String::new(),
        };
        (lib_texts, file_texts)
    }

    fn matlib_labels(&self) -> MatlibLabels {
        let title = self.tr("dialog.matlib.title").to_owned();
        let loading_text = self.tr("panel.matlib.loading").to_owned();
        let load_failed_text = self.tr("panel.matlib.load_failed").to_owned();
        let need_sel = self.tr("panel.matlib.apply_need_sel").to_owned();
        let where_text = if cfg!(target_arch = "wasm32") {
            self.tr("panel.matlib.where_web").to_owned()
        } else {
            self.tr("panel.matlib.where_desktop").to_owned()
        };
        let (import_label, export_label, merge_label) = (
            self.tr("panel.matlib.import").to_owned(),
            self.tr("panel.matlib.export").to_owned(),
            self.tr("panel.matlib.merge").to_owned(),
        );
        MatlibLabels { title, loading_text, load_failed_text, need_sel,
            where_text, import_label, export_label, merge_label }
    }

    #[allow(clippy::too_many_arguments)]
    fn matlib_window(
        &mut self, ctx: &egui::Context, can_edit: bool, has_sel: bool,
        lib_rows: &[DefRow], file_rows: &[DefRow], lib_texts: &DefTexts,
        file_texts: &DefTexts, thumbs: &[Option<egui::TextureHandle>],
        labels: &MatlibLabels,
        open: &mut bool, search: &mut String, file_search: &mut String,
        lib_event: &mut Option<DefEvent>, file_event: &mut Option<DefEvent>,
        want_import: &mut bool, want_export: &mut bool, want_merge: &mut bool,
    ) {
        let i18n = self.core.i18n;
        egui::Window::new(labels.title.clone())
            .id(egui::Id::unique("material_library_window"))
            .open(open)
            .default_width(360.0)
            .default_height(460.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                if !can_edit {
                    ui.label(
                        RichText::new(if self.state.load_failed {
                            &labels.load_failed_text
                        } else {
                            &labels.loading_text
                        })
                        .color(LIGHT_CAD.muted),
                    );
                }
                ui.add_enabled_ui(can_edit, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(RichText::new(&labels.import_label).strong()).clicked() {
                            *want_import = true;
                        }
                        if ui.button(&labels.export_label).clicked() {
                            *want_export = true;
                        }
                        if ui.button(&labels.merge_label).clicked() {
                            *want_merge = true;
                        }
                    });
                });
                ui.label(RichText::new(&labels.where_text).size(11.0).color(LIGHT_CAD.muted));
                if !has_sel {
                    ui.label(RichText::new(&labels.need_sel).size(11.0).color(LIGHT_CAD.muted));
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("matlib_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(can_edit, |ui| {
                            *lib_event = crate::library_panel::def_list_ui(
                                i18n, ui,
                                lib_texts,
                                lib_rows,
                                search,
                                DefView::Defs,
                                |ui, i| {
                                    if let Some(Some(t)) = thumbs.get(i) {
                                        ui.add(
                                            egui::Image::new(t)
                                                .fit_to_exact_size(egui::vec2(40.0, 40.0)),
                                        );
                                    }
                                },
                            );
                        });
                        *file_event = crate::library_panel::def_list_ui(
                            i18n, ui,
                            file_texts,
                            file_rows,
                            file_search,
                            DefView::Defs,
                            |_, _| {},
                        );
                    });
            });
    }

    fn matlib_handle_events(
        &mut self, want_import: bool, want_export: bool, want_merge: bool,
        lib_event: Option<DefEvent>, file_event: Option<DefEvent>,
        items: &[LibraryMaterial], has_sel: bool, file_rows: &[DefRow],
    ) {
        if want_import {
            self.pick_material_import_files();
        }
        if want_export {
            self.export_material_library();
        }
        if want_merge {
            self.pick_library_file_to_merge();
        }
        if let Some(DefEvent::Button { row, button }) = lib_event {
            let Some(item) = items.get(row) else { return };
            let id = item.material.id.clone();
            match button {
                0 => {
                    if has_sel {
                        self.apply_library_material(&id, self.selection().to_vec());
                    } else {
                        self.set_err(self.tr("panel.matlib.apply_need_sel").to_owned());
                    }
                }
                1 => {
                    let m = &item.material;
                    self.state.edit = Some(EditDialog {
                        id,
                        name: m.name.clone(),
                        color_hex: m.display_hex(),
                        metallic: m.metallic,
                        roughness: m.roughness,
                        clearcoat: m.clearcoat,
                        scale_mm: m.texture_scale_mm,
                    });
                }
                _ => self.state.confirm_delete = Some(id),
            }
        }
        if let Some(DefEvent::Button { row, .. }) = file_event {
            if let Some(id) = file_rows.get(row).map(|r| r.id.clone()) {
                self.add_doc_material_to_library(&id);
            }
        }
    }

    /// 材質庫兩組列資料（庫內項目／檔案內材質）先組裝好，
    /// Window closure 只繪製與收集事件，事件在視窗關閉後處理。
    fn matlib_rows(&self, has_sel: bool) -> Vec<DefRow> {
        // 先算好顯示資料，視窗 closure 內只收集點擊
        self
            .state
            .lib
            .materials
            .iter()
            .map(|it| {
                let m = &it.material;
                let in_doc = self.doc().custom_material(&m.id).is_some();
                let mut apply = DefButton::new(self.tr("panel.matlib.apply"));
                if !has_sel {
                    apply = apply.hover(self.tr("panel.matlib.apply_need_sel"));
                }
                let slots = [
                    (
                        m.textures.base_color.is_some(),
                        "dialog.mat_import.slot.base_color",
                    ),
                    (m.textures.normal.is_some(), "dialog.mat_import.slot.normal"),
                    (m.textures.metallic_roughness.is_some(), "panel.matlib.mr"),
                    (
                        m.textures.occlusion.is_some(),
                        "dialog.mat_import.slot.occlusion",
                    ),
                    (
                        m.textures.emissive.is_some(),
                        "dialog.mat_import.slot.emissive",
                    ),
                ];
                let maps: Vec<&str> = slots
                    .iter()
                    .filter(|(on, _)| *on)
                    .map(|(_, k)| self.tr(k))
                    .collect();
                let mut detail = if maps.is_empty() {
                    self.tr("panel.matlib.no_maps").to_owned()
                } else {
                    self.tr_args(
                        "panel.matlib.maps",
                        &[
                            ("maps", &maps.join(self.tr("panel.matlib.list_sep"))),
                            ("size", &human_bytes(it.texture_bytes())),
                        ],
                    )
                };
                if in_doc {
                    detail.push_str(" · ");
                    detail.push_str(self.tr("panel.matlib.in_file"));
                }
                DefRow {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    badge: DefBadge::None,
                    buttons: vec![
                        apply,
                        DefButton::new(self.tr("panel.matlib.edit")),
                        DefButton::new(self.tr("panel.matlib.delete")),
                    ],
                    detail,
                    uses_header: String::new(),
                    uses: Vec::new(),
                }
            })
            .collect()
    }

    fn matlib_file_rows(&self) -> Vec<DefRow> {
        self.doc()
            .custom_materials
            .iter()
            .map(|m| {
                let in_lib = self.state.lib.contains(&m.id);
                let used = self.doc().custom_material_ref_count(&m.id);
                let mut buttons = Vec::new();
                if !in_lib {
                    buttons.push(DefButton::new(self.tr("panel.matlib.add_to_lib")));
                }
                DefRow {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    badge: DefBadge::Swatch {
                        color: Some(m.display_hex()),
                        hover: m.display_hex(),
                    },
                    buttons,
                    detail: if in_lib {
                        format!(
                            "{} · {}",
                            self.tr_args("panel.matlib.used_by", &[("count", &used.to_string())]),
                            self.tr("panel.matlib.in_lib")
                        )
                    } else {
                        self.tr_args("panel.matlib.used_by", &[("count", &used.to_string())])
                    },
                    uses_header: String::new(),
                    uses: Vec::new(),
                }
            })
            .collect()
    }

    fn material_delete_confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.state.confirm_delete.clone() else {
            return;
        };
        let Some(item) = self.state.lib.get(&id) else {
            self.state.confirm_delete = None;
            return;
        };
        let text = self.tr_args(
            "dialog.matlib.delete_text",
            &[("name", &item.material.name)],
        );
        let note = self.tr("dialog.matlib.delete_note").to_owned();
        let (ok, cancel) = (
            self.tr("panel.matlib.delete").to_owned(),
            self.tr("dialog.matlib.cancel").to_owned(),
        );
        let mut decision = None;
        egui::Window::new(self.tr("dialog.matlib.delete_title").to_owned())
            .id(egui::Id::unique("matlib_delete_confirm"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(text);
                ui.label(RichText::new(note).size(11.0).color(LIGHT_CAD.muted));
                ui.horizontal(|ui| {
                    if ui.button(ok).clicked() {
                        decision = Some(true);
                    }
                    if ui.button(cancel).clicked() {
                        decision = Some(false);
                    }
                });
            });
        match decision {
            Some(true) => {
                self.state.confirm_delete = None;
                if self.state.lib.remove(&id) {
                    self.state.thumbs.remove(&id);
                    self.save_material_library();
                    self.set_ok(self.tr("msg.matlib.deleted").to_owned());
                }
            }
            Some(false) => self.state.confirm_delete = None,
            None => {}
        }
    }

    fn material_edit_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.state.edit.take() else {
            return;
        };
        let labels = (
            self.tr("dialog.matlib.name").to_owned(),
            self.tr("dialog.matlib.base_color").to_owned(),
            self.tr("panel.material.metallic").to_owned(),
            self.tr("panel.material.roughness").to_owned(),
            self.tr("panel.material.clearcoat").to_owned(),
            self.tr("panel.material.texture_scale").to_owned(),
            self.tr("dialog.matlib.save").to_owned(),
            self.tr("dialog.matlib.cancel").to_owned(),
            self.tr("dialog.matlib.color_hint").to_owned(),
        );
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(self.tr("dialog.matlib.edit_title").to_owned())
            .id(egui::Id::unique("matlib_edit"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Grid::new("matlib_edit_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(&labels.0);
                        ui.text_edit_singleline(&mut d.name);
                        ui.end_row();
                        ui.label(&labels.1);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut d.color_hex).desired_width(80.0),
                            );
                            if let Some(hex) = geom::material::normalize_hex(&d.color_hex) {
                                crate::library_panel::color_swatch(ui, Some(&hex), &hex);
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.label(RichText::new(&labels.8).size(11.0).color(LIGHT_CAD.muted));
                        ui.end_row();
                        ui.label(&labels.2);
                        ui.add(egui::Slider::new(&mut d.metallic, 0.0..=1.0));
                        ui.end_row();
                        ui.label(&labels.3);
                        ui.add(egui::Slider::new(&mut d.roughness, 0.03..=1.0));
                        ui.end_row();
                        ui.label(&labels.4);
                        ui.add(egui::Slider::new(&mut d.clearcoat, 0.0..=1.0));
                        ui.end_row();
                        ui.label(&labels.5);
                        ui.add(egui::Slider::new(&mut d.scale_mm, 5.0..=1000.0).logarithmic(true));
                        ui.end_row();
                    });
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(&labels.6).strong()).clicked() {
                        save = true;
                    }
                    if ui.button(&labels.7).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        self.state.edit = Some(d);
        if save {
            self.save_edit_dialog();
        }
    }
}

/// 材質庫視窗的預取標籤（Window closure 內不借 self 取字）。
struct MatlibLabels {
    title: String,
    loading_text: String,
    load_failed_text: String,
    need_sel: String,
    where_text: String,
    import_label: String,
    export_label: String,
    merge_label: String,
}
