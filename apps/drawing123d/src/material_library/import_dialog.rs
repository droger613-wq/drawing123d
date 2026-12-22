//! 材質匯入對話框與預覽欄。

use super::*;

impl<'a> MatlibCtx<'a> {
    pub(crate) fn material_import_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.state.import.take() else {
            return;
        };
        let has_sel = !self.selection().is_empty();
        let labels = self.mat_import_labels(&d);
        let mut ok = false;
        let mut cancel = false;
        let mut slot_changed = false;
        egui::Window::new(labels.title.clone())
            .id(egui::Id::unique("mat_import_dialog"))
            .collapsible(false)
            .resizable(false)
            .default_width(660.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    mat_import_form(ui, &mut d, &labels, has_sel, &mut ok, &mut cancel, &mut slot_changed);
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(VIEW_PT + 8.0);
                        if slot_changed {
                            d.preview.mark_dirty();
                        }
                        let files: Vec<(String, PbrSlot)> =
                            d.files.iter().map(|f| (f.name.clone(), f.slot)).collect();
                        let keep: Vec<bool> = d.glb.iter().map(|g| g.keep).collect();
                        let inputs = PreviewInputs {
                            files: &files,
                            glb_keep: &keep,
                            name: &d.name,
                            scale_mm: d.scale_mm,
                        };
                        preview_column(ui, &mut d.preview, &inputs, &d.glb, &labels.pv);
                    });
                });
            });
        if slot_changed {
            // 用到的圖變了：重算解析度建議（使用者已選的尺寸不動）
            d.refresh_advice();
        }
        if cancel {
            return;
        }
        self.state.import = Some(d);
        if ok {
            self.finish_material_import();
        }
    }

    /// 匯入對話框標籤預取（含解析度建議文字）；表單與預覽欄
    /// 共用同一份，避免兩處取字不一致。
    fn mat_import_labels(&self, d: &ImportDialog) -> ImportLabels {
        let slot_names: Vec<(PbrSlot, String)> = PbrSlot::ALL
            .iter()
            .map(|s| {
                (
                    *s,
                    self.tr(&format!("dialog.mat_import.slot.{}", s.key()))
                        .to_owned(),
                )
            })
            .collect();
        let advice_lines = self.mat_import_advice(d);
        let size_label = |n: u32| -> String {
            let base = if n == 0 {
                self.tr("dialog.mat_import.size_keep").to_owned()
            } else {
                format!("{n} px")
            };
            if d.advice.is_some_and(|a| a.suggested == n) {
                self.tr_args("dialog.mat_import.size_suggested", &[("size", &base)])
            } else {
                base
            }
        };
        let size_labels: Vec<(u32, String)> =
            SIZE_CHOICES.iter().map(|n| (*n, size_label(*n))).collect();
        let t = |k: &str| self.tr(k).to_owned();
        let (title, name_l, files_l, res_l, scale_l, apply_l, ok_l, cancel_l, skipped) = (
            t("dialog.mat_import.title"),
            t("dialog.matlib.name"),
            t("dialog.mat_import.files"),
            t("dialog.mat_import.resolution"),
            t("panel.material.texture_scale"),
            t("dialog.mat_import.apply_selection"),
            t("dialog.mat_import.ok"),
            t("dialog.matlib.cancel"),
            (d.skipped > 0).then(|| {
                self.tr_args(
                    "dialog.mat_import.skipped",
                    &[("count", &d.skipped.to_string())],
                )
            }),
        );
        let glb_l = t("dialog.mat_import.glb_materials");
        let glb_detail: Vec<String> = d
            .glb
            .iter()
            .map(|g| {
                let size = g
                    .largest
                    .map(|(w, h)| format!("{w}×{h}"))
                    .unwrap_or_else(|| t("panel.matlib.no_maps"));
                format!("{} · {}", g.file, size)
            })
            .collect();
        let pv = PreviewLabels {
            title: t("dialog.mat_import.preview"),
            sphere: t("dialog.mat_import.preview_sphere"),
            cube: t("dialog.mat_import.preview_cube"),
            preparing: t("dialog.mat_import.preview_preparing"),
            none: t("dialog.mat_import.preview_none"),
            hint: t("dialog.mat_import.preview_hint"),
            images: t("dialog.mat_import.preview_images"),
        };
        ImportLabels { slot_names, advice_lines, size_labels, title, name_l,
            files_l, res_l, scale_l, apply_l, ok_l, cancel_l, skipped, glb_l,
            glb_detail, pv }
    }

    fn mat_import_advice(&self, d: &ImportDialog) -> Vec<(String, bool)> {
        let max = geom::texture::MAX_TEXTURE_DIM.to_string();
        match d.advice {
            Some(a) => {
                let mut v = vec![(
                    self.tr_args(
                        "dialog.mat_import.largest",
                        &[("w", &a.width.to_string()), ("h", &a.height.to_string())],
                    ),
                    false,
                )];
                if a.over_limit {
                    v.push((
                        self.tr_args("dialog.mat_import.advice_over", &[("max", &max)]),
                        true,
                    ));
                } else {
                    v.push((
                        self.tr_args("dialog.mat_import.advice_ok", &[("max", &max)]),
                        false,
                    ));
                }
                if a.low {
                    v.push((self.tr("dialog.mat_import.advice_low").to_owned(), true));
                }
                if a.non_square {
                    v.push((
                        self.tr("dialog.mat_import.advice_non_square").to_owned(),
                        true,
                    ));
                }
                v
            }
            None => Vec::new(),
        }
    }
}

