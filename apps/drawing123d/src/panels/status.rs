//! 狀態列、訊息浮窗，以及下方介面的總組裝（bottom_ui）。

use super::labels::node_label;
use super::scale::{scale_panel_ui, stale_ids, ScaleExit};
use super::widgets::TITLE;
use crate::anim_ctrl::REC_BAR_ID;
use crate::feature_ctrl::FeatureKind;
use crate::{App, SubSelection};
use doc::SceneNode;
use egui::{pos2, Align2, Color32, Context, Id, Margin, Order, Rect, RichText, Ui};
use geom::LengthUnit;
use std::time::Duration;
use ui_kit::icons::Icons;
use viewport::DisplayMode;
use viewport_egui::NavMode;

/// 提示訊息的上緣：錄製控制列在畫面上時排到它下面，不蓋住停止／取消。
fn toast_top(stage_top: f32, rec_bar: Option<Rect>) -> f32 {
    let top = stage_top + 16.0;
    rec_bar.map_or(top, |bar| top.max(bar.bottom() + 8.0))
}

impl App {
    // ---------- 狀態列與訊息 ----------

    // 狀態列提示依目前模式組裝：放置、草圖、選取各給下一步操作說明。
    fn status_hint(&self) -> String {
        if let Some(a) = self.input.armed {
            return self.tr_args(
                "panel.hint.cancel_suffix",
                &[("prompt", a.prompt(self.profile, self.i18n()))],
            );
        }
        if let Some(h) = self.input.drag_status(self.i18n()) {
            return h;
        }
        if self.blocks.picking.is_some() {
            return self.tr("panel.blocks.pick_hint").into();
        }
        if let Some(key) = self.interact.hint_key() {
            return self.tr(key).into();
        }
        if let Some(h) = self.arrange_status_hint() {
            return h.into();
        }
        if let Some(p) = &self.panels.place {
            return self.tr_args(
                "panel.hint.place_size",
                &[("name", self.tr(p.kind.label_key()))],
            );
        }
        if let Some(ss) = &self.sketch_session {
            // v0.24：草圖模式的狀態列顯示約束診斷（自由度、衝突），跟工具列的狀態同一份快取。
            let mut hint = self.tr("panel.hint.sketch").to_string();
            if let Some(d) = ss.diagnosis() {
                let text = if !d.conflicting.is_empty() {
                    self.tr_args(
                        "panel.sketch.status_conflict",
                        &[("count", &d.conflicting.len().to_string())],
                    )
                } else if d.dof == 0 {
                    self.tr("panel.sketch.status_defined").to_owned()
                } else {
                    self.tr_args("panel.sketch.status_dof", &[("count", &d.dof.to_string())])
                };
                hint.push_str(" | ");
                hint.push_str(&text);
            }
            return hint;
        }
        if let Some(fs) = &self.feature_session {
            return match fs.kind {
                FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                    self.tr("panel.hint.extrude")
                }
                FeatureKind::ExtrudeLines { .. } => self.tr("panel.hint.extrude"),
                FeatureKind::RevolveSketch { .. } => self.tr("panel.hint.revolve"),
                FeatureKind::Fillet { .. } => self.tr("panel.hint.fillet"),
                FeatureKind::Chamfer { .. } => self.tr("panel.hint.chamfer"),
                FeatureKind::Shell { .. } => self.tr("panel.hint.shell"),
                FeatureKind::EdgeTweak { .. } => self.tr("panel.hint.edgetweak"),
                FeatureKind::TextExtrude { .. } => self.tr("panel.hint.text"),
            }
            .into();
        }
        if let Some(nav) = self.chrome.nav {
            return match nav {
                NavMode::Orbit => self.tr("panel.hint.nav_orbit"),
                NavMode::Pan => self.tr("panel.hint.nav_pan"),
                NavMode::Zoom => self.tr("panel.hint.nav_zoom"),
            }
            .into();
        }
        if self.scale_panel_open() {
            return self.tr("panel.hint.scale").into();
        }
        match &self.sub_sel {
            Some(SubSelection::Edges { .. }) => {
                return self.tr("panel.hint.edge_selected").into();
            }
            Some(SubSelection::Vertex { .. }) => {
                return self.tr("panel.hint.vertex_selected").into();
            }
            _ => {}
        }
        let arch = self.profile == crate::UiProfile::Architectural;
        if self.selection().is_empty() {
            let key = match (arch, self.gizmo.enabled) {
                (true, true) => "panel.hint.gizmo_need_target",
                (true, false) => "panel.hint.idle_arch",
                _ => "panel.hint.idle",
            };
            self.tr(key).into()
        } else if matches!(self.selection().as_slice(), [id] if matches!(self.doc().get(id), Some(SceneNode::Sketch(_))))
        {
            // 選到草圖（未進編輯）就講清楚端點修改在哪，免得只看到智慧縮放。
            self.tr("panel.hint.sketch_selected").into()
        } else if self.gizmo.enabled {
            self.tr("panel.hint.gizmo").into()
        } else {
            self.tr(if arch { "panel.hint.context_arch" } else { "panel.hint.context" }).into()
        }
    }

    pub(crate) fn status_bar_ui(&mut self, ui: &mut Ui) {
        let hint = self.status_hint();
        let sel = self.selection();
        let sel_text = if sel.is_empty() {
            self.tr_args(
                "panel.status.count",
                &[("count", &self.doc().nodes.len().to_string())],
            )
        } else {
            let names: Vec<String> = sel
                .iter()
                .filter_map(|id| self.doc().get(id))
                .map(|n| node_label(n, self.i18n()))
                .collect();
            let name = if names.len() > 2 {
                self.tr_args("panel.sel.count", &[("count", &names.len().to_string())])
            } else {
                names.join(self.tr("msg.sel.name_sep"))
            };
            match self.bbox_for_ids(Some(sel)) {
                Some(b) => self.tr_args(
                    "panel.status.selected_size",
                    &[
                        ("name", &name),
                        ("x", &self.unit().format_mm(b.max[0] - b.min[0])),
                        ("y", &self.unit().format_mm(b.max[1] - b.min[1])),
                        ("z", &self.unit().format_mm(b.max[2] - b.min[2])),
                        ("unit", self.unit().code()),
                    ],
                ),
                None => self.tr_args("panel.status.selected", &[("name", &name)]),
            }
        };
        let busy = self.worker.is_busy();
        let units = self.tr_args(
            "panel.status.line",
            &[
                (
                    "snap",
                    if self.snap.cfg.enabled {
                        self.tr("panel.status.on")
                    } else {
                        self.tr("panel.status.off")
                    },
                ),
                (
                    "busy",
                    if busy {
                        self.tr("panel.status.busy")
                    } else {
                        self.tr("panel.status.ready")
                    },
                ),
            ],
        );
        let frame = egui::Frame::NONE
            .fill(Color32::from_rgb(228, 234, 241))
            .inner_margin(Margin::symmetric(10, 4));
        let current_unit = self.unit();
        let unit_tip = self.tr("panel.unit.tip").to_owned();
        let metric = self.tr("panel.unit.metric").to_owned();
        let imperial = self.tr("panel.unit.imperial").to_owned();
        let web = self.tr("panel.unit.web").to_owned();
        let mut picked_unit: Option<LengthUnit> = None;
        let view_tip = self.tr("menu.display.view_tip").to_owned();
        let view_label = self.tr(match self.view.display_mode {
                DisplayMode::RenderPreview => "menu.display.render_preview",
                DisplayMode::Wire => "menu.display.wire",
                DisplayMode::Shaded => "menu.display.shaded",
                DisplayMode::ShadedEdges => "menu.display.general",
            })
            .to_owned();
        let view_general = self.tr("menu.display.general").to_owned();
        let view_render = self.tr("menu.display.render_preview").to_owned();
        let view_wire = self.tr("menu.display.wire").to_owned();
        let mut picked_view: Option<DisplayMode> = None;
        // 手機窄寬：優先保留單位按鈕（最右側）與提示，隱藏吸附/核心狀態
        // 與選取尺寸文字，避免單位按鈕被擠出畫面或點不到。
        let narrow = ui.available_width() < 640.0;
        egui::Panel::bottom("statusbar")
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if narrow { 8.0 } else { 16.0 };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let muted = Color32::from_rgb(91, 107, 125);
                        // 單位按鈕常駐狀態列右側、直接顯示目前單位（0.26.0）；
                        // 只顯示代號控制寬度，不擠掉既有項目，手機也可點。
                        egui::ComboBox::from_id_salt("unit_menu")
                            .selected_text(current_unit.code())
                            .width(if narrow { 68.0 } else { 56.0 })
                            .show_ui(ui, |ui| {
                                ui.label(RichText::new(&metric).size(11.0).color(muted));
                                for u in [
                                    LengthUnit::Mm,
                                    LengthUnit::Cm,
                                    LengthUnit::M,
                                    LengthUnit::Km,
                                ] {
                                    if ui.selectable_label(u == current_unit, u.code()).clicked() {
                                        picked_unit = Some(u);
                                    }
                                }
                                ui.separator();
                                ui.label(RichText::new(&imperial).size(11.0).color(muted));
                                for u in [LengthUnit::In, LengthUnit::Ft, LengthUnit::Mi] {
                                    if ui.selectable_label(u == current_unit, u.code()).clicked() {
                                        picked_unit = Some(u);
                                    }
                                }
                                ui.separator();
                                if ui
                                    .selectable_label(current_unit == LengthUnit::M, &web)
                                    .clicked()
                                {
                                    picked_unit = Some(LengthUnit::M);
                                }
                            })
                            .response
                            .on_hover_text(&unit_tip);
                        // 視圖切換常駐狀態列（0.3）：一般／渲染預覽／線框一鍵切，
                        // 舊顯示選單（含只有實體）保留不消失。
                        egui::ComboBox::from_id_salt("view_mode_menu")
                            .selected_text(view_label)
                            .width(if narrow { 76.0 } else { 92.0 })
                            .show_ui(ui, |ui| {
                                for (label, mode) in [
                                    (&view_general, DisplayMode::ShadedEdges),
                                    (&view_render, DisplayMode::RenderPreview),
                                    (&view_wire, DisplayMode::Wire),
                                ] {
                                    if ui
                                        .selectable_label(self.view.display_mode == mode, label)
                                        .clicked()
                                    {
                                        picked_view = Some(mode);
                                    }
                                }
                            })
                            .response
                            .on_hover_text(&view_tip);
                        if !narrow {
                            ui.label(RichText::new(units).size(12.0).color(muted));
                            ui.label(RichText::new(sel_text).size(12.0).color(TITLE));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(hint)
                                        .size(12.0)
                                        .color(Color32::from_rgb(58, 74, 92)),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        if let Some(u) = picked_unit {
            self.set_display_unit(u);
        }
        if let Some(mode) = picked_view {
            self.view.display_mode = mode;
        }
    }

    fn toast_ui(&mut self, ctx: &Context, stage: Rect) {
        let rec_bar = self
            .anim
            .recording()
            .then(|| ctx.memory(|m| m.area_rect(Id::unique(REC_BAR_ID))))
            .flatten();
        let Some((msg, error, at)) = &self.panels.toast else {
            return;
        };
        // 長的訊息多留一點時間看
        let more = (msg.chars().count().saturating_sub(25) as u64 * 70).min(4000);
        let life = Duration::from_millis(if *error { 4500 } else { 2600 } + more);
        let Some(left) = life.checked_sub(at.elapsed()) else {
            self.panels.toast = None;
            return;
        };
        let fill = if *error {
            Color32::from_rgba_unmultiplied(176, 46, 32, 242)
        } else {
            Color32::from_rgba_unmultiplied(33, 47, 62, 235)
        };
        egui::Area::new(Id::unique("toast"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(stage.center().x, toast_top(stage.top(), rec_bar)))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(fill)
                    .corner_radius(6.0)
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        let label = egui::Label::new(RichText::new(msg).color(Color32::WHITE));
                        // 手機上放不下一行時換行
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let room = stage.width() - 56.0;
                        if ui.painter().layout_no_wrap(msg.clone(), font, Color32::WHITE).size().x > room {
                            ui.set_width(room);
                            ui.add(label.wrap());
                        } else {
                            ui.add(label.extend());
                        }
                    });
            });
        ctx.request_repaint_after(left);
    }

    /// 畫面下方的所有浮動控制項。
    // 下方介面總組裝：放置／縮放／情境列／排列／浮窗的顯示順序與互斥在這裡定，
    // 進入草圖或特徵編輯時先結束放置，避免兩套暫態打架。
    pub(crate) fn bottom_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        // 進入草圖或特徵編輯時結束放置
        if self.sketch_session.is_some()
            || self.feature_session.is_some()
            || !self.selection().is_empty()
        {
            self.cancel_place();
        }
        self.place_panel_ui(ctx, icons, stage);
        // 縮放面板 context 試點：狀態＋唯讀 core 進、出口 enum 出，
        // exec 與 gizmo 收尾仍由 App 做，順序與原本一致。
        let need_bbox = self.with_panels(|state, core| stale_ids(state, core));
        let bbox = need_bbox
            .as_deref()
            .and_then(|ids| self.bbox_for_ids(Some(ids)));
        let exit = self.with_panels(|state, core| {
            scale_panel_ui(state, core, bbox, ctx, icons, stage)
        });
        match exit {
            ScaleExit::Apply(cmd) => {
                self.exec(cmd);
                self.gizmo.mode = viewport::gizmo::GizmoMode::Combined;
                self.gizmo.enabled = false;
            }
            ScaleExit::Cancel => {
                self.gizmo.cancel();
                self.gizmo.mode = viewport::gizmo::GizmoMode::Combined;
                self.gizmo.enabled = false;
            }
            ScaleExit::None => {}
        }
        self.context_bar_ui(ctx, icons, stage);
        self.arrange_panel_ui(ctx, icons, stage);
        self.toast_ui(ctx, stage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_does_not_cover_the_recording_bar() {
        // 迴歸：「開始錄製」提示蓋住錄製列的停止／取消。
        let mut app = App::new();
        app.anim_start_recording(false);
        assert!(app.anim.recording());
        app.panels.toast("開始錄製", false);
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 800.0));
        let stage = Rect::from_min_max(pos2(0.0, 80.0), pos2(1280.0, 800.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let ctx = Context::default();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                app.anim_rec_bar_ui(ui.ctx());
                app.toast_ui(ui.ctx(), stage);
            });
            out.textures_delta.clear();
        }
        let rect = |name: &'static str| ctx.memory(|m| m.area_rect(Id::unique(name))).expect(name);
        let (bar, toast) = (rect(REC_BAR_ID), rect("toast"));
        assert!(!bar.intersects(toast), "{bar:?} {toast:?}");
    }
}
