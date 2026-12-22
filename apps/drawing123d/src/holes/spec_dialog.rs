//! 螺紋孔規格對話框：開啟、表單與存檔。

use super::*;

impl<'a> HolesCtx<'a> {
    pub(crate) fn open_add_hole_spec_dialog(&mut self) {
        // 預設先選最常用的 M6：底孔徑／螺距／標示／名稱自動帶好，
        // 使用者改名稱或換規格即可存成命名螺孔
        let preset = THREAD_PRESETS.iter().position(|p| p.designation == "M6");
        let m6 = preset.map(|i| THREAD_PRESETS[i]);
        let default_name = m6
            .map(|p| {
                self.tr_args(
                    "panel.holes.default_thread_name",
                    &[("designation", p.designation)],
                )
            })
            .unwrap_or_default();
        self.holes.dialog = Some(HoleSpecDialog {
            spec_id: None,
            preset,
            name: default_name,
            name_auto: true,
            diameter: m6.map(|p| p.tap_drill_diameter).unwrap_or(5.0),
            thread: m6.map(|p| p.label()).unwrap_or_default(),
            thread_auto: true,
            pitch_enabled: true,
            pitch: m6.map(|p| p.pitch).unwrap_or(1.0),
            profile: m6.map(|p| p.profile).unwrap_or_default(),
            left_hand: false,
            through: true,
            depth: 10.0,
            max_turns_enabled: false,
            max_turns: 160.0,
            countersink_enabled: false,
            countersink_diameter: 11.0,
            countersink_depth: 4.0,
            countersink_conical: false,
        });
    }

    pub(super) fn open_edit_hole_spec_dialog(&mut self, spec_id: String) {
        let Some(spec) = self.doc().hole_spec(&spec_id).cloned() else {
            return;
        };
        // 標示以內建代號開頭（例如 M6 × 0.75）就認回該內建規格，
        // 底孔徑／螺距維持規格存的值（可能已被使用者改過）
        let preset = spec.thread.as_deref().and_then(|thread| {
            THREAD_PRESETS.iter().position(|p| {
                thread == p.designation
                    || thread == p.label
                    || thread
                        .strip_prefix(p.designation)
                        .is_some_and(|rest| rest.trim_start().starts_with('×'))
            })
        });
        // 先算需要借用整個 spec 的衍生值，避免下面 spec.id／spec.name
        // 部分 move 後再借用（E0382）
        let profile = spec.effective_profile();
        let max_turns = spec.max_turns.unwrap_or_else(|| {
            self.thread_turn_suggestion(spec.depth.is_none(), spec.depth.unwrap_or(10.0), spec.pitch)
                .map(|(turns, _)| turns)
                .unwrap_or(160.0)
        });
        self.holes.dialog = Some(HoleSpecDialog {
            spec_id: Some(spec.id),
            preset,
            name: spec.name,
            name_auto: false,
            diameter: spec.diameter,
            // 客製標示 token 不塞回編輯欄位（存檔時自動補回），
            // 避免把顯示語言的文字存進檔案
            thread: match spec.thread.as_deref() {
                Some(t) if t.starts_with("custom ") || t.starts_with("客製螺紋 ") => String::new(),
                Some(t) => t.to_owned(),
                None => String::new(),
            },
            thread_auto: preset.is_some(),
            pitch_enabled: spec.pitch.is_some(),
            pitch: spec.pitch.unwrap_or(1.0),
            profile,
            left_hand: spec.left_hand,
            through: spec.depth.is_none(),
            depth: spec.depth.unwrap_or(10.0),
            max_turns_enabled: spec.max_turns.is_some(),
            // 未自訂時先帶建議值（勾選自訂即可微調），算不出來帶退路值
            max_turns,
            countersink_enabled: spec.countersink.is_some(),
            countersink_diameter: spec.countersink.map(|c| c.diameter).unwrap_or(11.0),
            countersink_depth: spec.countersink.map(|c| c.depth).unwrap_or(4.0),
            countersink_conical: spec.countersink.is_some_and(|c| c.conical),
        });
    }