/// 0.31.2：匯入對話框開著、勾選套用到選取的物體時，選取的物體
/// 畫的時候換成預覽材質（文件不變，關掉對話框就恢復）。
pub(crate) fn import_preview_live<'a>(
    state: &'a MaterialLibraryState,
    selection: &[String],
) -> Option<(
    &'a geom::CustomMaterial,
    Option<std::sync::Arc<(String, geom::texture::TextureSlots)>>,
)> {
    let d = state.import.as_ref()?;
    if !d.apply_to_selection || selection.is_empty() {
        return None;
    }
    d.preview.live()
}

struct PreviewLabels {
    title: String,
    sphere: String,
    cube: String,
    preparing: String,
    none: String,
    hint: String,
    images: String,
}

/// 匯入對話框右側的預覽欄：形狀切換、預覽對象、預覽圖（可拖曳轉動）。
fn preview_column(
    ui: &mut egui::Ui,
    p: &mut ImportPreview,
    inputs: &PreviewInputs,
    glb: &[GlbEntry],
    l: &PreviewLabels,
) {
    ui.label(RichText::new(&l.title).strong());
    ui.horizontal(|ui| {
        let mut shape = p.shape;
        ui.selectable_value(&mut shape, PreviewShape::Sphere, &l.sphere);
        ui.selectable_value(&mut shape, PreviewShape::Cube, &l.cube);
        p.set_shape(shape);
    });
    let cands = inputs.candidates();
    if cands.len() > 1 {
        let label = |c: Candidate| match c {
            Candidate::Images => {
                if inputs.name.trim().is_empty() {
                    l.images.clone()
                } else {
                    inputs.name.trim().to_owned()
                }
            }
            Candidate::Glb(i) => glb
                .get(i)
                .map(|g| g.item.material.name.clone())
                .unwrap_or_default(),
        };
        let cur = p.current(inputs);
        egui::ComboBox::from_id_salt("mat_import_preview_pick")
            .selected_text(cur.map(label).unwrap_or_default())
            .width(VIEW_PT)
            .show_ui(ui, |ui| {
                for c in &cands {
                    if ui.selectable_label(cur == Some(*c), label(*c)).clicked() {
                        p.pick = Some(*c);
                    }
                }
            });
    }
    p.update(ui.ctx(), inputs);
    let size = egui::vec2(VIEW_PT, VIEW_PT);
    if p.preparing() {
        ui.allocate_ui(size, |ui| {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(&l.preparing).color(LIGHT_CAD.muted));
                });
            });
        });
    } else if let Some(tex) = p.image() {
        let resp = ui
            .add(
                egui::Image::new(tex)
                    .fit_to_exact_size(size)
                    .sense(egui::Sense::drag()),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            p.rotate(resp.drag_delta());
            ui.ctx().request_repaint();
        }
    } else {
        ui.allocate_ui(size, |ui| {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(&l.none).color(LIGHT_CAD.muted));
            });
        });
    }
    ui.label(RichText::new(&l.hint).size(11.0).color(LIGHT_CAD.muted));
}

