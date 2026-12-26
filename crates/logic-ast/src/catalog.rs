//! 有哪些積木、每種有哪些欄位與輸入。

use crate::Block;
use crate::functions::is_call;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Event,
    Action,
    Time,
    Logic,
    Value,
    Physics,
    Function,
    /// 不放進積木清單，例如佔位積木。
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// 一串的開頭。
    Event,
    /// 函式的定義：自成一塊，上下都不接。
    Function,
    Statement,
    Value(InputKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Any,
    Number,
    Boolean,
    Text,
    /// 裡面放一串積木。
    Statement,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Object,
    /// 任何節點。
    Node,
    /// 沿路徑移動的節點。
    Path,
    Clip,
    Variable,
    Text,
    Number { min: Option<f64>, value: f64 },
    /// 固定選項；每項是（顯示文字的鍵, 值）。
    Choice(Vec<(String, String)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldDef {
    pub name: String,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InputDef {
    pub name: String,
    pub kind: InputKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockDef {
    pub kind: String,
    pub category: Category,
    pub shape: Shape,
    /// 下面不能再接，例如「跳出迴圈」。
    pub last: bool,
    pub fields: Vec<FieldDef>,
    pub inputs: Vec<InputDef>,
}

pub fn catalog() -> &'static [BlockDef] {
    static LIST: OnceLock<Vec<BlockDef>> = OnceLock::new();
    LIST.get_or_init(|| {
        let text = include_str!("../assets/blocks.json");
        let list: Vec<Value> = serde_json::from_str(text).expect("內建的積木定義");
        list.iter().map(read).collect()
    })
}

pub fn def(kind: &str) -> Option<&'static BlockDef> {
    catalog().iter().find(|d| d.kind == kind)
}

/// 裡面的積木會重複執行，可以用「跳出迴圈」。
pub(crate) fn is_loop(kind: &str) -> bool {
    matches!(kind, "controls_repeat_ext" | "controls_whileUntil" | "controls_for")
}

/// 積木實際有的輸入；「如果」可以多接幾組「否則如果」，「相接」可以多接幾段，「能不能除盡」多一格除數，
/// 執行函式的積木每個參數一格。
pub fn inputs_of(block: &Block, def: &BlockDef) -> Vec<InputDef> {
    let mut out = def.inputs.clone();
    let state = block.extra.get("extraState");
    if def.kind == "text_join" {
        let count = state.and_then(|s| s.get("itemCount")).and_then(Value::as_u64).unwrap_or(2);
        out.extend((0..count.min(100)).map(|i| InputDef { name: format!("ADD{i}"), kind: InputKind::Any }));
    }
    if is_call(&def.kind) {
        let count = block.call_params().len().min(100);
        out.extend((0..count).map(|i| InputDef { name: format!("ARG{i}"), kind: InputKind::Any }));
    }
    if def.kind == "procedures_ifreturn" && block.gives_value() {
        out.push(InputDef { name: "VALUE".into(), kind: InputKind::Any });
    }
    if def.shape == Shape::Function && state.and_then(|s| s.get("hasStatements")) == Some(&Value::Bool(false)) {
        out.retain(|i| i.kind != InputKind::Statement);
    }
    if def.kind == "math_number_property" && block.text("PROPERTY") == "DIVISIBLE_BY" {
        out.push(InputDef { name: "DIVISOR".into(), kind: InputKind::Number });
    }
    if def.kind == "controls_if" {
        let more = state.and_then(|s| s.get("elseIfCount")).and_then(Value::as_u64).unwrap_or(0);
        for i in 1..=more.min(100) {
            out.push(InputDef { name: format!("IF{i}"), kind: InputKind::Boolean });
            out.push(InputDef { name: format!("DO{i}"), kind: InputKind::Statement });
        }
        if state.and_then(|s| s.get("hasElse")) == Some(&Value::Bool(true)) {
            out.push(InputDef { name: "ELSE".into(), kind: InputKind::Statement });
        }
    }
    out
}

fn value_kind(v: &Value) -> InputKind {
    match v.as_str() {
        Some("Number") => InputKind::Number,
        Some("Boolean") => InputKind::Boolean,
        Some("String") => InputKind::Text,
        _ => InputKind::Any,
    }
}

fn read(v: &Value) -> BlockDef {
    let shape = match v.get("output") {
        Some(kind) => Shape::Value(value_kind(kind)),
        None if v.get("previousStatement").is_some() => Shape::Statement,
        None if v.get("nextStatement").is_some() => Shape::Event,
        None => Shape::Function,
    };
    let category = match v["d123"]["category"].as_str() {
        Some("event") => Category::Event,
        Some("action") => Category::Action,
        Some("time") => Category::Time,
        Some("logic") => Category::Logic,
        Some("value") => Category::Value,
        Some("physics") => Category::Physics,
        Some("function") => Category::Function,
        _ => Category::Hidden,
    };
    let mut out = BlockDef {
        kind: v["type"].as_str().unwrap_or_default().into(),
        category,
        shape,
        last: matches!(shape, Shape::Statement | Shape::Function) && v.get("nextStatement").is_none(),
        fields: Vec::new(),
        inputs: Vec::new(),
    };
    for a in v["args0"].as_array().into_iter().flatten() {
        let name = a["name"].as_str().unwrap_or_default().to_owned();
        match a["type"].as_str() {
            Some("input_value") => out.inputs.push(InputDef { name, kind: value_kind(&a["check"]) }),
            Some("input_statement") => out.inputs.push(InputDef { name, kind: InputKind::Statement }),
            _ => out.fields.push(FieldDef { name, kind: field_kind(a) }),
        }
    }
    out
}

fn field_kind(a: &Value) -> FieldKind {
    match (a["type"].as_str(), a["d123"].as_str()) {
        (_, Some("object")) => FieldKind::Object,
        (_, Some("node")) => FieldKind::Node,
        (_, Some("path")) => FieldKind::Path,
        (_, Some("clip")) => FieldKind::Clip,
        (Some("field_variable"), _) => FieldKind::Variable,
        (Some("field_number"), _) => {
            FieldKind::Number { min: a["min"].as_f64(), value: a["value"].as_f64().unwrap_or(0.0) }
        },
        (Some("field_dropdown"), _) => {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let options = a["options"].as_array().into_iter().flatten();
            FieldKind::Choice(options.map(|o| (text(&o[0]), text(&o[1]))).collect())
        }
        _ => FieldKind::Text,
    }
}
