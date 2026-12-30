//! 檢查積木：缺少的輸入、已刪除的物件、不會執行的積木。

use crate::catalog::{BlockDef, FieldKind, InputKind, REFS, Shape, inputs_of, is_loop};
use crate::edit::fits;
use crate::foreign::is_placeholder;
use crate::functions::{Function, is_call, same_name};
use crate::{Block, Workspace};
use std::collections::{BTreeMap, BTreeSet};

/// 文件裡有什麼可以用。組裝裡的零件寫成「組裝編號/零件編號」。
#[derive(Clone, Debug, Default)]
pub struct References {
    pub objects: BTreeSet<String>,
    /// 節點與它能動的方向（`tx`…`rz`）。
    pub nodes: BTreeMap<String, BTreeSet<String>>,
    /// 沿路徑移動的節點。
    pub paths: BTreeSet<String>,
    pub clips: BTreeSet<String>,
    pub shots: BTreeSet<String>,
    pub zones: BTreeSet<String>,
    /// 每個場景的編號與「場景編號/入口編號」。
    pub entries: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IssueKind {
    /// 不認得的積木（較新版本的檔案）。
    Unknown,
    /// 還沒選物件、節點、段落或變數，或沒填文字。
    NotChosen,
    /// 選的東西已經刪除。
    Missing,
    /// 節點在這個方向是固定的。
    FixedAxis,
    /// 數值或選項不正確。
    BadValue,
    /// 沒有接上需要的積木。
    EmptyInput,
    /// 接了種類不對的積木。
    WrongType,
    /// 「跳出迴圈」不在迴圈裡。
    OutsideLoop,
    /// 執行的函式不存在、已停用，或參數對不上。
    BadCall,
    /// 兩個函式同名，只有第一個有作用。
    SameName,
    /// 「中途離開」不在函式裡。
    OutsideFunction,
    /// 沒有接在事件下面，不會執行。
    Loose,
    /// 事件下面沒有積木。
    EmptyEvent,
}

impl IssueKind {
    /// 給指令列與翻譯用的代碼。
    pub fn code(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NotChosen => "not_chosen",
            Self::Missing => "missing",
            Self::FixedAxis => "fixed_axis",
            Self::BadValue => "bad_value",
            Self::EmptyInput => "empty_input",
            Self::WrongType => "wrong_type",
            Self::OutsideLoop => "outside_loop",
            Self::BadCall => "bad_call",
            Self::SameName => "same_name",
            Self::OutsideFunction => "outside_function",
            Self::Loose => "loose",
            Self::EmptyEvent => "empty_event",
        }
    }

    /// 只是提醒，不影響其他積木執行。
    pub fn is_warning(self) -> bool {
        matches!(self, Self::Loose | Self::EmptyEvent)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub block: String,
    pub kind: IssueKind,
    /// 有問題的欄位或輸入；整塊的問題是空字串。
    pub part: String,
}

pub fn check(ws: &Workspace, refs: &References) -> Vec<Issue> {
    let live = |f: &Function| ws.find(&f.block).is_some_and(|b| !b.disabled());
    let mut c = Checker {
        refs,
        variables: ws.variables.iter().map(|v| v.id.as_str()).collect(),
        functions: ws.functions().into_iter().filter(live).collect(),
        loops: 0,
        inside: false,
        out: Vec::new(),
    };
    for stack in &ws.stacks {
        let Some(first) = stack.first() else { continue };
        let shape = first.shape();
        let is_event = shape == Some(Shape::Event);
        c.inside = shape == Some(Shape::Function);
        if is_event && stack.len() == 1 {
            c.add(first, IssueKind::EmptyEvent, "");
        } else if !is_event && !c.inside && shape.is_some() && !is_placeholder(&first.kind) {
            c.add(first, IssueKind::Loose, "");
        }
        for (i, b) in stack.iter().enumerate() {
            c.block(b);
            if i > 0 {
                c.expect(b, InputKind::Statement);
            }
        }
    }
    c.out
}

struct Checker<'a> {
    refs: &'a References,
    variables: BTreeSet<&'a str>,
    /// 啟用中的函式。
    functions: Vec<Function>,
    /// 目前在函式裡。
    inside: bool,
    /// 目前在幾層迴圈裡。
    loops: usize,
    out: Vec<Issue>,
}

