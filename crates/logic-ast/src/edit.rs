//! 編輯積木：拿起、放下、刪除、複製。只改資料，畫面怎麼排在 app。

use crate::catalog::{FieldKind, InputDef, InputKind, Shape, counted, def, default_items, inputs_of};
use crate::model::MAX_NEST;
use crate::{Block, Input, Stack, Variable, Workspace};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// 積木要放到哪裡。
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// 空白處，自成一串。
    Free { x: f64, y: f64 },
    /// 接在這塊上面；只用於一串的第一塊。
    Before(String),
    After(String),
    /// 放進輸入：數值取代原來的，敘述插在最前面。
    Input { block: String, name: String },
}

/// 積木能不能放進這種輸入。
pub fn fits(shape: Shape, want: InputKind) -> bool {
    match (shape, want) {
        (Shape::Statement, InputKind::Statement) => true,
        (Shape::Value(_), InputKind::Statement) | (Shape::Statement | Shape::Event | Shape::Function, _) => false,
        (Shape::Value(have), InputKind::TextOrList) => {
            matches!(have, InputKind::Text | InputKind::List | InputKind::Any)
        }
        (Shape::Value(have), want) => have == want || have == InputKind::Any || want == InputKind::Any,
    }
}

impl Block {
    /// 一塊新積木：選單選第一項，數值輸入帶可直接改的預設值。`id` 每次要給不同的編號。
    pub fn create(name: &str, id: &mut dyn FnMut() -> String) -> Option<Self> {
        let d = def(name)?;
        let kind = d.kind.as_str();
        let mut out = Self::new(kind, &id());
        for f in &d.fields {
            match &f.kind {
                FieldKind::Number { value, .. } => out.set_number(&f.name, *value),
                FieldKind::Choice(options) => out.set_text(&f.name, &options.first()?.1),
                FieldKind::Color(value) => out.set_text(&f.name, value),
                FieldKind::Variable => {}
                _ => out.set_text(&f.name, ""),
            }
        }
        if let Some(count) = default_items(kind) {
            out.set_item_count(count as usize);
        }
        if kind == "procedures_ifreturn" {
            // 放進函式時才知道要不要傳回值
            out.extra.insert("extraState".into(), "<mutation value=\"0\"></mutation>".into());
        }
        out.note_choices();
        out.fill_inputs(id);
        Some(out)
    }

    /// Blockly 另外記下目前的選項，開檔時先看這個決定積木的形狀；要和欄位一致。
    fn note_choices(&mut self) {
        let xml = |attrs: String| Some(Value::from(format!("<mutation {attrs}></mutation>")));
        let state = match self.kind.as_str() {
            "lists_getIndex" => (self.text("MODE") == "REMOVE").then(|| json!({ "isStatement": true })),
            "lists_split" => Some(json!({ "mode": self.text("MODE") })),
            "math_on_list" => xml(format!("op=\"{}\"", self.text("OP"))),
            "text_charAt" => xml(format!("at=\"{}\"", counted(self, "WHERE"))),
            "text_getSubstring" => {
                xml(format!("at1=\"{}\" at2=\"{}\"", counted(self, "WHERE1"), counted(self, "WHERE2")))
            }
            "text_prompt" | "text_prompt_ext" => xml(format!("type=\"{}\"", self.text("TYPE"))),
            _ => return,
        };
        self.extra.remove("extraState");
        if let Some(state) = state {
            self.extra.insert("extraState".into(), state);
        }
    }

    /// 沒接東西也沒有預設值的空格，補上預設值。
    pub(crate) fn fill_inputs(&mut self, id: &mut dyn FnMut() -> String) {
        for i in self.def().map(|d| inputs_of(self, d)).unwrap_or_default() {
            if self.inputs.iter().all(|(n, _)| *n != i.name)
                && let Some(shadow) = first_shadow(&self.kind, &i, id)
            {
                self.inputs.push((i.name, Input { shadow: vec![shadow], ..Input::default() }));
            }
        }
    }