    pub(crate) fn hole_spec_dialog_ui(&mut self, ctx: &Context) {
        // 編輯中的規格已不存在（刪除／復原）就關掉對話框
        let stale = self.holes.dialog.as_ref().is_some_and(|d| {
            d.spec_id
                .as_deref()
                .is_some_and(|id| self.doc().hole_spec(id).is_none())
        });
        if stale {
            self.holes.dialog = None;
            return;
        }
        let Some(mut d) = self.holes.dialog.take() else {
            return;
        };
        let labels = self.hole_dialog_labels(&d);
        let suggestion = self.thread_turn_suggestion(
            d.through,
            d.depth,
            d.pitch_enabled.then_some(d.pitch),
        );
        let mut action = DialogAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = DialogAction::Cancel;
        }
        let unit = self.unit();
        egui::Modal::new(egui::Id::unique("hole_spec_dialog")).show(ctx, |ui| {
            hole_spec_dialog_form(ui, &mut d, &labels, unit, suggestion, &mut action);
        });
        match action {
            DialogAction::None => self.holes.dialog = Some(d),
            DialogAction::Cancel => {}
            DialogAction::Save => self.hole_spec_dialog_save(d),
        }
    }

    /// 規格對話框標籤全數預取：Modal closure 借 &mut 對話框狀態，
    /// 不能再借 self 取字，所以先收成 struct 傳入表單。
    fn hole_dialog_labels(&self, d: &HoleSpecDialog) -> HoleDialogLabels {
        let title = self
            .tr(if d.spec_id.is_some() {
                "dialog.holes.edit_title"
            } else {
                "dialog.holes.add_title"
            })
            .to_owned();
        let preset_label = self.tr("dialog.holes.preset").to_owned();
        let custom_label = self.tr("dialog.holes.custom").to_owned();
        let preset_options: Vec<String> = THREAD_PRESETS
            .iter()
            .map(|p| {
                self.tr_args(
                    "dialog.holes.preset_option",
                    &[
                        ("label", &p.label()),
                        ("diameter", &self.unit().format_mm(p.tap_drill_diameter)),
                    ],
                )
            })
            .collect();
        let preset_names: Vec<String> = THREAD_PRESETS
            .iter()
            .map(|p| {
                self.tr_args(
                    "panel.holes.default_thread_name",
                    &[("designation", p.designation)],
                )
            })
            .collect();
        let name_label = self.tr("dialog.holes.name").to_owned();
        let diameter_label = self.tr("dialog.holes.diameter").to_owned();
        let thread_label = self.tr("dialog.holes.thread").to_owned();
        let pitch_label = self.tr("dialog.holes.pitch").to_owned();
        let triangle_label = self.tr("panel.thread.triangle").to_owned();
        let trapezoid_label = self.tr("panel.thread.trapezoid").to_owned();
        let right_label = self.tr("panel.thread.right").to_owned();
        let left_label = self.tr("panel.thread.left").to_owned();
        let through_label = self.tr("dialog.holes.through").to_owned();
        let depth_label = self.tr("dialog.holes.depth").to_owned();
        let max_turns_label = self.tr("dialog.holes.max_turns_enabled").to_owned();
        let turns_unit_label = self.tr("dialog.holes.turns_unit").to_owned();
        let max_turns_auto_label = self.tr("dialog.holes.max_turns_auto").to_owned();
        let cs_label = self.tr("dialog.holes.countersink_enabled").to_owned();
        let cs_diameter_label = self.tr("dialog.holes.countersink_diameter").to_owned();
        let cs_depth_label = self.tr("dialog.holes.countersink_depth").to_owned();
        let cs_conical_label = self.tr("dialog.holes.countersink_conical").to_owned();
        let save_label = self.tr("dialog.holes.save").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();

        // 建議圈數：盲孔用深度、貫穿用選取實體厚度估計（沒選實體
        // 算不出來，自動上限切削時依實際宿主厚度算）
        let suggestion = self.thread_turn_suggestion(
            d.through,
            d.depth,
            d.pitch_enabled.then_some(d.pitch),
        );
        let suggested_label = suggestion.map(|(turns, length)| {
            self.tr_args(
                "dialog.holes.max_turns_suggested",
                &[
                    ("turns", &trim_num(turns)),
                    ("length", &self.unit().format_mm(length)),
                    ("pitch", &self.unit().format_mm(d.pitch)),
                    ("unit", self.unit().code()),
                ],
            )
        });
        let over_label = (d.max_turns_enabled
            && suggestion.is_some_and(|(turns, _)| d.max_turns > turns))
        .then(|| self.tr("dialog.holes.max_turns_over").to_owned());
        HoleDialogLabels { title, preset_label, custom_label, preset_options,
            preset_names, name_label, diameter_label, thread_label, pitch_label,
            triangle_label, trapezoid_label, right_label, left_label, through_label,
            depth_label, max_turns_label, turns_unit_label, max_turns_auto_label,
            cs_label, cs_diameter_label, cs_depth_label, cs_conical_label,
            save_label, cancel_label, suggested_label, over_label }
    }

    fn hole_spec_dialog_save(&mut self, d: HoleSpecDialog) {
        // 標示留空時 doc 補客製標示；螺距未勾選（舊檔遷移）存 None
        let thread = Some(d.thread.trim().to_owned()).filter(|t| !t.is_empty());
        let pitch = d.pitch_enabled.then_some(d.pitch);
        let depth = (!d.through).then_some(d.depth);
        let max_turns = d.max_turns_enabled.then_some(d.max_turns);
        let countersink = d.countersink_enabled.then_some(HoleCountersink {
            diameter: d.countersink_diameter,
            depth: d.countersink_depth,
            conical: d.countersink_conical,
        });
        let rev = self.core.doc_rev;
        match &d.spec_id {
            Some(spec_id) => self.exec_then(Command::UpdateHoleSpec {
                spec_id: spec_id.clone(),
                name: d.name.clone(),
                diameter: d.diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile: Some(d.profile),
                left_hand: d.left_hand,
            }, HolesAfter::HoleSpecSaved(d.clone(), rev)),
            None => self.exec_then(Command::AddHoleSpec {
                name: d.name.clone(),
                diameter: d.diameter,
                thread,
                pitch,
                depth,
                countersink,
                max_turns,
                profile: Some(d.profile),
                left_hand: d.left_hand,
            }, HolesAfter::HoleSpecSaved(d, rev)),
        }
    }

    /// 規格存檔收尾（adapter exec 後回呼）：成功選定規格並打開
    /// 管理面板；失敗保留對話框，錯誤訊息已由 exec 顯示。
    pub(super) fn hole_spec_saved(&mut self, d: HoleSpecDialog, rev_before: u64, rev_after: u64) {
        if rev_before != rev_after {
            self.holes.selected_spec_id = d
                .spec_id
                .clone()
                .or_else(|| self.doc().hole_specs.last().map(|s| s.id.clone()));
            self.holes.open = true;
        } else {
            self.holes.dialog = Some(d);
        }
    }

    // ---------- 孔規格管理面板 ----------
}

