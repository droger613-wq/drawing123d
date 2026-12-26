//! 積木的資料。沒看過的欄位都留著，存回去時不會掉。

use crate::json;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// 積木裡再放積木的層數上限（「如果」裡的「如果」）；接成一串不算。
pub(crate) const MAX_NEST: usize = 64;

/// 上下接在一起的積木。
pub type Stack = Vec<Block>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// 不是正確的 JSON；數字是出錯的位元組位置。
    Syntax(usize),
    TooDeep,
    /// 是 JSON 但不是 Blockly 的積木資料；內容是有問題的欄位。
    NotBlocks(&'static str),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub stacks: Vec<Stack>,
    pub variables: Vec<Variable>,
    /// `blocks` 裡的其他資料。
    pub blocks_extra: Map<String, Value>,
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variable {
    pub id: String,
    pub name: String,
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub kind: String,
    pub id: String,
    pub fields: Map<String, Value>,
    pub inputs: Vec<(String, Input)>,
    /// 位置、收合、停用等；最上層的積木才有 `x`、`y`。
    pub extra: Map<String, Value>,
    /// `next` 裡除了下一塊以外的資料。
    pub next_extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub block: Stack,
    /// 沒有接積木時的預設值。
    pub shadow: Stack,
    pub extra: Map<String, Value>,
}

impl Input {
    /// 實際生效的積木。
    pub fn active(&self) -> &[Block] {
        if self.block.is_empty() { &self.shadow } else { &self.block }
    }
}

impl Block {
    pub fn new(kind: &str, id: &str) -> Self {
        Self { kind: kind.into(), id: id.into(), ..Self::default() }
    }

    pub fn input(&self, name: &str) -> &[Block] {
        self.inputs.iter().find(|(n, _)| n == name).map_or(&[], |(_, i)| i.active())
    }

    /// 欄位的文字；變數欄位是變數編號，數字欄位不適用。
    pub fn text(&self, name: &str) -> &str {
        match self.fields.get(name) {
            Some(Value::String(s)) => s,
            Some(Value::Object(m)) => m.get("id").and_then(Value::as_str).unwrap_or_default(),
            _ => "",
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        let v = match self.fields.get(name)? {
            Value::Number(n) => n.as_f64()?,
            Value::String(s) => s.trim().parse().ok()?,
            _ => return None,
        };
        v.is_finite().then_some(v)
    }

    pub fn disabled(&self) -> bool {
        self.extra.get("enabled") == Some(&Value::Bool(false))
            || self.extra.get("disabledReasons").and_then(Value::as_array).is_some_and(|l| !l.is_empty())
    }
}

impl Workspace {
    pub fn from_json(text: &str) -> Result<Self, LoadError> {
        let mut top = object(json::parse(text)?, "workspace")?;
        let mut out = Self::default();
        let mut ids = Ids::default();
        if let Some(blocks) = top.remove("blocks") {
            let mut blocks = object(blocks, "blocks")?;
            for b in list(blocks.remove("blocks"), "blocks.blocks")? {
                out.stacks.push(read_stack(b, 0, &mut ids)?);
            }
            out.blocks_extra = blocks;
        }
        for v in list(top.remove("variables"), "variables")? {
            let mut v = object(v, "variables")?;
            let id = string(&mut v, "id").ok_or(LoadError::NotBlocks("variables.id"))?;
            let name = string(&mut v, "name").ok_or(LoadError::NotBlocks("variables.name"))?;
            out.variables.push(Variable { id, name, extra: v });
        }
        out.extra = top;
        Ok(out)
    }

    /// 存成 Blockly 讀得懂的 JSON。
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let mut top = Pairs::open(&mut out);
        if !self.stacks.is_empty() || !self.blocks_extra.is_empty() {
            top.key(&mut out, "blocks");
            let mut blocks = Pairs::open(&mut out);
            if !self.blocks_extra.contains_key("languageVersion") {
                blocks.pair(&mut out, "languageVersion", &Value::from(0));
            }
            blocks.all(&mut out, &self.blocks_extra);
            blocks.key(&mut out, "blocks");
            out.push('[');
            for (i, s) in self.stacks.iter().filter(|s| !s.is_empty()).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_stack(&mut out, s);
            }
            out.push_str("]}");
        }
        if !self.variables.is_empty() {
            top.key(&mut out, "variables");
            out.push('[');
            for (i, v) in self.variables.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let mut p = Pairs::open(&mut out);
                p.pair(&mut out, "name", &Value::from(v.name.as_str()));
                p.pair(&mut out, "id", &Value::from(v.id.as_str()));
                p.all(&mut out, &v.extra);
                out.push('}');
            }
            out.push(']');
        }
        top.all(&mut out, &self.extra);
        out.push('}');
        out
    }
}