    /// 這塊用的變數。
    pub(crate) fn variable(&self) -> Option<&str> {
        variable_field(self).map(|f| self.text(f))
    }

    pub(crate) fn swap_variable(&mut self, from: &str, to: &str) {
        if let Some(f) = variable_field(self).filter(|f| self.text(f) == from) {
            self.set_variable(f, to);
        }
    }

    pub fn shape(&self) -> Option<Shape> {
        self.def().map(|d| d.shape)
    }

    pub fn set_text(&mut self, field: &str, value: &str) {
        self.fields.insert(field.into(), Value::from(value));
    }

    pub fn set_variable(&mut self, field: &str, id: &str) {
        self.fields.insert(field.into(), Value::Object(Map::from_iter([("id".to_owned(), Value::from(id))])));
    }

    pub fn set_number(&mut self, field: &str, value: f64) {
        // 整數不寫成 90.0，和 Blockly 存的一樣
        let exact = value.fract() == 0.0 && value.abs() < 1e15;
        self.fields.insert(field.into(), if exact { Value::from(value as i64) } else { Value::from(value) });
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.extra.remove("enabled");
        self.extra.remove("disabledReasons");
        if !on {
            self.extra.insert("disabledReasons".into(), Value::from(vec!["MANUALLY_DISABLED"]));
        }
    }

    /// 「如果」積木有幾組「否則如果」、有沒有「否則」。
    pub fn branches(&self) -> (usize, bool) {
        let inputs = self.def().map(|d| inputs_of(self, d)).unwrap_or_default();
        (inputs.iter().filter(|i| i.name.starts_with("IF")).count().saturating_sub(1), inputs.iter().any(|i| i.name == "ELSE"))
    }

    /// 「相接」或「建立清單」有幾段；其他積木是 `None`。
    pub fn item_count(&self) -> Option<usize> {
        default_items(&self.kind)?;
        self.def().map(|d| inputs_of(self, d).len())
    }

    fn set_item_count(&mut self, count: usize) {
        self.extra.insert("extraState".into(), json!({ "itemCount": count }));
    }

    /// 下面不能再接積木。
    pub fn is_last(&self) -> bool {
        self.def().is_some_and(|d| d.last)
    }

    fn put(&mut self, name: &str, f: impl FnOnce(&mut Stack)) {
        let i = self.inputs.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
            self.inputs.push((name.to_owned(), Input::default()));
            self.inputs.len() - 1
        });
        f(&mut self.inputs[i].1.block);
    }

    /// 自己與裡面的每一塊，包含預設值。
    pub fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Block)) {
        f(self);
        for x in self.inputs.iter().flat_map(|(_, i)| i.block.iter().chain(&i.shadow)) {
            x.each(f);
        }
    }

    pub(crate) fn each_mut(&mut self, f: &mut dyn FnMut(&mut Block)) {
        f(self);
        for (_, i) in &mut self.inputs {
            i.block.iter_mut().chain(&mut i.shadow).for_each(|x| x.each_mut(f));
        }
    }
}

/// 空格裡可以直接改的預設值；條件、清單與敘述留空。
fn first_shadow(kind: &str, input: &InputDef, id: &mut dyn FnMut() -> String) -> Option<Block> {
    match input.kind {
        InputKind::Any if kind == "d123_show_text" || kind.starts_with("text_") => Block::create("text", id),
        InputKind::Text | InputKind::TextOrList => {
            let mut out = Block::create("text", id)?;
            if input.name == "DELIM" {
                out.set_text("TEXT", ",");
            }
            Some(out)
        }
        InputKind::Number | InputKind::Any => {
            let mut out = Block::create("math_number", id)?;
            out.set_number("NUM", first_value(&input.name));
            Some(out)
        }
        InputKind::Color => {
            let mut out = Block::create("colour_picker", id)?;
            if input.name == "COLOUR2" {
                out.set_text("COLOUR", "#3333ff");
            }
            Some(out)
        }
        InputKind::Boolean | InputKind::List | InputKind::Statement => None,
    }
}

