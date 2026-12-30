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
    Text,
    List,
    Color,
    Physics,
    Camera,
    Sound,
    Scene,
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
    List,
    Color,
    /// 算長度的積木，文字和清單都可以。
    TextOrList,
    /// 裡面放一串積木。
    Statement,
}

/// 執行中才知道是哪一個：剛複製出來的、觸發事件的、碰到的另一個。
pub const REFS: [&str; 3] = ["@new", "@this", "@other"];

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Object,
    /// 物件，也可以指程式執行中的某一個，見 [`REFS`]。
    Target,
    /// 任何節點。
    Node,
    /// 沿路徑移動的節點。
    Path,
    Clip,
    /// 存下來的鏡頭。
    Shot,
    /// 觸發區。
    Zone,
    /// 去哪個場景：`場景編號`，或 `場景編號/入口編號`。
    Entry,
    Variable,
    Text,
    Number { min: Option<f64>, value: f64 },
    /// 顏色，寫成 `#rrggbb`；帶著預設的顏色。
    Color(String),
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
    /// 檔案裡的種類。
    pub kind: String,
    /// 清單與語系檔用的名稱。Blockly 有些積木換了選項就換形狀，那個選項在這裡另外算一種，
    /// 種類相同而名稱不同。
    pub name: String,
    /// 另外算一種的條件：這個欄位是這個值。
    when: Option<(String, String)>,
    /// 放進積木清單；舊寫法或和別塊重複的不放，但打得開也能執行。
    pub listed: bool,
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

pub fn def(name: &str) -> Option<&'static BlockDef> {
    catalog().iter().find(|d| d.name == name)
}

impl Block {
    /// 這塊的定義；不認得的是 `None`。
    pub fn def(&self) -> Option<&'static BlockDef> {
        let same = |d: &&BlockDef| d.kind == self.kind && d.when.as_ref().is_some_and(|(f, v)| self.text(f) == v);
        catalog().iter().find(same).or_else(|| def(&self.kind))
    }

    /// 語系檔裡這塊的名稱。
    pub fn label(&self) -> String {
        self.def().map_or("d123_unknown".into(), |d| d.name.to_lowercase())
    }
}

/// 裡面的積木會重複執行，可以用「跳出迴圈」。
pub(crate) fn is_loop(kind: &str) -> bool {
    matches!(
        kind,
        "controls_repeat_ext" | "controls_repeat" | "controls_whileUntil" | "controls_for" | "controls_forEach"
    )
}

/// 沒寫時的段數；不能增減的積木是 `None`。
pub(crate) fn default_items(kind: &str) -> Option<u64> {
    match kind {
        "text_join" => Some(2),
        "lists_create_with" => Some(3),
        _ => None,
    }
}

/// 要填第幾個的位置：（選位置的欄位, 填數字的輸入）。選「第一個」這類就沒有數字。
const PLACES: [(&str, &str); 3] = [("WHERE", "AT"), ("WHERE1", "AT1"), ("WHERE2", "AT2")];

/// 選了「從頭數」或「從尾數」。
pub(crate) fn counted(block: &Block, field: &str) -> bool {
    matches!(block.text(field), "FROM_START" | "FROM_END" | "")
}

/// 積木實際有的輸入；「如果」可以多接幾組「否則如果」，「相接」可以多接幾段，「能不能除盡」多一格除數，
/// 執行函式的積木每個參數一格。
pub fn inputs_of(block: &Block, def: &BlockDef) -> Vec<InputDef> {
    let mut out = def.inputs.clone();
    let state = block.extra.get("extraState");
    out.retain(|i| PLACES.iter().all(|(field, input)| i.name != *input || counted(block, field)));
    if let Some(count) = default_items(&def.kind) {
        let count = state.and_then(|s| s.get("itemCount")).and_then(Value::as_u64).unwrap_or(count);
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
    if v.is_array() {
        return InputKind::TextOrList;
    }
    match v.as_str() {
        Some("Number") => InputKind::Number,
        Some("Boolean") => InputKind::Boolean,
        Some("String") => InputKind::Text,
        Some("Array") => InputKind::List,
        Some("Colour") => InputKind::Color,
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
        Some("text") => Category::Text,
        Some("list") => Category::List,
        Some("color") => Category::Color,
        Some("physics") => Category::Physics,
        Some("camera") => Category::Camera,
        Some("sound") => Category::Sound,
        Some("scene") => Category::Scene,
        Some("function") => Category::Function,
        _ => Category::Hidden,
    };
    let mut out = BlockDef {
        kind: v["type"].as_str().unwrap_or_default().into(),
        name: v["d123"]["name"].as_str().or(v["type"].as_str()).unwrap_or_default().into(),
        when: v["d123"]["when"].as_array().map(|w| {
            let text = |i: usize| w[i].as_str().unwrap_or_default().to_owned();
            (text(0), text(1))
        }),
        listed: v["d123"]["listed"] != Value::Bool(false),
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
        (_, Some("target")) => FieldKind::Target,
        (_, Some("node")) => FieldKind::Node,
        (_, Some("path")) => FieldKind::Path,
        (_, Some("clip")) => FieldKind::Clip,
        (_, Some("shot")) => FieldKind::Shot,
        (_, Some("zone")) => FieldKind::Zone,
        (_, Some("entry")) => FieldKind::Entry,
        (Some("field_variable"), _) => FieldKind::Variable,
        (Some("field_number"), _) => {
            FieldKind::Number { min: a["min"].as_f64(), value: a["value"].as_f64().unwrap_or(0.0) }
        },
        (Some("field_colour"), _) => FieldKind::Color(a["colour"].as_str().unwrap_or_default().into()),
        (Some("field_dropdown"), _) => {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let options = a["options"].as_array().into_iter().flatten();
            FieldKind::Choice(options.map(|o| (text(&o[0]), text(&o[1]))).collect())
        }
        _ => FieldKind::Text,
    }
}
