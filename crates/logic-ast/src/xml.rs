//! 讀 Blockly 舊的 XML 格式，轉成和 JSON 相同的內容。2021 年以前的 Blockly 只有這種格式。
//!
//! 存檔一律用 JSON，這裡只讀不寫。

use crate::catalog::{FieldKind, catalog};
use crate::functions::{is_call, same_name};
use crate::model::{Ids, MAX_NEST};
use crate::{Block, Input, LoadError, Stack, Variable, Workspace};
use roxmltree::{Document, Node};
use serde_json::{Map, Value, json};

pub(crate) fn read(text: &str) -> Result<Workspace, LoadError> {
    let doc = Document::parse(text).map_err(|_| LoadError::Syntax(0))?;
    let root = doc.root_element();
    if !is(root, "xml") {
        return Err(LoadError::NotBlocks("xml"));
    }
    let mut r = Reader::default();
    let known = root.children().filter(|n| is(*n, "variables")).flat_map(|n| n.children());
    for v in known.filter(|n| is(*n, "variable")) {
        r.variable(v.attribute("id"), &content(v), v.attribute("type"));
    }
    let mut notes = Vec::new();
    for n in root.children() {
        if is(n, "block") {
            let stack = r.stack(n, 0)?;
            r.ws.stacks.push(stack);
        } else if is(n, "comment") {
            notes.push(Value::Object(workspace_comment(n)));
        }
    }
    if !notes.is_empty() {
        r.ws.extra.insert("workspaceComments".into(), notes.into());
    }
    Ok(r.ws)
}

/// JSON 檔裡以一小段 XML 記下的附加資料，換成這種積木現在的寫法。
pub(crate) fn state_from_text(kind: &str, text: &str) -> Option<Value> {
    let doc = Document::parse(text).ok()?;
    Reader::default().known_state(kind, doc.root_element())?
}

fn is(n: Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

fn content(n: Node) -> String {
    n.children().filter(Node::is_text).filter_map(|t| t.text()).collect()
}

fn number(n: Node, name: &str) -> Option<Value> {
    let v: f64 = n.attribute(name)?.trim().parse().ok()?;
    v.is_finite().then(|| number_value(v))
}

/// 整數不寫成 90.0，和 Blockly 存的一樣。
fn number_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 { Value::from(v as i64) } else { Value::from(v) }
}

fn sizes(n: Node, out: &mut Map<String, Value>, names: &[(&str, &str)]) {
    for (from, to) in names {
        if let Some(v) = number(n, from) {
            out.insert((*to).into(), v);
        }
    }
}

fn workspace_comment(n: Node) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("text".into(), content(n).into());
    if let Some(id) = n.attribute("id") {
        out.insert("id".into(), id.into());
    }
    sizes(n, &mut out, &[("x", "x"), ("y", "y"), ("w", "width"), ("h", "height")]);
    for key in ["collapsed", "deletable", "movable", "editable"] {
        if let Some(on) = n.attribute(key) {
            out.insert(key.into(), (on == "true").into());
        }
    }
    out
}

#[derive(Default)]
struct Reader {
    ws: Workspace,
    ids: Ids,
}

impl Reader {
    /// 變數的編號；沒宣告過的加進來。更早的檔案只記名稱。
    fn variable(&mut self, id: Option<&str>, name: &str, kind: Option<&str>) -> String {
        let id = id.filter(|id| !id.is_empty());
        let same = |v: &&Variable| id.map_or_else(|| same_name(&v.name, name), |id| v.id == id);
        if let Some(v) = self.ws.variables.iter().find(same) {
            return v.id.clone();
        }
        let out = match id {
            Some(id) => {
                self.ws.variables.push(Variable { id: id.into(), name: name.into(), ..Variable::default() });
                id.to_owned()
            }
            None => self.ws.add_variable(name),
        };
        if let (Some(kind), Some(v)) = (kind.filter(|k| !k.is_empty()), self.ws.variables.last_mut()) {
            v.extra.insert("type".into(), kind.into());
        }
        out
    }

    fn stack(&mut self, first: Node, nest: usize) -> Result<Stack, LoadError> {
        if nest > MAX_NEST {
            return Err(LoadError::TooDeep);
        }
        let mut out = Stack::new();
        let mut coming = Some(first);
        while let Some(n) = coming {
            out.push(self.block(n, nest)?);
            let next = n.children().find(|c| is(*c, "next"));
            coming = next.and_then(|c| c.children().find(|b| is(*b, "block")));
        }
        Ok(out)
    }

    fn block(&mut self, n: Node, nest: usize) -> Result<Block, LoadError> {
        let kind = n.attribute("type").ok_or(LoadError::NotBlocks("type"))?;
        let mut b = Block::new(kind, &self.ids.claim(n.attribute("id").map(str::to_owned)));
        attributes(n, &mut b.extra);
        for c in n.children().filter(Node::is_element) {
            match c.tag_name().name() {
                // `title` 是 2013 年以前的名稱
                "field" | "title" => self.field(&mut b, c),
                "value" | "statement" => {
                    let name = c.attribute("name").ok_or(LoadError::NotBlocks("inputs"))?;
                    let input = self.input(c, nest + 1)?;
                    b.inputs.push((name.to_owned(), input));
                }
                "mutation" => {
                    let state = self.known_state(kind, c).unwrap_or_else(|| Some(raw(c)));
                    b.extra.extend(state.map(|s| ("extraState".to_owned(), s)));
                }
                "comment" => {
                    let mut note = Map::from_iter([("text".to_owned(), Value::from(content(c)))]);
                    note.insert("pinned".into(), (c.attribute("pinned") == Some("true")).into());
                    sizes(c, &mut note, &[("h", "height"), ("w", "width")]);
                    b.extra.insert("icons".into(), json!({ "comment": note }));
                }
                "data" => {
                    b.extra.insert("data".into(), content(c).into());
                }
                _ => {}
            }
        }
        Ok(b)
    }