/// 新積木裡的數字預設值。
fn first_value(input: &str) -> f64 {
    match input {
        "SECS" | "DELTA" | "FROM" | "BY" | "THEN" | "X" | "AT" | "AT1" => 1.0,
        "TIMES" | "DIVISOR" | "NUM" | "AT2" => 3.0,
        "TO" | "DIVIDEND" | "NUMBER_TO_CHECK" => 10.0,
        "PCT" | "HIGH" | "RED" => 100.0,
        "GREEN" | "VOLUME" => 50.0,
        "RATIO" => 0.5,
        "SPEED" => 500.0,
        "FAST" => 10000.0,
        "SCALE" => 2.0,
        "DZ" => 50.0,
        _ => 0.0,
    }
}

impl Workspace {
    /// 每一塊積木，包含預設值。
    pub fn blocks(&self) -> Vec<&Block> {
        let mut out = Vec::new();
        self.stacks.iter().flatten().for_each(|b| b.each(&mut |x| out.push(x)));
        out
    }

    pub fn find(&self, id: &str) -> Option<&Block> {
        self.blocks().into_iter().find(|b| b.id == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Block> {
        self.stacks.iter_mut().find_map(|s| find_in(s, id))
    }

    /// 裝著這塊的積木；最外層的沒有。
    pub fn parent(&self, id: &str) -> Option<&Block> {
        self.blocks().into_iter().find(|b| {
            b.inputs.iter().any(|(_, i)| i.block.iter().chain(&i.shadow).any(|x| x.id == id))
        })
    }

    /// 沒用過的編號，可連續取用。
    pub fn fresh_ids(&self) -> impl FnMut() -> String + use<> {
        let mut used: HashSet<String> = self.blocks().iter().map(|b| b.id.clone()).collect();
        used.extend(self.variables.iter().map(|v| v.id.clone()));
        let mut n = used.len();
        move || loop {
            n += 1;
            let id = format!("b{n}");
            if used.insert(id.clone()) {
                return id;
            }
        }
    }

    /// 拿起積木與下面接著的；`alone` 時只拿這一塊，下面的接回上面。
    pub fn take(&mut self, id: &str, alone: bool) -> Stack {
        let mut out = Stack::new();
        for s in &mut self.stacks {
            let at = position(s.first());
            if let Some(cut) = cut(s, id, alone) {
                out = cut;
                if let Some(b) = s.first_mut() {
                    set_position(b, at);
                }
                break;
            }
        }
        self.stacks.retain(|s| !s.is_empty());
        if let Some(b) = out.first_mut() {
            set_position(b, None);
        }
        out
    }

    /// 放下一串積木。被取代的數值，以及「跳出迴圈」下面接不住的積木，移到旁邊的空白處。放不下時不改，原樣還回來。
    pub fn place(&mut self, mut stack: Stack, at: &Place) -> Result<(), Stack> {
        let mut next = self.clone();
        let ok = match at {
            Place::Free { x, y } => {
                if let Some(b) = stack.first_mut() {
                    set_position(b, Some((*x, *y)));
                }
                next.stacks.push(stack.clone());
                true
            }
            Place::Before(id) => match next.stacks.iter_mut().find(|s| s.first().is_some_and(|b| &b.id == id)) {
                Some(s) => {
                    let at = position(s.first());
                    set_position(&mut s[0], None);
                    s.splice(0..0, stack.iter().cloned());
                    set_position(&mut s[0], at);
                    true
                }
                None => false,
            },
            Place::After(id) if next.find(id).is_some_and(Block::is_last) => false,
            Place::After(id) => next.stacks.iter_mut().any(|s| insert_after(s, id, &stack)),
            Place::Input { block, name } => next.place_input(block, name, &stack),
        };
        if !ok || next.depth() > MAX_NEST {
            return Err(stack);
        }
        if let Some(b) = stack.first() {
            next.part_after_last(&b.id);
            next.fit_functions(&b.id);
        }
        *self = next;
        Ok(())
    }

    /// `id` 是剛放下的積木，拆開的放在它那一串旁邊。
    fn part_after_last(&mut self, id: &str) {
        let near = self.corner(id);
        let mut out = Vec::new();
        self.stacks.iter_mut().for_each(|s| cut_after_last(s, &mut out));
        self.put_beside(near, out);
    }

    fn put_beside(&mut self, near: (f64, f64), stacks: Vec<Stack>) {
        for mut s in stacks.into_iter().filter(|s| !s.is_empty()) {
            set_position(&mut s[0], Some((near.0 + 40.0, near.1 + 40.0)));
            self.stacks.push(s);
        }
    }

    fn place_input(&mut self, block: &str, name: &str, stack: &[Block]) -> bool {
        let near = self.corner(block);
        let Some(b) = self.find_mut(block) else { return false };
        let Some(input) = b.def().and_then(|d| inputs_of(b, d).into_iter().find(|i| i.name == name)) else {
            return false;
        };
        let mut pushed = Stack::new();
        b.put(name, |s| {
            if input.kind == InputKind::Statement {
                s.splice(0..0, stack.iter().cloned());
            } else {
                pushed = std::mem::replace(s, stack.to_vec());
            }
        });
        self.put_beside(near, vec![pushed]);
        true
    }

    /// 複製成新的一串，編號全部換新。
    pub fn copy(&self, id: &str, alone: bool) -> Stack {
        let mut stack = self.clone().take(id, alone);
        self.renumber(&mut stack);
        stack
    }

    /// 換成這裡沒用過的編號，貼上時不會重複。
    pub fn renumber(&self, stack: &mut Stack) {
        let mut id = self.fresh_ids();
        stack.iter_mut().for_each(|b| b.each_mut(&mut |x| x.id = id()));
    }

    /// 改「如果」積木的分支；被拿掉的分支裡的積木移到旁邊。
    pub fn set_branches(&mut self, id: &str, else_ifs: usize, has_else: bool) {
        let near = self.corner(id);
        let Some(b) = self.find_mut(id).filter(|b| b.kind == "controls_if") else { return };
        let mut state = Map::new();
        if else_ifs > 0 {
            state.insert("elseIfCount".into(), Value::from(else_ifs));
        }
        if has_else {
            state.insert("hasElse".into(), Value::Bool(true));
        }
        b.extra.remove("extraState");
        if !state.is_empty() {
            b.extra.insert("extraState".into(), Value::Object(state));
        }
        let out = drop_inputs(b);
        self.put_beside(near, out);
    }

    /// 改「相接」或「建立清單」有幾段；被拿掉的積木移到旁邊。
    pub fn set_items(&mut self, id: &str, count: usize) {
        let Some(b) = self.find_mut(id).filter(|b| default_items(&b.kind).is_some()) else { return };
        b.set_item_count(count);
        self.fit_inputs(id);
    }

    /// 欄位或段數改了之後，讓輸入跟著一致：多的拿掉，裡面的積木移到旁邊；缺的補上預設值。
    pub fn fit_inputs(&mut self, id: &str) {
        let near = self.corner(id);
        let mut ids = self.fresh_ids();
        let Some(b) = self.find_mut(id) else { return };
        if b.def().is_none() {
            return;
        }
        b.note_choices();
        let out = drop_inputs(b);
        b.fill_inputs(&mut ids);
        self.put_beside(near, out);
    }

    /// 這塊所在那一串的位置。
    fn corner(&self, id: &str) -> (f64, f64) {
        let stack = self.stacks.iter().find(|s| s.iter().any(|b| holds(b, id)));
        stack.and_then(|s| position(s.first())).unwrap_or_default()
    }

    /// 這塊所在那一串的第一塊。
    pub fn head_of(&self, id: &str) -> Option<&Block> {
        self.stacks.iter().find(|s| s.iter().any(|b| holds(b, id)))?.first()
    }

    pub fn add_variable(&mut self, name: &str) -> String {
        let taken = |id: &str| self.variables.iter().any(|v| v.id == id);
        let id = (1..).map(|n| format!("var{n}")).find(|id| !taken(id)).unwrap_or_default();
        self.variables.push(Variable { id: id.clone(), name: name.into(), ..Variable::default() });
        id
    }

    /// 有幾塊積木用到這個變數，包含拿它當參數的函式。
    pub fn variable_uses(&self, id: &str) -> usize {
        self.blocks().iter().filter(|b| b.variable() == Some(id)).count() + self.as_param(id)
    }

    fn depth(&self) -> usize {
        fn of(stack: &[Block]) -> usize {
            let inner = |b: &Block| b.inputs.iter().map(|(_, i)| 1 + of(&i.block).max(of(&i.shadow))).max();
            stack.iter().filter_map(inner).max().unwrap_or(0)
        }
        self.stacks.iter().map(|s| of(s)).max().unwrap_or(0)
    }
}

fn variable_field(b: &Block) -> Option<&'static str> {
    b.def()?.fields.iter().find(|f| f.kind == FieldKind::Variable).map(|f| f.name.as_str())
}

fn holds(b: &Block, id: &str) -> bool {
    let mut found = false;
    b.each(&mut |x| found |= x.id == id);
    found
}

fn find_in<'a>(list: &'a mut [Block], id: &str) -> Option<&'a mut Block> {
    for b in list {
        if b.id == id {
            return Some(b);
        }
        for (_, i) in &mut b.inputs {
            for part in [&mut i.block, &mut i.shadow] {
                if let Some(x) = find_in(part, id) {
                    return Some(x);
                }
            }
        }
    }
    None
}

