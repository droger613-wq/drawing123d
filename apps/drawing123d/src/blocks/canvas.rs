//! 中間的積木區：平移縮放、點選、拖曳與放下。

use super::layout::{Layout, Maker};
use super::paint::{self, View};
use super::text::Words;
use super::{BlocksCtx, Drag, FieldAt, edit, snap};
use eframe::egui::{self, Align2, CornerRadius, FontId, LayerId, Order, PointerButton, Pos2, Rect, Sense, Stroke, Ui, Vec2, vec2};
use logic_ast::{Block, InputKind, Place, Shape, Stack, Workspace};
use std::collections::{HashMap, HashSet};
use ui_kit::LIGHT_CAD;

/// 靠近多少像素會吸過去。
const REACH: f32 = 24.0;
const ZOOM: std::ops::RangeInclusive<f32> = 0.5..=2.0;
const WARN: egui::Color32 = egui::Color32::from_rgb(217, 119, 6);
const RUNNING: egui::Color32 = egui::Color32::from_rgb(250, 204, 21);
const LINKED: egui::Color32 = egui::Color32::from_rgb(16, 160, 120);

impl BlocksCtx<'_> {
    pub(super) fn view(&self) -> View {
        View { origin: self.state.canvas.min + self.state.pan, zoom: self.state.zoom }
    }

    pub(super) fn lay<R>(&self, ctx: &egui::Context, ws: &Workspace, f: impl FnOnce(&Maker) -> R) -> R {
        let width = |t: &str| paint::text_width(ctx, t);
        f(&Maker { words: Words { i18n: self.core.i18n, look: &self.core.model.look, ws }, width: &width })
    }

    pub(super) fn canvas_ui(&mut self, ui: &mut Ui, rect: Rect) {
        self.state.canvas = rect;
        let ctx = ui.ctx().clone();
        let model = self.core.model;
        let resp = ui.interact(rect, ui.scope_id().with("blocks_canvas"), Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, CornerRadius::ZERO, egui::Color32::from_rgb(241, 245, 249));
        let layout = {
            let ws = self.state.drag.as_ref().map_or(&model.ws, |d| &d.base);
            self.lay(&ctx, ws, |m| m.workspace(ws))
        };
        // 剛從清單加入的這一格還沒有它，留到下一格再捲
        if let Some(id) = self.state.reveal.take_if(|id| layout.node(id).is_some()) {
            self.scroll_to(&layout, &id);
        }
        if self.core.blocked.is_none() && !model.broken {
            self.press(&ctx, &resp, &layout);
        }
        // 要在判斷按到哪塊之後才平移，否則按下的位置會對不上
        self.navigate(&ctx, &resp);
        self.draw_canvas(&p, &layout);
        if layout.nodes.is_empty() && self.state.drag.is_none() {
            self.empty_hint(&p, rect);
        }
        if self.state.drag.is_some() {
            self.drag_ui(&ctx, &layout);
        } else {
            self.typing_ui(ui, &layout);
        }
    }

    fn navigate(&mut self, ctx: &egui::Context, resp: &egui::Response) {
        if resp.dragged() && self.state.drag.is_none() {
            self.state.pan += resp.drag_delta();
        }
        let Some(at) = ctx.pointer_hover_pos().filter(|p| resp.contains_pointer() && self.state.canvas.contains(*p)) else {
            return;
        };
        let (zoom, scroll) = ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
        if (zoom - 1.0).abs() > 1e-4 {
            self.zoom_by(zoom, at);
        } else {
            self.state.pan += scroll;
        }
    }

    /// 以 `at` 為中心縮放。
    pub(super) fn zoom_by(&mut self, factor: f32, at: Pos2) {
        let keep = self.view().to_canvas(at);
        self.state.zoom = (self.state.zoom * factor).clamp(*ZOOM.start(), *ZOOM.end());
        self.state.pan += at - self.view().to_screen(keep);
    }

    /// 縮放到看得見全部積木。
    pub(super) fn fit(&mut self, ctx: &egui::Context) {
        let ws = &self.core.model.ws;
        let all = self.lay(ctx, ws, |m| m.workspace(ws)).bounds();
        let room = self.state.canvas.size() - Vec2::splat(32.0);
        if !all.is_positive() || room.min_elem() <= 0.0 {
            self.state.pan = Vec2::splat(16.0);
            self.state.zoom = 1.0;
            return;
        }
        self.state.zoom = (room / all.size()).min_elem().clamp(*ZOOM.start(), 1.0);
        self.state.pan = Vec2::splat(16.0) - all.min.to_vec2() * self.state.zoom;
    }

    fn scroll_to(&mut self, layout: &Layout, id: &str) {
        let Some(n) = layout.node(id) else { return };
        let r = self.view().rect(n.pieces.iter().fold(Rect::NOTHING, |a, r| a.union(*r)));
        let room = self.state.canvas.shrink(16.0);
        let shift = |lo: f32, hi: f32, a: f32, b: f32| {
            // 放不下時以左上角為準
            let up = (b - hi).min(0.0);
            if lo + up < a { a - lo } else { up }
        };
        self.state.pan += vec2(
            shift(r.left(), r.right(), room.left(), room.right()),
            shift(r.top(), r.bottom(), room.top(), room.bottom()),
        );
    }

    // ---------- 點與拖 ----------

    fn press(&mut self, ctx: &egui::Context, resp: &egui::Response, layout: &Layout) {
        let ws = &self.core.model.ws;
        let view = self.view();
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(from) = ctx.input(|i| i.pointer.press_origin())
            && let Some((n, _)) = layout.hit(view.to_canvas(from))
        {
            let id = edit::owner(ws, &n.id);
            let corner = layout.node(&id).map_or(from, |n| view.to_screen(n.pieces[0].min));
            let mut base = ws.clone();
            let stack = base.take(&id, ctx.input(|i| i.modifiers.alt));
            self.state.selected = Some(id);
            self.state.menu = None;
            self.state.drag = Some(Drag { stack, base, grab: (from - corner) / view.zoom, is_new: false });
            return;
        }
        if resp.clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let hit = layout.hit(view.to_canvas(at));
            self.state.selected = hit.map(|(n, _)| edit::owner(ws, &n.id));
            if let Some((n, Some(field))) = hit {
                let at = FieldAt { block: n.id.clone(), field: field.to_owned() };
                let rect = layout.field_rect(&at.block, field).map_or(Rect::NOTHING, |r| view.rect(r));
                self.open_field(at, rect);
            }
        }
    }

    /// 拖曳中：畫出拿著的積木、標出會接到哪裡；放開就送出。
    fn drag_ui(&mut self, ctx: &egui::Context, base: &Layout) {
        let Some(d) = &self.state.drag else { return };
        let (pointer, down, pinch) =
            ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.multi_touch().is_some()));
        let Some(pointer) = pointer.filter(|_| !pinch) else {
            self.state.drag = None;
            return;
        };
        let view = self.view();
        let held = View { origin: pointer - d.grab * view.zoom, zoom: view.zoom };
        let (made, size) = self.lay(ctx, &d.base, |m| m.stack(&d.stack));
        let over_canvas = self.state.canvas.contains(pointer);
        let over_bin = self.state.palette.contains(pointer);
        let shape = d.stack.first().and_then(Block::shape).unwrap_or(Shape::Statement);
        let at = view.to_canvas(held.origin);
        let target = over_canvas
            .then(|| snap::find(base, shape, size, at, view.to_canvas(pointer), REACH / view.zoom.max(0.7)))
            .flatten();
        if down {
            if let Some(t) = target {
                let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::unique("blocks_drop")));
                let p = p.with_clip_rect(self.state.canvas);
                paint::drop_mark(&p, t.rect, t.want == InputKind::Statement, view);
            }
            let p = ctx.layer_painter(LayerId::new(Order::Tooltip, egui::Id::unique("blocks_held")));
            paint::draw(&p, &made, held, &|_| None);
            if over_bin && !d.is_new {
                self.bin_mark(ctx);
            }
            self.edge_scroll(ctx, pointer);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            ctx.request_repaint();
            return;
        }
        let place = target.map(|t| t.place.clone()).unwrap_or(Place::Free { x: at.x.into(), y: at.y.into() });
        let Some(d) = self.state.drag.take() else { return };
        if over_canvas {
            self.drop_stack(d.base, d.stack, &place);
        } else if over_bin && !d.is_new {
            self.state.selected = None;
            self.set(d.base);
        }
    }

    fn drop_stack(&mut self, mut ws: Workspace, stack: Stack, place: &Place) {
        let first = stack.first().map(|b| b.id.clone());
        // 層數超過上限時放不下，積木留在原來的地方
        if ws.place(stack, place).is_ok() {
            self.state.selected = first;
            self.set(ws);
        }
    }

    /// 拖到邊緣時自動捲動。
    fn edge_scroll(&mut self, ctx: &egui::Context, at: Pos2) {
        let c = self.state.canvas;
        let speed = 420.0 * ctx.input(|i| i.stable_dt).min(0.05);
        let push = |v: f32, lo: f32, hi: f32| {
            if v < lo + 20.0 {
                speed
            } else if v > hi - 20.0 {
                -speed
            } else {
                0.0
            }
        };
        // 剛從左邊清單拉進來時不往左捲
        let left = self.state.drag.as_ref().is_some_and(|d| d.is_new);
        if c.contains(at) {
            let x = push(at.x, c.left(), c.right());
            self.state.pan += vec2(if left { x.min(0.0) } else { x }, push(at.y, c.top(), c.bottom()));
        }
    }

    fn bin_mark(&self, ctx: &egui::Context) {
        let r = self.state.palette;
        let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::unique("blocks_bin")));
        p.rect_filled(r, CornerRadius::ZERO, LIGHT_CAD.err_red.gamma_multiply(0.82));
        p.text(r.center(), Align2::CENTER_CENTER, self.tr("panel.blocks.drop_delete"), FontId::proportional(14.0), egui::Color32::WHITE);
    }

    // ---------- 畫 ----------

    fn draw_canvas(&self, p: &egui::Painter, layout: &Layout) {
        let model = self.core.model;
        let mut bad: HashMap<&str, bool> = HashMap::new();
        for i in &model.issues {
            *bad.entry(&i.block).or_default() |= !i.kind.is_warning();
        }
        let linked: HashSet<&str> = match &self.core.target {
            Some(t) => {
                let blocks = model.ws.blocks().into_iter();
                blocks.filter(|b| edit::uses(b, t, &model.look)).map(|b| b.id.as_str()).collect()
            }
            None => HashSet::new(),
        };
        let view = self.view();
        paint::draw(p, layout, view, &|n| {
            let id = n.id.as_str();
            if self.core.lit.as_ref().is_some_and(|l| l.contains(id)) {
                Some(Stroke::new(4.0, RUNNING))
            } else if self.state.selected.as_deref() == Some(id) {
                Some(Stroke::new(3.0, LIGHT_CAD.accent))
            } else if let Some(red) = bad.get(id) {
                Some(Stroke::new(2.0, if *red { LIGHT_CAD.err_red } else { WARN }))
            } else {
                linked.contains(id).then_some(Stroke::new(2.0, LINKED))
            }
        });
        for (id, red) in bad {
            let Some(first) = layout.node(id).and_then(|n| n.pieces.last().map(|_| n.pieces[0])) else { continue };
            let at = view.to_screen(first.min);
            p.circle_filled(at, 7.0, if red { LIGHT_CAD.err_red } else { WARN });
            p.text(at, Align2::CENTER_CENTER, "!", FontId::proportional(11.0), egui::Color32::WHITE);
        }
    }

    fn empty_hint(&self, p: &egui::Painter, rect: Rect) {
        let key = if self.core.model.broken { "panel.blocks.broken" } else { "panel.blocks.empty" };
        let font = FontId::proportional(13.0);
        let galley = p.layout(self.tr(key), font, LIGHT_CAD.muted, (rect.width() - 24.0).clamp(60.0, 320.0));
        p.galley(rect.center() - galley.size() * 0.5, galley, LIGHT_CAD.muted);
    }
}

#[cfg(test)]
impl BlocksCtx<'_> {
    /// 積木左上角在螢幕上的位置。
    pub(crate) fn corner_of(&self, ctx: &egui::Context, id: &str) -> Option<Pos2> {
        let ws = &self.core.model.ws;
        let layout = self.lay(ctx, ws, |m| m.workspace(ws));
        layout.node(id).map(|n| self.view().to_screen(n.pieces[0].min))
    }
}
