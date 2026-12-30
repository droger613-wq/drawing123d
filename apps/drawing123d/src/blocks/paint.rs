//! 把排好的積木畫出來。

use super::layout::{FONT, ItemKind, Layout, Look, Node};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape as Mark, Stroke, StrokeKind, Vec2, pos2, vec2};
use logic_ast::{Category, InputKind, Shape};
use ui_kit::LIGHT_CAD;

/// 畫布座標與螢幕座標的轉換。
#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) origin: Pos2,
    pub(super) zoom: f32,
}

impl View {
    pub(super) fn to_screen(self, p: Pos2) -> Pos2 {
        self.origin + p.to_vec2() * self.zoom
    }

    pub(super) fn to_canvas(self, p: Pos2) -> Pos2 {
        ((p - self.origin) / self.zoom).to_pos2()
    }

    pub(super) fn rect(self, r: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(r.min), self.to_screen(r.max))
    }
}

pub(super) fn color(c: Category) -> Color32 {
    match c {
        Category::Event => Color32::from_rgb(158, 110, 18),
        Category::Action => Color32::from_rgb(54, 104, 178),
        Category::Time => Color32::from_rgb(112, 78, 180),
        Category::Logic => Color32::from_rgb(176, 82, 42),
        Category::Value => Color32::from_rgb(172, 54, 116),
        Category::Text => Color32::from_rgb(128, 96, 20),
        Category::List => Color32::from_rgb(86, 112, 34),
        Category::Color => Color32::from_rgb(178, 44, 60),
        Category::Physics => Color32::from_rgb(28, 120, 98),
        Category::Camera => Color32::from_rgb(72, 80, 150),
        Category::Sound => Color32::from_rgb(20, 116, 120),
        Category::Scene => Color32::from_rgb(150, 60, 140),
        Category::Function => Color32::from_rgb(14, 110, 138),
        Category::Hidden => Color32::from_rgb(107, 114, 128),
    }
}

/// 每塊的外框：選取、有問題、用到選取的物件。
pub(super) type Outline<'a> = &'a dyn Fn(&Node) -> Option<Stroke>;

pub(super) fn draw(p: &Painter, layout: &Layout, view: View, outline: Outline) {
    let clip = p.clip_rect();
    for n in &layout.nodes {
        let bounds = n.pieces.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
        if clip.intersects(view.rect(bounds).expand(4.0)) {
            node(p, n, view, outline(n));
        }
    }
}

fn node(p: &Painter, n: &Node, view: View, outline: Option<Stroke>) {
    let z = view.zoom;
    let fade = if n.disabled { 0.4 } else { 1.0 };
    let fill = color(n.category).gamma_multiply(fade);
    let round = match n.shape {
        Shape::Value(InputKind::Boolean) => 4.0,
        Shape::Value(_) => 10.0,
        _ => 5.0,
    } * z;
    let round = CornerRadius::same(round.min(60.0) as u8);
    if let Some(s) = outline {
        // 先畫在底下，多段的積木才不會在接縫露出框線
        for r in &n.pieces {
            p.rect_filled(view.rect(*r).expand(s.width), round, s.color);
        }
    }
    if n.literal {
        literal(p, n, view, round);
        return;
    }
    for r in &n.pieces {
        p.rect_filled(view.rect(*r), round, fill);
    }
    if matches!(n.shape, Shape::Event | Shape::Function)
        && let Some(first) = n.pieces.last()
    {
        // 事件上緣加一條亮邊，一眼看出是一串的開頭
        let r = view.rect(Rect::from_min_size(pos2(first.left(), first.top()), vec2(first.width(), 3.0)));
        p.rect_filled(r, round, Color32::from_white_alpha(110));
    }
    let font = FontId::proportional(FONT * z);
    let white = Color32::WHITE.gamma_multiply(if n.disabled { 0.75 } else { 1.0 });
    for i in &n.items {
        let r = view.rect(i.rect);
        match &i.kind {
            ItemKind::Word(w) => {
                p.text(r.left_center(), Align2::LEFT_CENTER, w, font.clone(), white);
            }
            ItemKind::Field { text, look, .. } => field(p, r, text, *look, z, &font),
            ItemKind::Slot(want) => {
                let round = if *want == InputKind::Boolean { 4.0 } else { 10.0 } * z;
                p.rect_filled(r, CornerRadius::same(round.min(60.0) as u8), Color32::from_black_alpha(70));
            }
        }
    }
}

fn literal(p: &Painter, n: &Node, view: View, round: CornerRadius) {
    for (r, i) in n.pieces.iter().zip(&n.items) {
        let r = view.rect(*r);
        p.rect(r, round, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(60)), StrokeKind::Inside);
        if let ItemKind::Field { look: Look::Swatch(c), .. } = &i.kind {
            p.rect_filled(r.shrink(3.0 * view.zoom), round, *c);
        } else if let ItemKind::Field { text, .. } = &i.kind {
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(FONT * view.zoom), LIGHT_CAD.text);
        }
    }
}

fn field(p: &Painter, r: Rect, text: &str, look: Look, z: f32, font: &FontId) {
    p.rect_filled(r, CornerRadius::same((5.0 * z).min(60.0) as u8), Color32::from_white_alpha(238));
    let mut x = r.left() + 7.0 * z;
    if let Look::Swatch(c) = look {
        let dot = Rect::from_center_size(pos2(x + 6.0 * z, r.center().y), Vec2::splat(12.0 * z));
        p.rect(dot, CornerRadius::same(2), c, Stroke::new(1.0, Color32::from_black_alpha(90)), StrokeKind::Inside);
        x += 18.0 * z;
    }
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, text, font.clone(), LIGHT_CAD.text);
    if look != Look::Input {
        let c = pos2(r.right() - 8.0 * z, r.center().y);
        let tri = vec![c + vec2(-4.0, -2.0) * z, c + vec2(4.0, -2.0) * z, c + vec2(0.0, 3.0) * z];
        p.add(Mark::convex_polygon(tri, LIGHT_CAD.muted, Stroke::NONE));
    }
}

/// 文字在 [`FONT`] 大小下的寬度。
pub(super) fn text_width(ctx: &egui::Context, text: &str) -> f32 {
    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(FONT), Color32::WHITE).size().x)
}

/// 放下的位置：敘述畫插入線，數值框出整格。
pub(super) fn drop_mark(p: &Painter, rect: Rect, statement: bool, view: View) {
    let r = view.rect(rect);
    if statement {
        let line = Rect::from_min_size(r.min - vec2(0.0, 2.5), vec2(r.width().max(60.0) * 2.0, 5.0));
        p.rect_filled(line, CornerRadius::same(2), LIGHT_CAD.accent);
    } else {
        p.rect_stroke(r.expand(3.0), CornerRadius::same(8), Stroke::new(3.0, LIGHT_CAD.accent), StrokeKind::Outside);
    }
}
