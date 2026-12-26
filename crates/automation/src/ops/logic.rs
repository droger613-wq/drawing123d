//! 互動積木的操作：整份取代，並在 `info` 列出內容與問題。

use doc::Doc;
use logic_ast::{Workspace, check};
use serde_json::{Value, json};
use session::Command;

pub fn logic_set(workspace: &Value) -> Command {
    let workspace = match workspace {
        // 也收 Blockly 舊的 XML
        Value::String(text) if text.trim_start().starts_with('<') => {
            Workspace::read_any(text).map_or_else(|_| text.clone(), |ws| ws.to_json())
        }
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    Command::SetInteractLogic { workspace }
}

/// `info` 的 `interact_logic`；沒有積木時是 `null`。
pub fn logic_json(doc: &Doc) -> Value {
    let text = &doc.interact.logic;
    if text.is_empty() {
        return Value::Null;
    }
    let Ok(ws) = Workspace::from_json(text) else {
        return json!({ "workspace": text, "readable": false });
    };
    let issues: Vec<Value> = check(&ws, &doc.logic_references())
        .iter()
        .map(|i| json!({ "block": i.block, "kind": i.kind.code(), "part": i.part, "warning": i.kind.is_warning() }))
        .collect();
    json!({ "workspace": text, "readable": true, "blocks": ws.blocks().len(), "issues": issues })
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn 積木可寫入並列出問題() {
        let mut api = Api::new(Paths::unrestricted());
        let mut session = Session::default();
        assert_eq!(info_json(&session.doc, "in-memory")["interact_logic"], Value::Null);
        let workspace = json!({ "blocks": { "blocks": [{ "type": "d123_on_click", "id": "a",
            "fields": { "OBJ": "gone", "AGAIN": "ignore" }, "next": { "block": { "type": "d123_go_home", "id": "b" } } }] } });
        for w in [workspace.clone(), json!(workspace.to_string())] {
            let op = json!({ "op": "interact_logic_set", "workspace": w });
            api.run_batch(&mut session, &[op], &BatchOptions::default()).unwrap();
            let logic = &info_json(&session.doc, "in-memory")["interact_logic"];
            assert_eq!((&logic["blocks"], logic["issues"].as_array().unwrap().len()), (&json!(2), 1));
            assert_eq!(logic["issues"][0], json!({ "block": "a", "kind": "missing", "part": "OBJ", "warning": false }));
        }
        let bad = json!({ "op": "interact_logic_set", "workspace": [] });
        assert!(api.run_batch(&mut session, &[bad], &BatchOptions::default()).is_err());
        let clear = json!({ "op": "interact_logic_set", "workspace": {} });
        api.run_batch(&mut session, &[clear], &BatchOptions::default()).unwrap();
        assert!(session.doc.interact.logic.is_empty());
    }
}
