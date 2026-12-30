//! 左邊的積木清單：分類、拖出來，或點一下加到選取的積木下面。

use super::paint::{self, View};
use super::{BlocksCtx, Drag, edit};
use eframe::egui::{self, Button, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, vec2};
use logic_ast::{Block, Category, Stack, Workspace, catalog, is_call};
use ui_kit::LIGHT_CAD;

const TABS: [(Category, &str); 13] = [
    (Category::Event, "panel.blocks.cat_event"),
    (Category::Action, "panel.blocks.cat_action"),
    (Category::Time, "panel.blocks.cat_time"),
    (Category::Logic, "panel.blocks.cat_logic"),
    (Category::Value, "panel.blocks.cat_value"),
    (Category::Text, "panel.blocks.cat_text"),
    (Category::List, "panel.blocks.cat_list"),
    (Category::Color, "panel.blocks.cat_color"),
    (Category::Physics, "panel.blocks.cat_physics"),
    (Category::Camera, "panel.blocks.cat_camera"),
    (Category::Sound, "panel.blocks.cat_sound"),
    (Category::Scene, "panel.blocks.cat_scene"),
    (Category::Function, "panel.blocks.cat_function"),
];
const SCALE: f32 = 0.92;

impl BlocksCtx<'_> {
    pub(super) fn palette_ui(&mut self, ui: &mut Ui, rect: Rect) {
        self.state.palette = rect;
        ui.painter().rect_filled(rect, 0.0, LIGHT_CAD.panel_bg);
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink(6.0)), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 3.0);
                // 手機上清單窄，一行要排得下七個，分類才只佔兩行
                ui.spacing_mut().button_padding.x = 1.0;
                for (c, key) in TABS {
                    let on = self.state.category == c;
                    let text = RichText::new(self.tr(key)).size(12.5).color(if on { egui::Color32::WHITE } else { paint::color(c) });
                    let fill = if on { paint::color(c) } else { paint::color(c).gamma_multiply(0.12) };
                    if ui.add(Button::new(text).fill(fill).min_size(vec2(0.0, 24.0))).clicked() {
                        self.state.category = c;
                    }
                }
            });
            ui.add_space(4.0);
            ScrollArea::vertical()
                .id_salt(("blocks_palette", self.state.category as u8))
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let shown = self.state.category;
                    for d in catalog().iter().filter(|d| d.category == shown && d.listed && !is_call(&d.kind)) {
                        self.palette_kind(ui, &d.name);
                    }
                    if shown == Category::Function {
                        self.function_items(ui);
                    }
                });
        });
    }

    fn hints(&self) -> edit::Hints<'_> {
        edit::Hints {
            look: &self.core.model.look,
            target: self.core.target.as_deref(),
            variable: self.core.i18n.t("panel.blocks.var_name"),
            function: self.core.i18n.t("panel.blocks.function_name"),
        }
    }

    /// 清單每幀都畫，只帶變數，不複製整份積木；真的要用時才編號。
    pub(super) fn only_variables(&self) -> Workspace {
        Workspace { variables: self.core.model.ws.variables.clone(), ..Workspace::default() }
    }

    fn palette_kind(&mut self, ui: &mut Ui, kind: &str) {
        let mut ws = self.only_variables();
        let Some(b) = edit::make(&mut ws, kind, &self.hints()) else { return };
        let name = self.tr(&format!("panel.blocks.name.{}", kind.to_lowercase()));
        self.palette_item(ui, ws, b, &name);
    }

    pub(super) fn palette_item(&mut self, ui: &mut Ui, ws: Workspace, b: Block, name: &str) {
        let help = self.tr(&format!("panel.blocks.help.{}", b.label()));
        let ctx = ui.ctx().clone();
        let stack = vec![b];
        let (made, size) = self.lay(&ctx, &ws, |m| m.stack(&stack));
        let (rect, resp) = ui.allocate_exact_size(size * SCALE, Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, self.usable(), name));
        let view = View { origin: rect.min, zoom: SCALE };
        paint::draw(ui.painter(), &made, view, &|_| None);
        if !self.usable() {
            return;
        }
        let resp = resp.on_hover_text(help);
        if resp.clicked() {
            let (ws, stack) = self.numbered(ws, stack);
            self.add_new(&ctx, ws, stack);
        } else if resp.dragged() && self.state.drag.is_none() {
            let (from, now, touch) = ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.any_touches()));
            let (Some(from), Some(now)) = (from, now) else { return };
            let moved = now - from;
            // 手機上下滑是捲動清單，往旁邊拉才是拿積木
            if touch && !(moved.x > 12.0 && moved.x > moved.y.abs()) {
                ui.scroll_with_delta(vec2(0.0, resp.drag_delta().y));
                return;
            }
            let grab = ((from - rect.min) / SCALE).clamp(egui::Vec2::ZERO, size);
            let (base, stack) = self.numbered(ws, stack);
            self.state.drag = Some(Drag { stack, base, grab, is_new: true });
        }
    }

    pub(super) fn usable(&self) -> bool {
        self.core.blocked.is_none() && !self.core.model.broken
    }

    /// 清單上的一塊換成可以放進文件的：目前的積木加上它需要的變數，編號不重複。
    fn numbered(&self, shown: Workspace, mut stack: Stack) -> (Workspace, Stack) {
        let mut ws = self.core.model.ws.clone();
        ws.variables = shown.variables;
        ws.renumber(&mut stack);
        (ws, stack)
    }

    fn add_new(&mut self, ctx: &egui::Context, mut ws: Workspace, stack: Stack) {
        let Some(first) = stack.first() else { return };
        let id = first.id.clone();
        let at = edit::tap_place(&ws, self.state.selected.as_deref(), first, self.free_spot(ctx));
        if ws.place(stack, &at).is_ok() {
            self.state.reveal = Some(id.clone());
            self.state.selected = Some(id);
            self.set(ws);
        }
    }

    /// 全部積木下面的空白處。
    pub(super) fn free_spot(&self, ctx: &egui::Context) -> (f64, f64) {
        let ws = &self.core.model.ws;
        let all = self.lay(ctx, ws, |m| m.workspace(ws)).bounds();
        if all.is_positive() { (all.left().into(), (all.bottom() + 24.0).into()) } else { (0.0, 0.0) }
    }
}