/// 匯入對話框的預取標籤（Window closure 內不借 self）。
struct ImportLabels {
    slot_names: Vec<(PbrSlot, String)>,
    advice_lines: Vec<(String, bool)>,
    size_labels: Vec<(u32, String)>,
    title: String,
    name_l: String,
    files_l: String,
    res_l: String,
    scale_l: String,
    apply_l: String,
    ok_l: String,
    cancel_l: String,
    skipped: Option<String>,
    glb_l: String,
    glb_detail: Vec<String>,
    pv: PreviewLabels,
}

#[allow(clippy::too_many_arguments)]
fn mat_import_form(
    ui: &mut egui::Ui, d: &mut ImportDialog, labels: &ImportLabels,
    has_sel: bool, ok: &mut bool, cancel: &mut bool, slot_changed: &mut bool,
) {
    ui.vertical(|ui| {
        ui.set_max_width(430.0);
        mat_import_files(ui, d, labels, slot_changed);
        ui.add_space(6.0);
        ui.label(RichText::new(&labels.res_l).strong());
        for (line, warn) in &labels.advice_lines {
            ui.label(RichText::new(line).size(11.5).color(if *warn {
                WARN
            } else {
                LIGHT_CAD.muted
            }));
        }
        ui.horizontal_wrapped(|ui| {
            for (n, label) in &labels.size_labels {
                ui.radio_value(&mut d.max_dim, *n, label);
            }
        });
        ui.add_space(4.0);
        if !d.files.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&labels.scale_l);
                ui.add(
                    egui::Slider::new(&mut d.scale_mm, 5.0..=1000.0)
                        .logarithmic(true),
                );
            });
        }
        ui.add_enabled(
            has_sel,
            egui::Checkbox::new(&mut d.apply_to_selection, &labels.apply_l),
        );
        if let Some(e) = &d.error {
            ui.colored_label(LIGHT_CAD.err_red, e);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(RichText::new(&labels.ok_l).strong()).clicked() {
                *ok = true;
            }
            if ui.button(&labels.cancel_l).clicked() {
                *cancel = true;
            }
        });
    });
}

fn mat_import_files(
    ui: &mut egui::Ui, d: &mut ImportDialog, labels: &ImportLabels,
    slot_changed: &mut bool,
) {
    let slot_label = |s: PbrSlot| {
        labels.slot_names.iter().find(|(x, _)| *x == s)
            .map(|(_, n)| n.clone()).unwrap_or_default()
    };
        if !d.files.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&labels.name_l);
                ui.text_edit_singleline(&mut d.name);
            });
            ui.add_space(4.0);
            ui.label(RichText::new(&labels.files_l).strong());
            egui::Grid::new("mat_import_files")
                .num_columns(3)
                .spacing([8.0, 4.0])
                .striped(true)
                .show(ui, |ui| {
                    for (i, f) in d.files.iter_mut().enumerate() {
                        ui.label(&f.name);
                        let advice =
                            material_lib::resolution_advice(f.size.0, f.size.1);
                        let size_text = format!("{}×{}", f.size.0, f.size.1);
                        let warn = advice.over_limit || advice.low;
                        ui.label(RichText::new(size_text).color(if warn {
                            WARN
                        } else {
                            LIGHT_CAD.text
                        }));
                        egui::ComboBox::from_id_salt(("mat_slot", i))
                            .selected_text(slot_label(f.slot))
                            .width(130.0)
                            .show_ui(ui, |ui| {
                                for (s, n) in &labels.slot_names {
                                    if ui
                                        .selectable_value(&mut f.slot, *s, n)
                                        .changed()
                                    {
                                        *slot_changed = true;
                                    }
                                }
                            });
                        ui.end_row();
                    }
                });
        }
        if !d.glb.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(&labels.glb_l).strong());
            for (g, detail) in d.glb.iter_mut().zip(&labels.glb_detail) {
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut g.keep, &g.item.material.name).changed() {
                        *slot_changed = true;
                    }
                    ui.label(
                        RichText::new(detail).size(11.0).color(LIGHT_CAD.muted),
                    );
                });
            }
        }
        if let Some(s) = &labels.skipped {
            ui.label(RichText::new(s).size(11.0).color(LIGHT_CAD.muted));
        }
}
