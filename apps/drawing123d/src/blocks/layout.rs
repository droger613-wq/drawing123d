//! 積木排版：算出每塊的外形、文字與欄位的位置，以及可以放下的地方。
//! 座標是縮放前的畫布座標，和 Blockly 的 `x`、`y` 相同。

use super::text::{Token, Words};
use eframe::egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};
use logic_ast::{Block, Category, FieldKind, InputKind, Place, Shape, Workspace, position};

pub(crate) const FONT: f32 = 13.0;
const ROW: f32 = 32.0;
const FIELD: f32 = 21.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
/// 裡面放積木的左邊條寬。
const INDENT: f32 = 14.0;
const MOUTH: f32 = 26.0;
const FOOT: f32 = 10.0;
/// 上下兩塊之間的縫。
const SEAM: f32 = 2.0;
const MIN_W: f32 = 70.0;
/// 欄位太長時截斷，完整名稱在選單裡看得到。
const MAX_CHARS: usize = 18;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    Input,
    Menu,
    Swatch(Color32),
}

pub(crate) enum ItemKind {
    Word(String),
    Field { name: String, text: String, look: Look },
    /// 還沒接積木的輸入。
    Slot(InputKind),
}

pub(crate) struct Item {
    pub(crate) rect: Rect,
    pub(crate) kind: ItemKind,
}

/// 一塊畫出來的積木。
pub(crate) struct Node {
    pub(crate) id: String,
    pub(crate) category: Category,
    pub(crate) shape: Shape,
    /// 預設值：不能單獨拿起來。
    pub(crate) shadow: bool,
    /// 只有一個欄位的數字、文字或顏色，整塊就是輸入框。
    pub(crate) literal: bool,
    pub(crate) disabled: bool,
    pub(crate) pieces: Vec<Rect>,
    pub(crate) items: Vec<Item>,
}

/// 可以放下積木的地方。
#[derive(Clone)]
pub(crate) struct Drop {
    pub(crate) place: Place,
    pub(crate) want: InputKind,
    /// 敘述是插入線（高度 0），數值是整格。
    pub(crate) rect: Rect,
}

#[derive(Default)]
pub(crate) struct Layout {
    pub(crate) nodes: Vec<Node>,
    pub(crate) drops: Vec<Drop>,
}

impl Layout {
    pub(crate) fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// 最上層被點到的積木與欄位名稱。
    pub(crate) fn hit(&self, p: Pos2) -> Option<(&Node, Option<&str>)> {
        let node = self.nodes.iter().rev().find(|n| n.pieces.iter().any(|r| r.contains(p)))?;
        let field = node.items.iter().filter(|i| i.rect.contains(p)).find_map(|i| match &i.kind {
            ItemKind::Field { name, .. } => Some(name.as_str()),
            _ => None,
        });
        Some((node, field))
    }

    pub(crate) fn field_rect(&self, id: &str, field: &str) -> Option<Rect> {
        let found = |i: &&Item| matches!(&i.kind, ItemKind::Field { name, .. } if name == field);
        self.node(id)?.items.iter().find(found).map(|i| i.rect)
    }

    pub(crate) fn bounds(&self) -> Rect {
        self.nodes.iter().flat_map(|n| &n.pieces).fold(Rect::NOTHING, |a, r| a.union(*r))
    }

    fn shift(&mut self, by: Vec2) {
        for n in &mut self.nodes {
            n.pieces.iter_mut().for_each(|r| *r = r.translate(by));
            n.items.iter_mut().for_each(|i| i.rect = i.rect.translate(by));
        }
        self.drops.iter_mut().for_each(|d| d.rect = d.rect.translate(by));
    }

    fn append(&mut self, mut other: Self, by: Vec2) {
        other.shift(by);
        self.nodes.append(&mut other.nodes);
        self.drops.append(&mut other.drops);
    }
}

pub(crate) struct Maker<'a> {
    pub(crate) words: Words<'a>,
    /// 文字在 [`FONT`] 大小下的寬度。
    pub(crate) width: &'a dyn Fn(&str) -> f32,
}

/// 排在同一列的東西。
enum Cell {
    Item(ItemKind),
    /// 輸入名稱、接受的種類、接著的積木。
    Value(String, InputKind, Layout),
}

struct Row {
    cells: Vec<(Vec2, Cell)>,
}