/// 積木編號不能重複；缺少或重複的換新的，和 Blockly 的做法相同。
#[derive(Default)]
pub(crate) struct Ids {
    used: HashSet<String>,
    next: usize,
}

impl Ids {
    pub(crate) fn claim(&mut self, id: Option<String>) -> String {
        let mut id = id.unwrap_or_default();
        while id.is_empty() || !self.used.insert(id.clone()) {
            self.next += 1;
            id = format!("d123_{}", self.next);
        }
        id
    }
}

fn object(v: Value, what: &'static str) -> Result<Map<String, Value>, LoadError> {
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(LoadError::NotBlocks(what)),
    }
}

fn list(v: Option<Value>, what: &'static str) -> Result<Vec<Value>, LoadError> {
    match v {
        None => Ok(Vec::new()),
        Some(Value::Array(l)) => Ok(l),
        Some(_) => Err(LoadError::NotBlocks(what)),
    }
}

fn string(m: &mut Map<String, Value>, key: &str) -> Option<String> {
    match m.remove(key) {
        Some(Value::String(s)) => Some(s),
        _ => None,
    }
}

fn read_stack(first: Value, nest: usize, ids: &mut Ids) -> Result<Stack, LoadError> {
    if nest > MAX_NEST {
        return Err(LoadError::TooDeep);
    }
    let mut out = Stack::new();
    let mut coming = Some(first);
    while let Some(v) = coming {
        let mut m = object(v, "block")?;
        let mut next = match m.remove("next") {
            Some(n) => object(n, "next")?,
            None => Map::new(),
        };
        coming = next.remove("block");
        let kind = string(&mut m, "type").ok_or(LoadError::NotBlocks("type"))?;
        let id = ids.claim(string(&mut m, "id"));
        let fields = m.remove("fields").map_or_else(|| Ok(Map::new()), |f| object(f, "fields"))?;
        let mut inputs = Vec::new();
        if let Some(i) = m.remove("inputs") {
            for (name, v) in object(i, "inputs")? {
                inputs.push((name, read_input(v, nest + 1, ids)?));
            }
        }
        out.push(Block { kind, id, fields, inputs, extra: m, next_extra: next });
    }
    Ok(out)
}

fn read_input(v: Value, nest: usize, ids: &mut Ids) -> Result<Input, LoadError> {
    let mut m = object(v, "input")?;
    let mut part = |name: &str| m.remove(name).map_or_else(|| Ok(Stack::new()), |b| read_stack(b, nest, ids));
    let block = part("block")?;
    let shadow = part("shadow")?;
    Ok(Input { block, shadow, extra: m })
}

/// 依序寫出物件的每一項，處理逗號。
struct Pairs {
    first: bool,
}

impl Pairs {
    fn open(out: &mut String) -> Self {
        out.push('{');
        Self { first: true }
    }

    fn key(&mut self, out: &mut String, key: &str) {
        if !self.first {
            out.push(',');
        }
        self.first = false;
        out.push_str(&Value::from(key).to_string());
        out.push(':');
    }

    fn pair(&mut self, out: &mut String, key: &str, value: &Value) {
        self.key(out, key);
        out.push_str(&value.to_string());
    }

    fn all(&mut self, out: &mut String, map: &Map<String, Value>) {
        for (k, v) in map {
            self.pair(out, k, v);
        }
    }
}

/// 用迴圈寫出一串，最後再一次補上所有的右括號。
pub(crate) fn write_stack(out: &mut String, stack: &[Block]) {
    for (i, b) in stack.iter().enumerate() {
        let mut p = Pairs::open(out);
        p.pair(out, "type", &Value::from(b.kind.as_str()));
        p.pair(out, "id", &Value::from(b.id.as_str()));
        p.all(out, &b.extra);
        if !b.fields.is_empty() {
            p.key(out, "fields");
            Pairs::open(out).all(out, &b.fields);
            out.push('}');
        }
        if !b.inputs.is_empty() {
            p.key(out, "inputs");
            let mut inputs = Pairs::open(out);
            for (name, input) in &b.inputs {
                inputs.key(out, name);
                write_input(out, input);
            }
            out.push('}');
        }
        let more = i + 1 < stack.len();
        if more || !b.next_extra.is_empty() {
            p.key(out, "next");
            let mut next = Pairs::open(out);
            next.all(out, &b.next_extra);
            if more {
                next.key(out, "block");
            } else {
                out.push('}');
            }
        }
    }
    if !stack.is_empty() {
        out.push('}');
        out.push_str(&"}}".repeat(stack.len() - 1));
    }
}

fn write_input(out: &mut String, input: &Input) {
    let mut p = Pairs::open(out);
    for (name, stack) in [("shadow", &input.shadow), ("block", &input.block)] {
        if !stack.is_empty() {
            p.key(out, name);
            write_stack(out, stack);
        }
    }
    p.all(out, &input.extra);
    out.push('}');
}
