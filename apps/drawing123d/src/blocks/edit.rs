//! 編輯器的操作：加一塊、填欄位、預先選好物件。只改積木資料，不碰畫面。

use super::text::Lookup;
use logic_ast::{Block, FieldKind, Place, Shape, Workspace, fits, inputs_of, is_call};

/// 加一塊新積木時已經知道的事。
pub(super) struct Hints<'a> {
    pub(super) look: &'a Lookup,
    /// 3D 畫面選取的物件。
    pub(super) target: Option<&'a str>,
    /// 新變數的名稱。
    pub(super) variable: &'a str,
    /// 新函式的名稱；重複時放下後會加上數字。
    pub(super) function: &'a str,
}

/// 新積木：物件、節點、段落先填好選取的或唯一的那個。
pub(super) fn make(ws: &mut Workspace, kind: &str, hints: &Hints) -> Option<Block> {
    let mut b = Block::create(kind, &mut ws.fresh_ids())?;
    for f in &b.def()?.fields {
        match &f.kind {
            // 「碰到」的另一個物件要自己選，不會是同一個
            FieldKind::Object | FieldKind::Target => {
                if let Some(t) = hints.target.filter(|_| f.name != "OTHER") {
                    b.set_text(&f.name, t);
                }
            }
            FieldKind::Node | FieldKind::Path => {
                let usable = |n: &&super::text::NodeInfo| {
                    if f.kind == FieldKind::Path { n.path } else { !n.axes.is_empty() }
                };
                let list: Vec<_> = hints.look.nodes.iter().filter(usable).collect();
                let mine = list.iter().find(|n| Some(doc::logic_object(&n.target).as_str()) == hints.target);
                if let Some(n) = mine.or(if list.len() == 1 { list.first() } else { None }) {
                    set_choice(&mut b, &f.name, &n.id, hints.look);
                }
            }
            FieldKind::Clip => {
                if let [(id, _)] = hints.look.clips() {
                    b.set_text(&f.name, id);
                }
            }
            FieldKind::Shot => {
                if let Some((id, _)) = hints.look.shots().first() {
                    b.set_text(&f.name, id);
                }
            }
            FieldKind::Zone => {
                if let [(id, _)] = hints.look.zones() {
                    b.set_text(&f.name, id);
                }
            }
            FieldKind::Entry => {
                if let [(id, _)] = hints.look.entries() {
                    b.set_text(&f.name, id);
                }
            }
            FieldKind::Variable => {
                let id = match ws.variables.first() {
                    Some(v) => v.id.clone(),
                    None => ws.add_variable(hints.variable),
                };
                b.set_variable(&f.name, &id);
            }
            FieldKind::Text if b.shape() == Some(Shape::Function) => b.set_text(&f.name, hints.function),
            _ => {}
        }
    }
    Some(b)
}

/// 填選單欄位。換節點時，方向不能用就改成第一個能用的。
pub(super) fn set_choice(b: &mut Block, field: &str, value: &str, look: &Lookup) {
    let Some(f) = b.def().and_then(|d| d.fields.iter().find(|f| f.name == field)) else { return };
    if f.kind == FieldKind::Variable {
        b.set_variable(field, value);
        return;
    }
    b.set_text(field, value);
    if field == "NODE"
        && b.fields.contains_key("AXIS")
        && let Some(n) = look.node(value)
        && !n.axes.contains(&b.text("AXIS"))
        && let Some(axis) = n.axes.first()
    {
        b.set_text("AXIS", axis);
    }
}

/// 換了這個選項，積木的格子會增減，或檔案裡要另外記下。
pub(super) fn reshapes(b: Option<&Block>, field: &str) -> bool {
    matches!(field, "PROPERTY" | "WHERE" | "WHERE1" | "WHERE2") || b.is_some_and(|b| b.kind == "math_on_list")
}

/// 填打字的欄位；數字看不懂或超出範圍時回 false。
pub(super) fn set_typed(b: &mut Block, field: &str, text: &str) -> bool {
    match b.def().and_then(|d| d.fields.iter().find(|f| f.name == field)).map(|f| &f.kind) {
        Some(FieldKind::Number { min, .. }) => {
            let text = ui_kit::normalize_ime_digits(text);
            match text.trim().parse::<f64>() {
                Ok(v) if v.is_finite() => b.set_number(field, v.max(min.unwrap_or(f64::MIN))),
                _ => return false,
            }
        }
        _ => b.set_text(field, text),
    }
    true
}