impl Maker<'_> {
    pub(crate) fn workspace(&self, ws: &Workspace) -> Layout {
        let mut out = Layout::default();
        for s in &ws.stacks {
            let at = position(s.first()).unwrap_or_default();
            let at = vec2(at.0 as f32, at.1 as f32);
            let (made, _) = self.stack(s);
            if let Some(b) = s.first().filter(|b| b.shape() == Some(Shape::Statement)) {
                let rect = Rect::from_min_size(at.to_pos2(), vec2(MIN_W, 0.0));
                out.drops.push(Drop { place: Place::Before(b.id.clone()), want: InputKind::Statement, rect });
            }
            out.append(made, at);
        }
        out
    }

    /// 由上到下的一串，回傳排版與大小。
    pub(crate) fn stack(&self, stack: &[Block]) -> (Layout, Vec2) {
        let mut out = Layout::default();
        let mut size = Vec2::ZERO;
        for b in stack {
            if size.y > 0.0 {
                size.y += SEAM;
            }
            let (made, own) = self.block(b, false);
            out.append(made, vec2(0.0, size.y));
            size = vec2(size.x.max(own.x), size.y + own.y);
            if !matches!(b.shape(), Some(Shape::Value(_))) && !b.is_last() {
                let rect = Rect::from_min_size(pos2(0.0, size.y), vec2(MIN_W, 0.0));
                out.drops.push(Drop { place: Place::After(b.id.clone()), want: InputKind::Statement, rect });
            }
        }
        (out, size)
    }

    fn block(&self, b: &Block, shadow: bool) -> (Layout, Vec2) {
        let shape = b.shape().unwrap_or(Shape::Statement);
        let is_value = matches!(shape, Shape::Value(_));
        let mut kids = Layout::default();
        let mut node = Node {
            id: b.id.clone(),
            category: b.def().map_or(Category::Hidden, |d| d.category),
            shape,
            shadow,
            literal: matches!(b.kind.as_str(), "math_number" | "text" | "colour_picker"),
            disabled: b.disabled(),
            pieces: Vec::new(),
            items: Vec::new(),
        };
        if node.literal
            && let Some(Token::Field(f)) = self.words.tokens(b).into_iter().next()
        {
            let (size, kind) = self.field(b, f);
            let size = vec2(size.x.max(30.0), FIELD);
            let rect = Rect::from_min_size(Pos2::ZERO, size);
            node.items.push(Item { rect, kind });
            node.pieces.push(rect);
            return (Layout { nodes: vec![node], drops: Vec::new() }, size);
        }
        let (mut y, mut width) = (0.0_f32, if is_value { 24.0 } else { MIN_W });
        let mut rows: Vec<(f32, f32)> = Vec::new();
        let mut row = Row { cells: Vec::new() };
        let mut open = false;
        for t in self.words.tokens(b) {
            let cell = match t {
                Token::Word(w) => (vec2((self.width)(&w), FIELD), Cell::Item(ItemKind::Word(w))),
                Token::Field(f) => {
                    let (size, kind) = self.field(b, f);
                    (size, Cell::Item(kind))
                }
                Token::Input(i) if i.kind != InputKind::Statement => self.value(b, i.name, i.kind),
                Token::Input(i) => {
                    let h = self.row(b, std::mem::replace(&mut row, Row { cells: Vec::new() }), y, is_value, &mut node, &mut kids, &mut width);
                    rows.push((y, h));
                    y += h;
                    let (inner, size) = self.stack(b.input(&i.name));
                    let place = Place::Input { block: b.id.clone(), name: i.name };
                    let rect = Rect::from_min_size(pos2(INDENT, y), vec2(MIN_W, 0.0));
                    kids.drops.push(Drop { place, want: InputKind::Statement, rect });
                    kids.append(inner, vec2(INDENT, y));
                    y += size.y.max(MOUTH) + SEAM;
                    open = true;
                    continue;
                }
            };
            open = false;
            row.cells.push(cell);
        }
        if open {
            rows.push((y, FOOT));
            y += FOOT;
        } else {
            let h = self.row(b, row, y, is_value, &mut node, &mut kids, &mut width);
            rows.push((y, h));
            y += h;
        }
        let left = pos2(0.0, 0.0);
        if rows.len() > 1 {
            node.pieces.push(Rect::from_min_size(left, vec2(INDENT, y)));
        }
        node.pieces.extend(rows.iter().map(|(y, h)| Rect::from_min_size(pos2(0.0, *y), vec2(width, *h))));
        let mut out = Layout { nodes: vec![node], drops: Vec::new() };
        out.append(kids, Vec2::ZERO);
        (out, vec2(width, y))
    }

    /// 排好一列，回傳列高。
    #[allow(clippy::too_many_arguments)]
    fn row(&self, b: &Block, row: Row, y: f32, is_value: bool, node: &mut Node, kids: &mut Layout, width: &mut f32) -> f32 {
        let tallest = row.cells.iter().map(|c| c.0.y).fold(0.0, f32::max);
        let h = if is_value { tallest + 6.0 } else { (tallest + 8.0).max(ROW) };
        let mut x = PAD;
        for (size, cell) in row.cells {
            let rect = Rect::from_min_size(pos2(x, y + (h - size.y) * 0.5), size);
            match cell {
                Cell::Item(kind) => node.items.push(Item { rect, kind }),
                Cell::Value(name, want, inner) => {
                    if inner.nodes.is_empty() {
                        node.items.push(Item { rect, kind: ItemKind::Slot(want) });
                    }
                    kids.append(inner, rect.min.to_vec2());
                    kids.drops.push(Drop { place: Place::Input { block: b.id.clone(), name }, want, rect });
                }
            }
            x += size.x + GAP;
        }
        *width = width.max(x - GAP + PAD);
        h
    }

    fn value(&self, b: &Block, name: String, want: InputKind) -> (Vec2, Cell) {
        let own = b.inputs.iter().any(|(n, i)| *n == name && !i.block.is_empty());
        match b.input(&name).first() {
            Some(x) => {
                let (inner, size) = self.block(x, !own);
                (size, Cell::Value(name, want, inner))
            }
            None => (vec2(44.0, FIELD), Cell::Value(name, want, Layout::default())),
        }
    }

    fn field(&self, b: &Block, f: &logic_ast::FieldDef) -> (Vec2, ItemKind) {
        let mut text = self.words.field(b, f);
        if matches!(f.kind, FieldKind::Color(_))
            && let Ok(c) = Color32::from_hex(&text)
        {
            return (vec2(40.0, FIELD), ItemKind::Field { name: f.name.clone(), text, look: Look::Swatch(c) });
        }
        if text.chars().count() > MAX_CHARS {
            text = text.chars().take(MAX_CHARS - 1).chain(['…']).collect();
        }
        let look = match &f.kind {
            FieldKind::Text | FieldKind::Number { .. } => Look::Input,
            _ if f.name == "COLOR" => Color32::from_hex(b.text(&f.name)).map_or(Look::Menu, Look::Swatch),
            _ => Look::Menu,
        };
        let extra = match look {
            Look::Input => 0.0,
            Look::Menu => 14.0,
            Look::Swatch(_) => 32.0,
        };
        let w = (self.width)(&text).max(12.0) + 14.0 + extra;
        (vec2(w, FIELD), ItemKind::Field { name: f.name.clone(), text, look })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::text::Lookup;
    use i18n::I18n;

    const ALL: &str = include_str!("../../../../crates/logic-ast/tests/samples/all.json");
    const MORE: &str = include_str!("../../../../crates/logic-ast/tests/samples/more.json");
    const COLORS: &str = include_str!("../../../../crates/logic-ast/tests/samples/colors.json");
    const DOOR: &str = include_str!("../../../../crates/logic-ast/tests/samples/door.json");

    fn lay(text: &str) -> Layout {
        let ws = Workspace::from_json(text).unwrap();
        let look = Lookup::new(&doc::Doc::default(), &Default::default(), "");
        let i18n = I18n::new("zh-TW");
        let width = |t: &str| t.chars().count() as f32 * 12.0;
        Maker { words: Words { i18n: &i18n, look: &look, ws: &ws }, width: &width }.workspace(&ws)
    }

    #[test]
    fn every_block_is_drawn_and_can_be_clicked() {
        for text in [ALL, DOOR, MORE, COLORS] {
            let ws = Workspace::from_json(text).unwrap();
            let l = lay(text);
            assert_eq!(l.nodes.len(), ws.blocks().len());
            // 範例裡的幾串可能疊在一起，一串一串看
            for s in &ws.stacks {
                let one = Workspace { stacks: vec![s.clone()], variables: ws.variables.clone(), ..Workspace::default() };
                let l = lay(&one.to_json());
                for n in &l.nodes {
                    let p = n.pieces.last().unwrap().left_center() + vec2(2.0, 0.0);
                    assert_eq!(l.hit(p).unwrap().0.id, n.id);
                }
            }
        }
    }

    #[test]
    fn stacks_do_not_overlap_and_the_mouth_wraps_its_blocks() {
        let l = lay(DOOR);
        let top = |id: &str| l.node(id).unwrap().pieces.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
        for (a, b) in [("a1", "a2"), ("a2", "a3"), ("a3", "a4"), ("a5", "a6")] {
            assert!((top(b).top() - top(a).bottom() - SEAM).abs() < 0.01, "{a} {b}");
        }
        assert!(top("a4").contains_rect(Rect::from_min_max(top("a5").min, top("a5").left_bottom())));
        assert!(top("a4").bottom() > top("a7").bottom());
        // 判斷裡的插入線與外面接著的分得開
        let at = |want: &Place| l.drops.iter().find(|d| d.place == *want).unwrap().rect;
        let inside = at(&Place::Input { block: "a4".into(), name: "ELSE".into() });
        let after = at(&Place::After("a4".into()));
        assert!(inside.left() - after.left() > 10.0 && after.top() > inside.top());
    }

    #[test]
    fn unknown_blocks_still_show() {
        let l = lay(include_str!("../../../../crates/logic-ast/tests/samples/foreign.json"));
        assert!(l.node("a2").is_some() && l.node("a4").is_some());
    }
}