/// 螺紋孔規格對話框的預取標籤（Modal closure 內不借 self）。
struct HoleDialogLabels {
    title: String,
    preset_label: String,
    custom_label: String,
    preset_options: Vec<String>,
    preset_names: Vec<String>,
    name_label: String,
    diameter_label: String,
    thread_label: String,
    pitch_label: String,
    triangle_label: String,
    trapezoid_label: String,
    right_label: String,
    left_label: String,
    through_label: String,
    depth_label: String,
    max_turns_label: String,
    turns_unit_label: String,
    max_turns_auto_label: String,
    cs_label: String,
    cs_diameter_label: String,
    cs_depth_label: String,
    cs_conical_label: String,
    save_label: String,
    cancel_label: String,
    suggested_label: Option<String>,
    over_label: Option<String>,
}

fn hole_spec_dialog_form(ui: &mut egui::Ui, d: &mut HoleSpecDialog,
    labels: &HoleDialogLabels, unit: geom::LengthUnit,
    suggestion: Option<(f64, f64)>, action: &mut DialogAction) {
    ui.set_width(420.0);
    ui.label(RichText::new(labels.title.as_str()).strong().size(15.0));
    ui.add_space(4.0);
    // 內建規格下拉：選了自動帶底孔徑／螺距／標示（名稱未改過也跟著換），
    // 之後仍可改孔徑；選「客製」則孔徑／螺距／標示全部自填
    ui.horizontal(|ui| {
        ui.label(RichText::new(labels.preset_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
        let selected_text = d
            .preset
            .and_then(|i| labels.preset_options.get(i).cloned())
            .unwrap_or_else(|| labels.custom_label.clone());
        egui::ComboBox::from_id_salt("hole_thread_preset")
            .selected_text(selected_text)
            .width(240.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(d.preset.is_none(), labels.custom_label.as_str()).clicked() {
                    d.preset = None;
                }
                for (i, option) in labels.preset_options.iter().enumerate() {
                    if ui.selectable_label(d.preset == Some(i), option.as_str()).clicked()
                        && d.preset != Some(i)
                    {
                        d.preset = Some(i);
                        let preset = THREAD_PRESETS[i];
                        d.diameter = preset.tap_drill_diameter;
                        d.pitch = preset.pitch;
                        d.pitch_enabled = true;
                        d.thread = preset.label();
                        d.thread_auto = true;
                        d.profile = preset.profile;
                        if d.name_auto {
                            d.name = labels.preset_names[i].clone();
                        }
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(labels.name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
        if ui
            .add_sized([260.0, 24.0], egui::TextEdit::singleline(&mut d.name))
            .changed()
        {
            d.name_auto = false;
        }
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(labels.thread_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
        if ui
            .add(egui::TextEdit::singleline(&mut d.thread).desired_width(160.0))
            .changed()
        {
            d.thread_auto = false;
        }
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(labels.diameter_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
        drag_value_length(ui, &mut d.diameter, 0.1, 0.01..=1000.0, unit, false);
        ui.label(RichText::new(unit.code()).size(11.5).color(LIGHT_CAD.muted));
        ui.checkbox(&mut d.pitch_enabled, labels.pitch_label.as_str());
        if ui
            .add_enabled_ui(d.pitch_enabled, |ui| {
                drag_value_length(ui, &mut d.pitch, 0.05, 0.01..=100.0, unit, false)
            })
            .inner
            .changed()
            && d.thread_auto
            && let Some(preset) = d.preset.map(|i| THREAD_PRESETS[i])
        {
            // 改螺距時自動標示跟著改（M6 × 1.0 → M6 × 0.75）
            d.thread = preset.label_with_pitch(d.pitch);
        }
        ui.label(RichText::new(unit.code()).size(11.5).color(LIGHT_CAD.muted));
    });
    // 牙型與旋向：與實體螺紋同一組選項（上下導角不適用
    hole_spec_dialog_form_rest(ui, d, labels, unit, suggestion, action);
}

fn hole_spec_dialog_form_rest(ui: &mut egui::Ui, d: &mut HoleSpecDialog,
    labels: &HoleDialogLabels, unit: geom::LengthUnit,
    suggestion: Option<(f64, f64)>, action: &mut DialogAction) {
    hole_spec_dialog_profile(ui, d, labels, unit, suggestion);
    hole_spec_dialog_countersink(ui, d, labels, unit);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button(labels.save_label.as_str()).clicked() {
            *action = DialogAction::Save;
        }
        if ui.button(labels.cancel_label.as_str()).clicked() {
            *action = DialogAction::Cancel;
        }
    });
}

fn hole_spec_dialog_profile(ui: &mut egui::Ui, d: &mut HoleSpecDialog,
    labels: &HoleDialogLabels, unit: geom::LengthUnit,
    suggestion: Option<(f64, f64)>) {
    // 螺孔，入口倒角用下方沉孔／埋頭）
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("hole_thread_profile")
            .selected_text(if d.profile == ThreadProfile::Trapezoid {
                labels.trapezoid_label.as_str()
            } else {
                labels.triangle_label.as_str()
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut d.profile, ThreadProfile::Triangle, labels.triangle_label.as_str());
                ui.selectable_value(&mut d.profile, ThreadProfile::Trapezoid, labels.trapezoid_label.as_str());
            });
        egui::ComboBox::from_id_salt("hole_thread_hand")
            .selected_text(if d.left_hand { labels.left_label.as_str() } else { labels.right_label.as_str() })
            .width(52.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut d.left_hand, false, labels.right_label.as_str());
                ui.selectable_value(&mut d.left_hand, true, labels.left_label.as_str());
            });
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut d.through, labels.through_label.as_str());
        if !d.through {
            ui.label(RichText::new(labels.depth_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
            drag_value_length(ui, &mut d.depth, 0.5, 0.01..=10000.0, unit, false);
            ui.label(RichText::new(unit.code()).size(11.5).color(LIGHT_CAD.muted));
        }
    });
    // 牙型圈數上限：預設自動＝建議圈數；勾選自訂，超過
    // 建議值提示效能影響（牙型不會更長、只增加切削負擔）
    ui.horizontal(|ui| {
        if ui.checkbox(&mut d.max_turns_enabled, labels.max_turns_label.as_str()).changed()
            && d.max_turns_enabled
            && let Some((turns, _)) = suggestion
        {
            d.max_turns = turns;
        }
        if d.max_turns_enabled {
            ui.add(egui::DragValue::new(&mut d.max_turns).speed(1.0).range(1.0..=10000.0));
            ui.label(RichText::new(labels.turns_unit_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
    });
    match &labels.suggested_label {
        Some(label) => {
            ui.label(RichText::new(label.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
        None => {
            ui.label(
                RichText::new(labels.max_turns_auto_label.as_str())
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
        }
    }
    if let Some(label) = &labels.over_label {
        ui.label(RichText::new(label.as_str()).size(11.5).color(egui::Color32::from_rgb(200, 120, 40)));
    }
}

fn hole_spec_dialog_countersink(ui: &mut egui::Ui, d: &mut HoleSpecDialog,
    labels: &HoleDialogLabels, unit: geom::LengthUnit) {
    ui.checkbox(&mut d.countersink_enabled, labels.cs_label.as_str());
    if d.countersink_enabled {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.label(
                RichText::new(labels.cs_diameter_label.as_str())
                    .size(12.0)
                    .color(LIGHT_CAD.muted),
            );
            drag_value_length(ui, &mut d.countersink_diameter, 0.1, 0.01..=1000.0, unit, false);
            ui.label(
                RichText::new(labels.cs_depth_label.as_str())
                    .size(12.0)
                    .color(LIGHT_CAD.muted),
            );
            drag_value_length(ui, &mut d.countersink_depth, 0.1, 0.01..=10000.0, unit, false);
            ui.label(RichText::new(unit.code()).size(11.5).color(LIGHT_CAD.muted));
        });
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.checkbox(&mut d.countersink_conical, labels.cs_conical_label.as_str());
        });
    }
}