fn cut(stack: &mut Stack, id: &str, alone: bool) -> Option<Stack> {
    if let Some(i) = stack.iter().position(|b| b.id == id) {
        return Some(if alone { vec![stack.remove(i)] } else { stack.split_off(i) });
    }
    for b in stack {
        for i in 0..b.inputs.len() {
            let input = &mut b.inputs[i].1;
            if let Some(out) = cut(&mut input.block, id, alone) {
                // 空的輸入不留，Blockly 也不寫
                if input.block.is_empty() && input.shadow.is_empty() && input.extra.is_empty() {
                    b.inputs.remove(i);
                }
                return Some(out);
            }
        }
    }
    None
}

/// 拿掉積木已經沒有的輸入，回傳裡面的積木。
fn drop_inputs(b: &mut Block) -> Vec<Stack> {
    let keep: Vec<String> = b.def().map(|d| inputs_of(b, d)).unwrap_or_default().into_iter().map(|i| i.name).collect();
    let mut out = Vec::new();
    b.inputs.retain_mut(|(name, i)| {
        let stay = keep.contains(name);
        if !stay {
            out.push(std::mem::take(&mut i.block));
        }
        stay
    });
    out
}

fn cut_after_last(stack: &mut Stack, out: &mut Vec<Stack>) {
    if let Some(i) = stack.iter().position(Block::is_last) {
        out.push(stack.split_off(i + 1));
    }
    for (_, i) in stack.iter_mut().flat_map(|b| &mut b.inputs) {
        cut_after_last(&mut i.block, out);
    }
}

fn insert_after(stack: &mut Stack, id: &str, new: &[Block]) -> bool {
    if let Some(i) = stack.iter().position(|b| b.id == id) {
        stack.splice(i + 1..i + 1, new.iter().cloned());
        return true;
    }
    stack.iter_mut().flat_map(|b| &mut b.inputs).any(|(_, i)| insert_after(&mut i.block, id, new))
}

/// 一串在畫布上的位置；記在第一塊。
pub fn position(b: Option<&Block>) -> Option<(f64, f64)> {
    let at = |key: &str| b?.extra.get(key)?.as_f64();
    Some((at("x")?, at("y")?))
}

pub(crate) fn set_position(b: &mut Block, at: Option<(f64, f64)>) {
    b.extra.remove("x");
    b.extra.remove("y");
    if let Some((x, y)) = at {
        b.extra.insert("x".into(), Value::from(x.round() as i64));
        b.extra.insert("y".into(), Value::from(y.round() as i64));
    }
}