impl Checker<'_> {
    fn add(&mut self, b: &Block, kind: IssueKind, part: &str) {
        self.out.push(Issue { block: b.id.clone(), kind, part: part.into() });
    }

    fn block(&mut self, b: &Block) {
        let Some(d) = b.def().filter(|_| !is_placeholder(&b.kind)) else {
            return self.add(b, IssueKind::Unknown, "");
        };
        if b.disabled() {
            return;
        }
        self.fields(b, d);
        if b.kind == "controls_flow_statements" && self.loops == 0 {
            self.add(b, IssueKind::OutsideLoop, "");
        }
        self.function_block(b);
        for input in inputs_of(b, d) {
            let inner = b.input(&input.name);
            if inner.is_empty() && input.kind != InputKind::Statement {
                self.add(b, IssueKind::EmptyInput, &input.name);
            }
            let inside = usize::from(input.kind == InputKind::Statement && is_loop(&b.kind));
            self.loops += inside;
            for x in inner {
                self.block(x);
                self.expect(x, input.kind);
            }
            self.loops -= inside;
        }
    }

    fn function_block(&mut self, b: &Block) {
        let first = |name: &str| self.functions.iter().find(|f| same_name(&f.name, name));
        let bad = match b.kind.as_str() {
            "procedures_ifreturn" => (!self.inside).then_some(IssueKind::OutsideFunction),
            "procedures_defnoreturn" | "procedures_defreturn" => {
                first(b.text("NAME")).is_some_and(|f| f.block != b.id).then_some(IssueKind::SameName)
            }
            kind if is_call(kind) => {
                let ok = |f: &Function| {
                    f.returns == (kind == "procedures_callreturn") && f.params.len() == b.call_params().len()
                };
                (!first(b.call_name()).is_some_and(ok)).then_some(IssueKind::BadCall)
            }
            _ => None,
        };
        if let Some(kind) = bad {
            self.add(b, kind, "");
        }
    }

    /// 積木放的位置對不對。
    fn expect(&mut self, b: &Block, want: InputKind) {
        let Some(d) = b.def().filter(|_| !is_placeholder(&b.kind)) else { return };
        if !fits(d.shape, want) {
            self.add(b, IssueKind::WrongType, "");
        }
    }

    fn fields(&mut self, b: &Block, d: &BlockDef) {
        for f in &d.fields {
            let text = b.text(&f.name);
            let kind = match &f.kind {
                FieldKind::Number { min, .. } => match b.number(&f.name) {
                    Some(v) if min.is_none_or(|m| v >= m) => None,
                    _ => Some(IssueKind::BadValue),
                },
                FieldKind::Choice(options) => {
                    (!options.iter().any(|(_, v)| v == text)).then_some(IssueKind::BadValue)
                }
                // 顯示空白文字是合理的用法
                FieldKind::Text if b.kind.starts_with("text") => None,
                _ if text.is_empty() => Some(IssueKind::NotChosen),
                FieldKind::Text => None,
                FieldKind::Color(_) => (!is_color(text)).then_some(IssueKind::BadValue),
                FieldKind::Object => (!self.refs.objects.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Target => (!REFS.contains(&text) && !self.refs.objects.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Clip => (!self.refs.clips.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Shot => (!self.refs.shots.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Zone => (!self.refs.zones.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Entry => (!self.refs.entries.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Path => (!self.refs.paths.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Variable => (!self.variables.contains(text)).then_some(IssueKind::Missing),
                FieldKind::Node => match self.refs.nodes.get(text) {
                    None => Some(IssueKind::Missing),
                    Some(open) => (!open.contains(b.text("AXIS"))).then_some(IssueKind::FixedAxis),
                },
            };
            if let Some(kind) = kind {
                self.add(b, kind, &f.name);
            }
        }
    }
}

/// `#rrggbb`，和 Blockly 存的一樣。
fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|t| t.len() == 6 && t.bytes().all(|c| c.is_ascii_hexdigit()))
}
