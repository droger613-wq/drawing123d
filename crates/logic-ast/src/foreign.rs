//! 不認得的積木換成佔位積木。Blockly 遇到不認得的種類會整份打不開，
//! 較新版本存的檔案也要能開，存回去時還原。

use crate::catalog::{InputKind, Shape, def, inputs_of};
use crate::model::write_stack;
use crate::{Block, Input, Stack, Workspace};
use serde_json::{Map, Value};

const STATEMENT: &str = "d123_unknown";
const VALUE: &str = "d123_unknown_value";

/// 給真 Blockly 開啟前：不認得的積木整塊收進佔位積木的 `data`，下面接的照舊。
pub fn wrap_unknown(ws: &Workspace) -> Workspace {
    map_stacks(ws, &|s: &[Block]| wrap(s, false))
}

/// 存檔前還原。
pub fn restore_unknown(ws: &Workspace) -> Workspace {
    map_stacks(ws, &restore)
}

fn map_stacks(ws: &Workspace, f: &dyn Fn(&[Block]) -> Stack) -> Workspace {
    Workspace { stacks: ws.stacks.iter().map(|s| f(s)).collect(), ..ws.clone() }
}

fn wrap(stack: &[Block], as_value: bool) -> Stack {
    stack
        .iter()
        .map(|b| {
            let Some(d) = def(&b.kind) else { return placeholder(b, as_value) };
            let inputs = inputs_of(b, d);
            let is_value = |name: &str| inputs.iter().any(|i| i.name == name && i.kind != InputKind::Statement);
            let part = |(name, i): &(String, Input)| {
                let v = is_value(name);
                let input = Input { block: wrap(&i.block, v), shadow: wrap(&i.shadow, v), extra: i.extra.clone() };
                (name.clone(), input)
            };
            Block { inputs: b.inputs.iter().map(part).collect(), ..b.clone() }
        })
        .collect()
}

fn placeholder(b: &Block, as_value: bool) -> Block {
    let mut inner = b.clone();
    inner.next_extra = Map::new();
    let mut out = Block::new(if as_value { VALUE } else { STATEMENT }, &b.id);
    for key in ["x", "y"] {
        if let Some(v) = inner.extra.remove(key) {
            out.extra.insert(key.into(), v);
        }
    }
    let mut text = String::new();
    write_stack(&mut text, &[inner]);
    out.extra.insert("data".into(), Value::String(text));
    out.next_extra = b.next_extra.clone();
    out
}

fn restore(stack: &[Block]) -> Stack {
    stack
        .iter()
        .map(|b| {
            if b.kind == STATEMENT || b.kind == VALUE {
                return original(b).unwrap_or_else(|| b.clone());
            }
            let part = |(name, i): &(String, Input)| {
                (name.clone(), Input { block: restore(&i.block), shadow: restore(&i.shadow), extra: i.extra.clone() })
            };
            Block { inputs: b.inputs.iter().map(part).collect(), ..b.clone() }
        })
        .collect()
}

fn original(b: &Block) -> Option<Block> {
    let data = b.extra.get("data")?.as_str()?;
    let ws = Workspace::from_json(&format!("{{\"blocks\":{{\"blocks\":[{data}]}}}}")).ok()?;
    let mut out = ws.stacks.into_iter().next()?.into_iter().next()?;
    out.id = b.id.clone();
    out.next_extra = b.next_extra.clone();
    for key in ["x", "y"] {
        if let Some(v) = b.extra.get(key) {
            out.extra.insert(key.into(), v.clone());
        }
    }
    Some(out)
}

/// 佔位積木本身不能執行。
pub(crate) fn is_placeholder(kind: &str) -> bool {
    kind == STATEMENT || kind == VALUE
}

/// 認得、而且可以放在一串裡執行。
pub(crate) fn is_statement(kind: &str) -> bool {
    !is_placeholder(kind) && def(kind).is_some_and(|d| d.shape == Shape::Statement)
}