/// 點一下清單時放哪裡：選取積木裡的空位，再來是它下面，都不行就放空白處。
pub(super) fn tap_place(ws: &Workspace, selected: Option<&str>, new: &Block, free: (f64, f64)) -> Place {
    let nowhere = Place::Free { x: free.0, y: free.1 };
    let Some(shape) = new.shape().filter(|s| !matches!(s, Shape::Event | Shape::Function)) else { return nowhere };
    // 剛做好的函式還選著，點「執行它」不是要放進它自己裡面
    let own = |id: &&str| is_call(&new.kind) && ws.is_inside(id, new.call_name());
    let mut at = selected.filter(|id| !own(id)).and_then(|id| ws.find(id));
    while let Some(b) = at {
        let inputs = b.def().map(|d| inputs_of(b, d)).unwrap_or_default();
        let empty = |name: &str| b.inputs.iter().all(|(n, i)| n != name || i.block.is_empty());
        // 清單先找明確要清單的空格，才不會變成另一個清單的一項
        let exact = inputs.iter().find(|i| shape == Shape::Value(i.kind) && empty(&i.name));
        if let Some(i) = exact.or(inputs.iter().find(|i| fits(shape, i.kind) && empty(&i.name))) {
            return Place::Input { block: b.id.clone(), name: i.name.clone() };
        }
        if shape == Shape::Statement && !matches!(b.shape(), Some(Shape::Value(_))) && !b.is_last() {
            return Place::After(b.id.clone());
        }
        // 選到的是數值，或下面不能再接：看外面那塊
        at = if shape == Shape::Statement { ws.parent(&b.id) } else { None };
    }
    nowhere
}

/// 複製到剪貼簿的內容：一串積木與它用到的變數。
pub(super) fn clip(ws: &Workspace, id: &str) -> Option<Workspace> {
    let stack = ws.copy(id, true);
    if stack.is_empty() {
        return None;
    }
    let mut out = Workspace { stacks: vec![stack], ..Workspace::default() };
    out.variables = ws.variables.iter().filter(|v| out.variable_uses(&v.id) > 0).cloned().collect();
    Some(out)
}

/// 貼上：編號換新，缺少的變數一起加入。回傳第一塊的編號。
pub(super) fn paste(ws: &mut Workspace, from: &Workspace, selected: Option<&str>, free: (f64, f64)) -> Option<String> {
    let mut from = Workspace { stacks: vec![from.stacks.first()?.clone()], ..from.clone() };
    ws.adopt(&mut from);
    let stack = from.stacks.pop()?;
    let first = stack.first()?;
    let id = first.id.clone();
    // 貼在選取的那塊下面，不塞進裡面
    let below = selected.filter(|_| first.shape() == Some(Shape::Statement)).and_then(|id| ws.find(id));
    let place = match below {
        Some(b) if !matches!(b.shape(), Some(Shape::Value(_))) && !b.is_last() => Place::After(b.id.clone()),
        _ => Place::Free { x: free.0, y: free.1 },
    };
    for v in from.variables {
        if ws.variables.iter().all(|x| x.id != v.id) {
            ws.variables.push(v);
        }
    }
    ws.place(stack, &place).ok()?;
    Some(id)
}

/// 這塊用到選取的物件嗎（物件本身，或它身上的節點）。
pub(super) fn uses(b: &Block, target: &str, look: &Lookup) -> bool {
    let fields = b.def().map(|d| d.fields.as_slice()).unwrap_or_default();
    fields.iter().any(|f| match f.kind {
        FieldKind::Object | FieldKind::Target => b.text(&f.name) == target,
        FieldKind::Node | FieldKind::Path => {
            look.node(b.text(&f.name)).is_some_and(|n| doc::logic_object(&n.target) == target)
        }
        _ => false,
    })
}

/// 不能單獨拿起來的預設值，改成選它外面那塊。
pub(super) fn owner(ws: &Workspace, id: &str) -> String {
    match ws.parent(id) {
        Some(p) if p.inputs.iter().any(|(_, i)| i.shadow.iter().any(|b| b.id == id)) => p.id.clone(),
        _ => id.to_owned(),
    }
}

pub(super) fn wants_picker(kind: &FieldKind) -> bool {
    matches!(kind, FieldKind::Object | FieldKind::Target | FieldKind::Node | FieldKind::Path)
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
