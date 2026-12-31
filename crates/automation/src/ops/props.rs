//! 自訂屬性：在物件上填「名稱＝值」，匯出後遊戲程式讀得到。

use crate::{ApiError, Code};
use doc::{Prop, SceneNode};
use serde::Deserialize;
use serde_json::{Value, json};
use session::Command;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropSpec {
    pub name: String,
    /// 文字、數字或 true／false，都存成文字。
    #[serde(default)]
    pub value: Value,
}

impl PropSpec {
    fn prop(&self) -> Result<Prop, ApiError> {
        let value = match &self.value {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            Value::Bool(_) | Value::Number(_) => self.value.to_string(),
            _ => return Err(ApiError::new(Code::Schema, "屬性的值要是文字、數字或 true／false").with_field("value")),
        };
        Ok(Prop { name: self.name.clone(), value })
    }
}

pub fn command(id: &str, props: &[PropSpec]) -> Result<Command, ApiError> {
    let props = props.iter().map(PropSpec::prop).collect::<Result<_, _>>()?;
    Ok(Command::SetProps { id: id.to_owned(), props })
}

/// `info` 的 `props`；沒有時不列。
pub fn props_json(node: &SceneNode) -> Option<Value> {
    let list: Vec<Value> = node.props().iter().map(|p| json!({ "name": p.name, "value": p.value })).collect();
    (!list.is_empty()).then(|| list.into())
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::{Command, Session};

    #[test]
    fn props_are_set_listed_and_undone() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
        let props = json!([{ "name": "重量", "value": 12.5 }, { "name": "可拾取", "value": true }, { "name": "備註" }]);
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box", "as": "箱子" }),
            json!({ "op": "set_props", "id": "$箱子", "props": props }),
        ])
        .unwrap();
        let listed = |s: &Session| info_json(&s.doc, "in-memory")["objects"][0]["props"].clone();
        let want = json!([{ "name": "重量", "value": "12.5" }, { "name": "可拾取", "value": "true" }, { "name": "備註", "value": "" }]);
        assert_eq!(listed(&s), want);
        let id = s.doc.nodes[0].id().to_owned();
        for bad in [json!([{ "name": "", "value": "" }]), json!([{ "name": "a", "value": [1] }]), json!([{ "value": 1 }])] {
            assert!(run(&mut s, &[json!({ "op": "set_props", "id": id, "props": bad })]).is_err());
        }
        run(&mut s, &[json!({ "op": "set_props", "id": id, "props": [] })]).unwrap();
        assert_eq!(listed(&s), Value::Null);
        s.execute(Command::Undo).unwrap();
        assert_eq!(listed(&s), want);
    }
}
