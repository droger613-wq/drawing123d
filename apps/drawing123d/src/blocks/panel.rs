//! 編輯器的外框：標題列、三個區塊的配置、鍵盤操作。

use super::{BlocksCtx, BlocksExit, edit};
use eframe::egui::{self, Button, Event, Key, Rect, RichText, Sense, Ui, pos2};
use logic_ast::{Shape, Workspace};
use ui_kit::LIGHT_CAD;

/// 比這窄就一次只放一邊（手機）。
const NARROW: f32 = 760.0;

impl BlocksCtx<'_> {
    pub(crate) fn panel_ui(&mut self, ui: &mut Ui) {
        let narrow = ui.available_width() < NARROW;
        if narrow && self.state.show_palette && self.state.show_side {
            self.state.show_side = false;
        }
        self.header_ui(ui, narrow);
        if narrow {
            ui.horizontal(|ui| self.play_buttons(ui));
        }
        if let Some(key) = self.core.blocked {
            ui.label(RichText::new(self.tr(key)).color(LIGHT_CAD.err_red).size(12.0));
        }
        let body = ui.available_rect_before_wrap();
        let (mut left, mut right) = (body.left(), body.right());
        self.state.palette = Rect::NOTHING;
        if self.state.show_palette {
            left += if narrow { 180.0 } else { 250.0 };
            self.palette_ui(ui, Rect::from_min_max(body.min, pos2(left - 4.0, body.bottom())));
        }
        if self.state.show_side {
            right -= if narrow { body.width() } else { 236.0 };
            let from = if narrow { body.left() } else { right + 4.0 };
            self.side_ui(ui, Rect::from_min_max(pos2(from, body.top()), body.max), narrow);
        }
        if right - left > 40.0 {
            self.canvas_ui(ui, Rect::from_min_max(pos2(left, body.top()), pos2(right, body.bottom())));
        } else {
            self.state.canvas = Rect::NOTHING;
        }
        ui.allocate_rect(body, Sense::hover());
        self.menu_ui(ui.ctx());
        self.incoming_ui(ui.ctx());
    }

    fn header_ui(&mut self, ui: &mut Ui, narrow: bool) {
        ui.horizontal(|ui| {
            if !narrow {
                ui.label(RichText::new(self.tr("panel.blocks.title")).strong().size(14.0));
                self.play_buttons(ui);
                ui.separator();
            }
            if ui.selectable_label(self.state.show_palette, self.tr("panel.blocks.show_list")).clicked() {
                self.state.show_palette ^= true;
                self.state.show_side &= !narrow;
            }
            if ui.selectable_label(self.state.show_side, self.tr("panel.blocks.show_side")).clicked() {
                self.state.show_side ^= true;
                self.state.show_palette &= !narrow;
            }
            let n = self.core.model.issues.len();
            if n > 0 {
                let text = self.core.i18n.t_args("panel.blocks.issues", &[("count", &n.to_string())]);
                let color = if self.core.model.issues.iter().all(|i| i.kind.is_warning()) {
                    egui::Color32::from_rgb(180, 83, 9)
                } else {
                    LIGHT_CAD.err_red
                };
                if ui.button(RichText::new(text).color(color)).clicked() {
                    self.state.show_side = true;
                    self.state.show_palette &= !narrow;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(self.tr("panel.blocks.close")).clicked() {
                    self.exits.push(BlocksExit::Close);
                }
                let mid = self.state.canvas.center();
                if ui.button(self.tr("panel.blocks.fit")).clicked() {
                    self.fit(&ui.ctx().clone());
                }
                if ui.button("+").on_hover_text(self.tr("panel.blocks.zoom_in")).clicked() {
                    self.zoom_by(1.2, mid);
                }
                if ui.button("-").on_hover_text(self.tr("panel.blocks.zoom_out")).clicked() {
                    self.zoom_by(1.0 / 1.2, mid);
                }
                if !narrow && self.core.lit.is_some() {
                    let hint = RichText::new(self.tr("panel.blocks.play_hint")).color(LIGHT_CAD.muted).size(12.0);
                    ui.add(egui::Label::new(hint).truncate());
                }
            });
        });
    }

    /// 試玩與匯出；還不能用時灰顯並說明原因。
    fn play_buttons(&mut self, ui: &mut Ui) {
        let model = self.core.model;
        let ready = model.ws.stacks.iter().filter_map(|s| s.first()).any(|b| b.shape() == Some(Shape::Event) && !b.disabled());
        let missing = match (model.broken, ready) {
            (true, _) => Some("panel.blocks.broken"),
            (false, false) => Some("panel.blocks.play_empty"),
            (false, true) => None,
        };
        if self.core.lit.is_some() || self.state.prep.is_some() {
            let stop = Button::new(RichText::new(self.tr("panel.blocks.stop")).strong());
            if ui.add(stop).on_hover_text(self.tr("panel.blocks.stop_tip")).clicked() {
                self.exits.push(BlocksExit::Stop);
            }
            if self.state.prep.is_some() {
                ui.label(RichText::new(self.tr("panel.blocks.preparing")).color(LIGHT_CAD.muted).size(12.0));
            }
        } else {
            let reason = self.core.blocked.or(missing);
            let play = Button::new(RichText::new(self.tr("panel.blocks.play")).strong());
            let r = ui.add_enabled(reason.is_none(), play).on_hover_text(self.tr("panel.blocks.play_tip"));
            if r.on_disabled_hover_text(self.tr(reason.unwrap_or("panel.blocks.play_tip"))).clicked() {
                self.exits.push(BlocksExit::Play);
            }
        }
        let export = ui
            .add_enabled(missing.is_none(), Button::new(self.tr("panel.blocks.export")))
            .on_hover_text(self.tr("panel.blocks.export_tip"))
            .on_disabled_hover_text(self.tr(missing.unwrap_or("panel.blocks.export_tip")));
        if export.clicked() {
            self.exits.push(BlocksExit::ExportHtml);
        }
        self.file_menu(ui);
    }

    /// 鍵盤操作；有處理就回 true，主程式的快捷鍵不再接手。
    pub(crate) fn keys(&mut self, ctx: &egui::Context) -> bool {
        if ctx.egui_wants_keyboard_input() || self.state.typing.is_some() {
            return false;
        }
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        if pressed(Key::Escape) {
            return self.escape();
        }
        if !self.state.active {
            return false;
        }
        if self.usable() && self.state.drag.is_none() {
            let id = self.state.selected.clone();
            if pressed(Key::Delete) || pressed(Key::Backspace) {
                self.delete_selected();
                return true;
            }
            let (copy, cut, paste) = ctx.input(|i| {
                let paste = i.events.iter().find_map(|e| match e {
                    Event::Paste(text) => Some(text.clone()),
                    _ => None,
                });
                (i.events.contains(&Event::Copy), i.events.contains(&Event::Cut), paste)
            });
            if copy || cut {
                if let Some(c) = id.and_then(|id| edit::clip(&self.core.model.ws, &id)) {
                    ctx.copy_text(c.to_json());
                    self.state.clipboard = Some(c);
                    if cut {
                        self.delete_selected();
                    }
                }
                return true;
            }
            if let Some(text) = paste {
                self.paste(ctx, &text);
                return true;
            }
            let duplicate = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::D);
            if ctx.input_mut(|i| i.consume_shortcut(&duplicate)) {
                self.duplicate_selected(ctx);
                return true;
            }
        }
        // 單鍵快捷鍵會開始建模工具；游標在編輯器時不讓它們作用，復原與存檔照常
        !ctx.input(|i| i.modifiers.command || i.modifiers.ctrl) && !pressed(Key::F1)
    }

    fn escape(&mut self) -> bool {
        let s = &mut *self.state;
        if s.incoming.take().is_some() || s.prep.take().is_some() || s.drag.take().is_some() || s.menu.take().is_some() || s.picking.take().is_some() {
            return true;
        }
        s.active && s.selected.take().is_some()
    }

    pub(super) fn delete_selected(&mut self) {
        let Some(id) = self.state.selected.take() else { return };
        let mut ws = self.core.model.ws.clone();
        ws.take(&id, true);
        self.set(ws);
    }

    pub(super) fn duplicate_selected(&mut self, ctx: &egui::Context) {
        let c = self.state.selected.as_ref().and_then(|id| edit::clip(&self.core.model.ws, id));
        if let Some(c) = c {
            self.insert(ctx, &c);
        }
    }

    fn paste(&mut self, ctx: &egui::Context, text: &str) {
        let read = Workspace::read_any(text).ok().filter(|w| !w.stacks.is_empty());
        if let Some(c) = read.or_else(|| self.state.clipboard.take()) {
            self.insert(ctx, &c);
            self.state.clipboard = Some(c);
        }
    }

    fn insert(&mut self, ctx: &egui::Context, from: &Workspace) {
        let mut ws = self.core.model.ws.clone();
        let free = self.free_spot(ctx);
        if let Some(id) = edit::paste(&mut ws, from, self.state.selected.as_deref(), free) {
            self.state.reveal = Some(id.clone());
            self.state.selected = Some(id);
            self.set(ws);
        }
    }

    pub(super) fn new_variable_name(&self) -> String {
        self.free_variable_name("panel.blocks.var_name")
    }

    pub(super) fn free_variable_name(&self, key: &str) -> String {
        let base = self.core.i18n.t(key);
        let used = |name: &str| self.core.model.ws.variables.iter().any(|v| v.name == name);
        if !used(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !used(n)).unwrap_or_default()
    }

    pub(super) fn section(&self, ui: &mut Ui, key: &str) {
        ui.add_space(6.0);
        ui.label(RichText::new(self.tr(key)).strong());
        ui.add_space(2.0);
    }
}
