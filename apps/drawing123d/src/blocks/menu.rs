//! 積木上的欄位：就地打字，或打開選單選一個。

use super::layout::{FONT, Layout};
use super::text::Words;
use super::{BlocksCtx, FieldAt, Typing, edit};
use eframe::egui::{self, Area, Color32, FontId, Frame, Key, Margin, Order, Rect, RichText, ScrollArea, Sense, Ui, vec2};
use geom::material::normalize_hex;
use logic_ast::{FieldDef, FieldKind, Shape};
use ui_kit::material_ui::palette_swatches;
use ui_kit::{LIGHT_CAD, disable_ime_while_focused, focus_field};

enum Chosen {
    Value(String),
    Pick,
    NewVariable,
}

impl BlocksCtx<'_> {
    fn field_def(&self, at: &FieldAt) -> Option<&'static FieldDef> {
        self.core.model.ws.find(&at.block)?.def()?.fields.iter().find(|f| f.name == at.field)
    }

    pub(super) fn open_field(&mut self, at: FieldAt, rect: Rect) {
        let Some(f) = self.field_def(&at) else { return };
        let Some(b) = self.core.model.ws.find(&at.block) else { return };
        if matches!(f.kind, FieldKind::Text | FieldKind::Number { .. }) {
            let text = match f.kind {
                FieldKind::Number { .. } => b.number(&f.name).map(super::text::number_text).unwrap_or_default(),
                _ => b.text(&f.name).to_owned(),
            };
            self.state.typing = Some(Typing { at, text, fresh: true });
        } else {
            self.state.menu = Some((at, rect, true));
        }
    }

    // ---------- 打字 ----------

    pub(super) fn typing_ui(&mut self, ui: &mut Ui, layout: &Layout) {
        let view = self.view();
        let Some(t) = &mut self.state.typing else { return };
        let Some(rect) = layout.field_rect(&t.at.block, &t.at.field).map(|r| view.rect(r)) else {
            self.state.typing = None;
            return;
        };
        let is_number = match self.core.model.ws.find(&t.at.block).and_then(|b| b.def()) {
            Some(d) => d.fields.iter().any(|f| f.name == t.at.field && matches!(f.kind, FieldKind::Number { .. })),
            None => false,
        };
        let width = rect.width().max(if is_number { 56.0 } else { 120.0 });
        let rect = Rect::from_min_size(rect.min, vec2(width, rect.height().max(22.0)));
        ui.set_clip_rect(self.state.canvas);
        let field = egui::TextEdit::singleline(&mut t.text)
            .id(egui::Id::unique("blocks_field"))
            .font(FontId::proportional(FONT * view.zoom))
            .margin(Margin::symmetric(4, 0))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(width);
        let resp = ui.put(rect, field);
        if is_number {
            disable_ime_while_focused(ui, &resp);
        }
        if t.fresh {
            t.fresh = false;
            focus_field(ui.ctx(), &resp, t.text.chars().count(), true);
            return;
        }
        let (escape, outside) = ui.input(|i| {
            let at = i.pointer.interact_pos();
            (i.key_pressed(Key::Escape), i.pointer.any_pressed() && at.is_some_and(|p| !rect.contains(p)))
        });
        if escape {
            self.state.typing = None;
        } else if resp.lost_focus() || outside {
            self.typed();
        }
    }

    /// 送出打好的字；數字看不懂就還原。
    pub(super) fn typed(&mut self) {
        let Some(t) = self.state.typing.take() else { return };
        let mut ws = self.core.model.ws.clone();
        if ws.find(&t.at.block).is_some_and(|b| b.shape() == Some(Shape::Function)) {
            // 執行它的積木要一起改
            ws.rename_function(&t.at.block, &t.text);
            self.set(ws);
        } else if ws.find_mut(&t.at.block).is_some_and(|b| edit::set_typed(b, &t.at.field, &t.text)) {
            self.set(ws);
        }
    }

    // ---------- 選單 ----------

    pub(super) fn menu_ui(&mut self, ctx: &egui::Context) {
        let Some((at, rect, just)) = self.state.menu.clone() else { return };
        let (Some(f), Some(b)) = (self.field_def(&at), self.core.model.ws.find(&at.block)) else {
            self.state.menu = None;
            return;
        };
        let words = Words { i18n: self.core.i18n, look: &self.core.model.look, ws: &self.core.model.ws };
        let options = words.options(b, f);
        let now = b.text(&f.name);
        let mut chosen = None;
        let shown = Area::new(egui::Id::unique("blocks_menu"))
            .order(Order::Foreground)
            .fixed_pos(rect.left_bottom() + vec2(0.0, 3.0))
            .constrain(true)
            .show(ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(130.0);
                    if edit::wants_picker(&f.kind) && ui.button(self.tr("panel.blocks.pick")).clicked() {
                        chosen = Some(Chosen::Pick);
                    }
                    if f.kind == FieldKind::Variable && ui.button(self.tr("panel.blocks.var_add")).clicked() {
                        chosen = Some(Chosen::NewVariable);
                    }
                    if matches!(f.kind, FieldKind::Color(_)) {
                        chosen = self.color_ui(ui, now, just).map(Chosen::Value);
                    }
                    if options.is_empty() {
                        self.no_options(ui, f);
                    }
                    ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                        for (value, label) in &options {
                            if option_row(ui, f, value, label, value == now) {
                                chosen = Some(Chosen::Value(value.clone()));
                            }
                        }
                    });
                });
            });
        let outside = ctx.input(|i| {
            let p = i.pointer.interact_pos();
            i.pointer.any_click() && p.is_some_and(|p| !shown.response.rect.contains(p))
        });
        self.state.menu = if chosen.is_some() || !just && outside { None } else { Some((at.clone(), rect, false)) };
        match chosen {
            Some(Chosen::Value(v)) => self.choose(&at, &v),
            Some(Chosen::Pick) => self.state.picking = Some(at),
            Some(Chosen::NewVariable) => {
                let mut ws = self.core.model.ws.clone();
                let id = ws.add_variable(&self.new_variable_name());
                if let Some(b) = ws.find_mut(&at.block) {
                    b.set_variable(&at.field, &id);
                }
                self.set(ws);
            }
            None => {}
        }
    }

    pub(crate) fn choose(&mut self, at: &FieldAt, value: &str) {
        let mut ws = self.core.model.ws.clone();
        if let Some(b) = ws.find_mut(&at.block) {
            edit::set_choice(b, &at.field, value, &self.core.model.look);
        }
        if edit::reshapes(ws.find(&at.block), &at.field) {
            ws.fit_inputs(&at.block);
        }
        self.set(ws);
    }

    /// 挑一個常用顏色，或自己填色碼。
    fn color_ui(&self, ui: &mut Ui, now: &str, just: bool) -> Option<String> {
        ui.set_max_width(200.0);
        let picked = palette_swatches(ui, now);
        let id = egui::Id::unique("blocks_color");
        let mut text = ui.data(|d| d.get_temp::<String>(id)).filter(|_| !just).unwrap_or_else(|| now.to_owned());
        let typed = ui.horizontal(|ui| {
            ui.label(RichText::new(self.tr("panel.inspector.hex")).color(LIGHT_CAD.muted).size(12.0));
            let resp = ui.add_sized([80.0, 22.0], egui::TextEdit::singleline(&mut text));
            disable_ime_while_focused(ui, &resp);
            resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
        });
        let out = picked.or_else(|| normalize_hex(&text).filter(|_| typed.inner));
        ui.data_mut(|d| d.insert_temp(id, text));
        out
    }

    fn no_options(&self, ui: &mut Ui, f: &FieldDef) {
        let key = match f.kind {
            FieldKind::Node => "panel.blocks.no_nodes",
            FieldKind::Path => "panel.blocks.no_paths",
            FieldKind::Clip => "panel.blocks.no_clips",
            FieldKind::Shot => "panel.blocks.no_shots",
            FieldKind::Zone => "panel.blocks.no_zones",
            FieldKind::Entry => "panel.blocks.no_entries",
            FieldKind::Object | FieldKind::Target => "panel.blocks.no_objects",
            _ => return,
        };
        ui.set_max_width(220.0);
        ui.label(RichText::new(self.tr(key)).color(LIGHT_CAD.muted).size(12.0));
    }
}

fn option_row(ui: &mut Ui, f: &FieldDef, value: &str, label: &str, on: bool) -> bool {
    ui.horizontal(|ui| {
        if f.name == "COLOR"
            && let Ok(c) = Color32::from_hex(value)
        {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            ui.painter().rect(r, 2.0, c, egui::Stroke::new(1.0, LIGHT_CAD.muted), egui::StrokeKind::Inside);
        }
        ui.selectable_label(on, label).clicked()
    })
    .inner
}
