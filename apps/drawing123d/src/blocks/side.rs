//! 右邊：問題清單、選取積木的說明與操作、變數。

use super::BlocksCtx;
use eframe::egui::{self, Button, Rect, RichText, ScrollArea, Ui, UiBuilder};
use logic_ast::{IssueKind, Shape};
use ui_kit::LIGHT_CAD;

impl BlocksCtx<'_> {
    pub(super) fn side_ui(&mut self, ui: &mut Ui, rect: Rect, narrow: bool) {
        ui.painter().rect_filled(rect, 0.0, LIGHT_CAD.panel_bg);
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink(6.0)), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ScrollArea::vertical().id_salt("blocks_side").auto_shrink(false).show(ui, |ui| {
                if !self.core.model.issues.is_empty() {
                    self.issues_ui(ui, narrow);
                }
                ui.add_enabled_ui(self.usable(), |ui| {
                    self.selected_ui(ui);
                    self.variables_ui(ui);
                });
            });
        });
    }

    fn issues_ui(&mut self, ui: &mut Ui, narrow: bool) {
        self.section(ui, "panel.blocks.issue_title");
        let model = self.core.model;
        for (n, i) in model.issues.iter().enumerate() {
            let what = self.tr(&format!("panel.blocks.issue.{}", i.kind.code()));
            let color = if i.kind.is_warning() { egui::Color32::from_rgb(180, 83, 9) } else { LIGHT_CAD.err_red };
            let name = model.ws.find(&i.block).map(|b| self.tr(&format!("panel.blocks.name.{}", b.kind.to_lowercase())));
            let name = name.filter(|_| i.kind != IssueKind::Unknown).unwrap_or_default();
            let text = if name.is_empty() { what } else { format!("{name}：{what}") };
            let row = ui.push_id(("issue", n), |ui| {
                ui.add(Button::new(RichText::new(text).color(color).size(12.5)).wrap().frame(false))
            });
            if row.inner.clicked() {
                self.state.selected = Some(super::edit::owner(&model.ws, &i.block));
                self.state.reveal = Some(i.block.clone());
                if narrow {
                    self.state.show_side = false;
                }
            }
        }
        ui.separator();
    }

    fn selected_ui(&mut self, ui: &mut Ui) {
        self.section(ui, "panel.blocks.selected");
        let model = self.core.model;
        let Some(b) = self.state.selected.as_deref().and_then(|id| model.ws.find(id)) else {
            ui.label(RichText::new(self.tr("panel.blocks.none_selected")).color(LIGHT_CAD.muted).size(12.5));
            return;
        };
        let key = if logic_ast::def(&b.kind).is_some() { b.kind.to_lowercase() } else { "d123_unknown".into() };
        ui.label(RichText::new(self.tr(&format!("panel.blocks.help.{key}"))).size(12.5));
        ui.horizontal_wrapped(|ui| {
            if ui.button(self.tr("panel.blocks.duplicate")).clicked() {
                self.duplicate_selected(&ui.ctx().clone());
            }
            if ui.button(self.tr("panel.blocks.delete")).clicked() {
                self.delete_selected();
            }
            let on = !b.disabled();
            let key = if on { "panel.blocks.disable" } else { "panel.blocks.enable" };
            if ui.button(self.tr(key)).on_hover_text(self.tr("panel.blocks.disable_tip")).clicked() {
                let mut ws = model.ws.clone();
                if let Some(b) = ws.find_mut(&b.id) {
                    b.set_enabled(!on);
                }
                self.set(ws);
            }
        });
        if b.kind == "controls_if" {
            self.branches_ui(ui, &b.id, b.branches());
        }
        if b.kind == "text_join" {
            self.items_ui(ui, &b.id, b.item_count());
        }
        if let Some(f) = model.ws.function(b) {
            self.params_ui(ui, &f);
        }
        if !matches!(b.shape(), Some(Shape::Event | Shape::Function)) {
            ui.label(RichText::new(self.tr("panel.blocks.alt_hint")).color(LIGHT_CAD.muted).size(11.5));
        }
    }

    fn branches_ui(&mut self, ui: &mut Ui, id: &str, (more, other): (usize, bool)) {
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(more < 20, Button::new(self.tr("panel.blocks.add_else_if"))).clicked() {
                next = Some((more + 1, other));
            }
            if ui.add_enabled(more > 0, Button::new(self.tr("panel.blocks.remove_else_if"))).clicked() {
                next = Some((more - 1, other));
            }
            let mut on = other;
            if ui.checkbox(&mut on, self.tr("panel.blocks.has_else")).changed() {
                next = Some((more, on));
            }
        });
        if let Some((more, other)) = next {
            let mut ws = self.core.model.ws.clone();
            ws.set_branches(id, more, other);
            self.set(ws);
        }
    }

    fn items_ui(&mut self, ui: &mut Ui, id: &str, count: usize) {
        let mut next = count;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(count < 20, Button::new(self.tr("panel.blocks.add_item"))).clicked() {
                next += 1;
            }
            if ui.add_enabled(count > 2, Button::new(self.tr("panel.blocks.remove_item"))).clicked() {
                next -= 1;
            }
        });
        if next != count {
            let mut ws = self.core.model.ws.clone();
            ws.set_items(id, next);
            self.set(ws);
        }
    }

    fn variables_ui(&mut self, ui: &mut Ui) {
        self.section(ui, "panel.blocks.variables");
        let model = self.core.model;
        for v in &model.ws.variables {
            let uses = model.ws.variable_uses(&v.id);
            ui.push_id(("variable", &v.id), |ui| {
                ui.horizontal(|ui| {
                    if let Some(name) = name_field(ui, &v.name)
                        && model.ws.variables.iter().all(|x| x.name != name)
                    {
                        let mut ws = model.ws.clone();
                        ws.rename_variable(&v.id, &name);
                        self.set(ws);
                    }
                    let tip = self.core.i18n.t_args("panel.blocks.var_used", &[("count", &uses.to_string())]);
                    let delete = Button::new(self.tr("panel.blocks.delete"));
                    if ui.add_enabled(uses == 0, delete).on_disabled_hover_text(tip).clicked() {
                        let mut ws = model.ws.clone();
                        ws.variables.retain(|x| x.id != v.id);
                        self.set(ws);
                    }
                });
            });
        }
        if ui.button(self.tr("panel.blocks.var_add")).clicked() {
            let mut ws = model.ws.clone();
            ws.add_variable(&self.new_variable_name());
            self.set(ws);
        }
    }
}

/// 名稱欄：Enter 或離開時才回傳新名稱，Esc 還原；空白不算。
pub(super) fn name_field(ui: &mut Ui, now: &str) -> Option<String> {
    let id = ui.scope_id().with("name");
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.to_owned());
    let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(120.0));
    if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    if !resp.lost_focus() {
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    let text = text.trim().to_owned();
    (!ui.input(|i| i.key_pressed(egui::Key::Escape)) && !text.is_empty() && text != now).then_some(text)
}