    fn input(&mut self, n: Node, nest: usize) -> Result<Input, LoadError> {
        let mut part = |name: &str| {
            let found = n.children().find(|c| is(*c, name));
            found.map_or_else(|| Ok(Stack::new()), |c| self.stack(c, nest))
        };
        Ok(Input { block: part("block")?, shadow: part("shadow")?, ..Input::default() })
    }

    /// XML 裡全是文字；數字與變數換成 JSON 的寫法。
    fn field(&mut self, b: &mut Block, n: Node) {
        let Some(name) = n.attribute("name") else { return };
        let text = content(n);
        let mut fields = catalog().iter().filter(|d| d.kind == b.kind).flat_map(|d| &d.fields);
        let kind = fields.find(|f| f.name == name).map(|f| &f.kind);
        match kind {
            Some(FieldKind::Number { .. }) => {
                let v = text.trim().parse().ok().filter(|v: &f64| v.is_finite());
                b.fields.insert(name.into(), v.map_or(Value::from(text), number_value));
            }
            Some(FieldKind::Variable) => {
                let id = self.variable(n.attribute("id"), &text, n.attribute("variabletype"));
                b.set_variable(name, &id);
            }
            None if n.attribute("id").is_some() => {
                let id = self.variable(n.attribute("id"), &text, n.attribute("variabletype"));
                b.set_variable(name, &id);
            }
            _ => b.set_text(name, &text),
        }
    }

    /// 這幾種積木的附加資料在 JSON 裡是物件；`None` 是照原樣存成文字的種類。
    fn known_state(&mut self, kind: &str, n: Node) -> Option<Option<Value>> {
        let count = |name: &str| n.attribute(name).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        let mut out = Map::new();
        match kind {
            "controls_if" => {
                if count("elseif") > 0 {
                    out.insert("elseIfCount".into(), count("elseif").into());
                }
                if count("else") > 0 {
                    out.insert("hasElse".into(), true.into());
                }
            }
            "text_join" | "lists_create_with" => {
                out.insert("itemCount".into(), count("items").into());
            }
            "lists_getIndex" => {
                if n.attribute("statement") == Some("true") {
                    out.insert("isStatement".into(), true.into());
                }
            }
            // 由欄位就看得出來，JSON 不另外記
            "lists_setIndex" | "lists_getSublist" => {}
            "lists_split" => {
                out.insert("mode".into(), n.attribute("mode").unwrap_or("SPLIT").into());
            }
            "procedures_defnoreturn" | "procedures_defreturn" => {
                let mut params = Vec::new();
                for a in n.children().filter(|c| is(*c, "arg")) {
                    let name = a.attribute("name").unwrap_or_default();
                    params.push(json!({ "name": name, "id": self.variable(a.attribute("varid"), name, None) }));
                }
                if !params.is_empty() {
                    out.insert("params".into(), params.into());
                }
                if n.attribute("statements") == Some("false") {
                    out.insert("hasStatements".into(), false.into());
                }
            }
            kind if is_call(kind) => {
                out.insert("name".into(), n.attribute("name").unwrap_or_default().into());
                let args = n.children().filter(|c| is(*c, "arg"));
                let params: Vec<&str> = args.map(|a| a.attribute("name").unwrap_or_default()).collect();
                if !params.is_empty() {
                    out.insert("params".into(), params.into());
                }
            }
            _ => return None,
        }
        Some((!out.is_empty()).then_some(Value::Object(out)))
    }
}

/// 位置、收合、停用等。
fn attributes(n: Node, out: &mut Map<String, Value>) {
    sizes(n, out, &[("x", "x"), ("y", "y")]);
    for key in ["collapsed", "inline", "deletable", "movable", "editable"] {
        if let Some(on) = n.attribute(key) {
            out.insert(key.into(), (on == "true").into());
        }
    }
    let reasons: Vec<String> = match n.attribute("disabled-reasons") {
        Some(list) => list.split(',').filter(|r| !r.is_empty()).map(|r| r.replace("%2C", ",")).collect(),
        None if n.attribute("disabled") == Some("true") => vec!["MANUALLY_DISABLED".into()],
        None => Vec::new(),
    };
    if !reasons.is_empty() {
        out.insert("disabledReasons".into(), reasons.into());
    }
}

/// 附加資料原樣存成文字；沒有內容的寫法和 Blockly 存的一樣。
fn raw(n: Node) -> Value {
    if n.children().any(|c| c.is_element()) {
        return n.document().input_text()[n.range()].into();
    }
    let escape = |v: &str| v.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    let list: String = n.attributes().map(|a| format!(" {}=\"{}\"", a.name(), escape(a.value()))).collect();
    format!("<mutation{list}></mutation>").into()
}
