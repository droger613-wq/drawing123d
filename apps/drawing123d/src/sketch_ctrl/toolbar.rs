//! SketchSession 浮動工具條 UI（工具、約束、尺寸輸入）。//!
//! 工具列只回傳 `SketchUiAction`、不自己執行：加約束、改尺寸、結束編輯
//! 都要走 Command 與 Undo，執行權留在呼叫端；這裡只負責入口常駐可見
//! （不能用的約束灰掉不消失）與把選取組合翻成可用動作。

use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use geom::sketch::{dist2, entity_id};
use geom::sketch_constraints::{SketchConstraint};
use geom::{SketchEntity};
use i18n::I18n;
use ui_kit::{num_field_length, num_field_unit, toolbar_button, LIGHT_CAD};
use super::{SketchTool, SketchUiAction, SketchSession};
use super::constraints::{dim_field_ui, applicable_for, build_manual_constraint, constraint_label, constraint_glyph, constraint_summary, CONSTRAINT_KINDS};

impl SketchSession {
    /// 繪製 2D 草圖模式浮動工具條。
    /// `selected` 是目前選中的圖元（帶型別，供約束按鈕過濾用），`constraints` 是草圖已有的約束。
    pub fn toolbar_ui(
        &mut self,
        ui: &mut Ui,
        entity_count: usize,
        region_count: usize,
        selected: &[SketchEntity],
        constraints: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchUiAction {
        let mut act = SketchUiAction::None;
        Frame::new()
            .fill(Color32::from_rgb(248, 250, 253))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(i18n.t("panel.sketch.title"));
                    ui.label(
                        egui::RichText::new(i18n.t_args("panel.sketch.info", &[("entities", &entity_count.to_string()), ("regions", &region_count.to_string())]))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                    ui.separator();

                    let tools = [
                        SketchTool::Select,
                        SketchTool::Dimension,
                        SketchTool::Rect,
                        SketchTool::Circle,
                        SketchTool::Polyline,
                        SketchTool::Arc3,
                        SketchTool::ArcCenter,
                        SketchTool::Polygon,
                        SketchTool::Ellipse,
                        SketchTool::Spline,
                        SketchTool::Trim,
                        SketchTool::Extend,
                        SketchTool::Fillet,
                        SketchTool::Offset,
                        SketchTool::Project,
                    ];
                    for t in tools {
                        if toolbar_button(ui, t.display_name(i18n), self.tool == t).clicked() {
                            self.set_tool(t);
                        }
                    }

                    match self.tool {
                        SketchTool::Polygon => {
                            ui.separator();
                            let (v, _) = num_field_unit(ui, i18n.t("panel.sketch.sides"), &mut self.poly_buf, 36.0, i18n.t("panel.sketch.sides_unit"));
                            if let Some(n) = v {
                                self.polygon_sides = (n.round() as usize).clamp(3, 24);
                            }
                        }
                        SketchTool::Fillet => {
                            ui.separator();
                            let (v, _) = num_field_length(ui, i18n.t("panel.sketch.radius"), &mut self.fillet_buf, 44.0, self.unit);
                            if let Some(r) = v && r > 0.05 {
                                self.fillet_radius = r;
                            }
                        }
                        SketchTool::Offset => {
                            ui.separator();
                            let (v, _) = num_field_length(ui, i18n.t("panel.sketch.offset"), &mut self.offset_buf, 44.0, self.unit);
                            if let Some(d) = v && d > 0.05 {
                                self.offset_dist = d;
                            }
                        }
                        _ => {}
                    }

                    ui.separator();
                    ui.checkbox(&mut self.snap_enabled, i18n.t("panel.sketch.snap"));
                    if ui.button(i18n.t("panel.sketch.align_view")).clicked() {
                        act = SketchUiAction::AlignView;
                    }
                    if region_count > 0 {
                        if toolbar_button(ui, i18n.t("tool.extrude.label"), false).clicked() {
                            act = SketchUiAction::StartExtrude;
                        }
                        if toolbar_button(ui, i18n.t("panel.sketch.revolve"), false).clicked() {
                            act = SketchUiAction::StartRevolve;
                        }
                    }
                    if toolbar_button(ui, i18n.t("tool.smartscale.label"), false)
                        .on_hover_text(i18n.t("tool.ctx_smartscale_sketch.tip"))
                        .clicked()
                    {
                        act = SketchUiAction::SmartScale;
                    }
                    if ui.button(i18n.t("panel.sketch.finish")).clicked() {
                        act = SketchUiAction::Finish;
                    }
                });
                // ---- v0.24 約束區（交接文件階段 2）：第二列是約束狀態、符號顯示模式、
                // 推斷的關係與「進階約束」；選取圖元時多一列情境列（可加的關係＋已有的）。
                // 尺寸改用智慧尺寸工具，固定 11 顆約束按鈕收進「進階約束」。 ----
                if let a @ SketchUiAction::SetConstraintEnabled { .. } = self.constraint_status_ui(ui, constraints, i18n) {
                    act = a;
                }
                if self.tool == SketchTool::Select {
                    let a = self.context_row_ui(ui, selected, constraints, i18n);
                    if !matches!(a, SketchUiAction::None) {
                        act = a;
                    }
                }
                if self.show_advanced {
                    let applicable = applicable_for(selected, constraints);
                    ui.horizontal_wrapped(|ui| {
                        for kind in CONSTRAINT_KINDS {
                            let enabled = applicable.contains(&kind);
                            let label = format!("{} {}", constraint_glyph(kind), constraint_label(kind, i18n));
                            let btn = egui::Button::new(egui::RichText::new(label).size(13.0))
                                .min_size(egui::vec2(52.0, 32.0));
                            let resp = ui.add_enabled(enabled, btn).on_hover_text(if enabled {
                                constraint_label(kind, i18n).to_owned()
                            } else {
                                i18n.t("panel.sketch.constraint_pick_hint").to_owned()
                            });
                            if resp.clicked()
                                && let Some(c) = build_manual_constraint(kind, selected)
                            {
                                act = SketchUiAction::AddConstraint(c);
                            }
                        }
                    });
                }
                // ---- 邊長拉伸列（單選一條線段時）：輸入邊長套用
                // （起點固定、終點沿邊移動；有尺寸約束同步改值），
                // 或直接拖端點／拖邊拉伸（見 hint）。 ----
                if let [SketchEntity::Line { id, a, b }] = selected {
                    let cur_len = dist2(*a, *b);
                    if self.edge_len_id.as_deref() != Some(id.as_str()) {
                        self.edge_len_id = Some(id.clone());
                        self.edge_len_buf = self.unit.format_mm(cur_len);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let (v, resp) = num_field_length(
                            ui,
                            i18n.t("panel.sketch.edge_length"),
                            &mut self.edge_len_buf,
                            56.0,
                            self.unit,
                        );
                        if let Some(length) = v {
                            if length > 0.0 {
                                act = SketchUiAction::StretchEdge {
                                    entity_id: id.clone(),
                                    length,
                                };
                            }
                        } else if !resp.has_focus()
                            && geom::units::parse_length(&self.edge_len_buf, self.unit)
                                .is_some_and(|cur| (cur - cur_len).abs() > 1e-9)
                        {
                            self.edge_len_buf = self.unit.format_mm(cur_len);
                        }
                        ui.label(
                            egui::RichText::new(i18n.t("panel.sketch.edge_stretch_hint"))
                                .size(11.5)
                                .color(LIGHT_CAD.muted),
                        );
                    });
                }
                if selected.is_empty() && self.show_advanced {
                    ui.label(
                        egui::RichText::new(i18n.t("panel.sketch.constraint_pick_hint"))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                }
                // ---- 點草圖上約束符號後的小窗：停用／啟用、刪除、改尺寸 ----
                if let Some(popup_id) = self.constraint_popup.clone() {
                    match constraints.iter().find(|c| c.id() == popup_id) {
                        Some(c) => {
                            let c = c.clone();
                            Frame::new()
                                .fill(Color32::WHITE)
                                .stroke(Stroke::new(1.0, LIGHT_CAD.accent))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let mut summary =
                                            egui::RichText::new(constraint_summary(&c, i18n, self.unit)).size(12.5);
                                        if !c.is_enabled() {
                                            summary = summary.strikethrough().weak();
                                        }
                                        ui.label(summary);
                                        if let Some(a) = dim_field_ui(&mut self.dim_bufs, ui, &c, self.unit) {
                                            act = a;
                                        }
                                        if c.is_dimension() {
                                            let (key, reference) = if c.is_reference() {
                                                ("panel.sketch.constraint_to_driving", false)
                                            } else {
                                                ("panel.sketch.constraint_to_reference", true)
                                            };
                                            if ui
                                                .add(egui::Button::new(i18n.t(key)).min_size(egui::vec2(52.0, 32.0)))
                                                .clicked()
                                            {
                                                act = SketchUiAction::SetReference {
                                                    constraint_id: c.id().to_owned(),
                                                    reference,
                                                };
                                            }
                                        }
                                        let toggle_label = if c.is_enabled() {
                                            i18n.t("panel.sketch.constraint_disable")
                                        } else {
                                            i18n.t("panel.sketch.constraint_enable")
                                        };
                                        if ui
                                            .add(egui::Button::new(toggle_label).min_size(egui::vec2(52.0, 32.0)))
                                            .clicked()
                                        {
                                            act = SketchUiAction::SetConstraintEnabled {
                                                constraint_id: c.id().to_owned(),
                                                enabled: !c.is_enabled(),
                                            };
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(i18n.t("panel.sketch.constraint_delete"))
                                                    .min_size(egui::vec2(52.0, 32.0)),
                                            )
                                            .clicked()
                                        {
                                            self.constraint_popup = None;
                                            act = SketchUiAction::RemoveConstraint(c.id().to_owned());
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(i18n.t("panel.sketch.constraint_close"))
                                                    .min_size(egui::vec2(52.0, 32.0)),
                                            )
                                            .clicked()
                                        {
                                            self.constraint_popup = None;
                                        }
                                    });
                                });
                        }
                        // 約束已被刪（或換了草圖）：小窗自己關掉。
                        None => self.constraint_popup = None,
                    }
                }
                // ---- 已有約束清單（備用總覽）：預設收合，展開也限高捲動，
                // 不再像舊版十幾列常駐蓋住整個畫面。 ----
                if self.show_advanced && !constraints.is_empty() {
                    self.dim_bufs.retain(|k, _| constraints.iter().any(|c| c.id() == k));
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for c in constraints {
                            ui.horizontal(|ui| {
                                let mut enabled = c.is_enabled();
                                if ui
                                    .checkbox(&mut enabled, "")
                                    .on_hover_text(i18n.t("panel.sketch.constraint_enabled"))
                                    .changed()
                                {
                                    act = SketchUiAction::SetConstraintEnabled {
                                        constraint_id: c.id().to_owned(),
                                        enabled,
                                    };
                                }
                                let mut summary = egui::RichText::new(constraint_summary(c, i18n, self.unit))
                                    .size(11.5)
                                    .color(LIGHT_CAD.muted);
                                if !c.is_enabled() {
                                    summary = summary.strikethrough().weak();
                                }
                                ui.label(summary);
                                if ui.small_button("✕").clicked() {
                                    if self.constraint_popup.as_deref() == Some(c.id()) {
                                        self.constraint_popup = None;
                                    }
                                    act = SketchUiAction::RemoveConstraint(c.id().to_owned());
                                }
                                if let Some(a) = dim_field_ui(&mut self.dim_bufs, ui, c, self.unit) {
                                    act = a;
                                }
                            });
                        }
                    });
                }
                // 畫圖工具下也常駐一行修改入口提示：端點修改只在「選取」
                // 工具，沒寫出來使用者找不到（邊長欄位也要先選線段）。
                if self.tool != SketchTool::Select && entity_count > 0 {
                    ui.label(
                        egui::RichText::new(i18n.t("panel.sketch.edit_hint"))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                }
                ui.label(
                    egui::RichText::new(self.tool.hint(self.hint_step(), i18n))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            });
        act
    }
}
