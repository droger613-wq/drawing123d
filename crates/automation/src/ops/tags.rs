//! 標記：物件的分類，可以整類關掉顯示。用名稱或 id 指定。

use super::check::{require_any, run_checked};
use crate::{ApiError, Code, Kernel};
use doc::Doc;
use serde_json::{Value, json};
use session::{Command, Session};

/// `info` 的 `tags`。
pub fn tags_json(doc: &Doc) -> Value {
    doc.tags.iter().map(|t| json!({ "id": t.id, "name": t.name, "hidden": t.hidden })).collect()
}

fn find(doc: &Doc, tag: &str) -> Option<String> {
    let tag = tag.trim();
    doc.tags.iter().find(|t| t.id == tag || t.name == tag).map(|t| t.id.clone())
}

pub fn set(session: &mut Session, kernel: &mut Kernel, ids: &[String], tag: &str) -> Result<String, ApiError> {
    ids.iter().try_for_each(|id| require_any(&session.doc, id))?;
    let ids = ids.to_vec();
    let known = find(&session.doc, tag);
    let cmd = if known.is_some() || tag.trim().is_empty() {
        Command::AssignTag { ids, tag: known }
    } else {
        Command::AddTag { name: tag.to_owned(), ids }
    };
    run_checked(session, kernel, cmd)
}

pub fn edit(
    session: &mut Session,
    kernel: &mut Kernel,
    tag: &str,
    name: Option<&str>,
    hidden: Option<bool>,
    delete: bool,
) -> Result<String, ApiError> {
    let id = find(&session.doc, tag)
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到標記：{tag}")).with_hint("先用 info 查 tags"))?;
    if delete == (name.is_some() || hidden.is_some()) {
        let what = "name、hidden 至少給一個；delete 要單獨用";
        return Err(ApiError::new(Code::Schema, what));
    }
    if delete {
        return run_checked(session, kernel, Command::DeleteTag { id });
    }
    let mut msg = String::new();
    if let Some(name) = name {
        msg = run_checked(session, kernel, Command::RenameTag { id: id.clone(), name: name.to_owned() })?;
    }
    if let Some(hidden) = hidden {
        msg = run_checked(session, kernel, Command::SetTagHidden { id, hidden })?;
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use crate::info::info_json;
    use crate::{Api, BatchOptions, Paths};
    use serde_json::{Value, json};
    use session::Session;

    #[test]
    fn tags_and_locks_from_the_command_line() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let mut run = |s: &mut Session, ops: &[Value]| api.run_batch(s, ops, &BatchOptions::default());
        run(&mut s, &[
            json!({ "op": "add_prim", "kind": "box", "as": "a" }),
            json!({ "op": "add_prim", "kind": "box", "as": "b" }),
            json!({ "op": "set_tag", "ids": ["$a"], "tag": "牆" }),
            json!({ "op": "set_tag", "ids": ["$b"], "tag": "牆" }),
            json!({ "op": "edit_tag", "tag": "牆", "name": "外牆", "hidden": true }),
            json!({ "op": "set_tag", "ids": ["$b"] }),
            json!({ "op": "set_locked", "ids": ["$b"], "locked": true }),
        ])
        .unwrap();
        let info = info_json(&s.doc, "x");
        assert_eq!(info["tags"].as_array().unwrap().len(), 1, "同名用同一個");
        assert_eq!(info["tags"][0]["name"], "外牆");
        let (a, b) = (&info["objects"][0], &info["objects"][1]);
        assert_eq!((&a["tag"], &a["hidden"]), (&info["tags"][0]["id"], &json!(true)));
        assert_eq!((&b["tag"], &b["hidden"], &b["locked"]), (&Value::Null, &json!(false), &json!(true)));

        let b = b["id"].clone();
        for bad in [
            json!({ "op": "translate", "ids": [b], "delta": [1, 0, 0] }),
            json!({ "op": "edit_tag", "tag": "門", "hidden": true }),
            json!({ "op": "edit_tag", "tag": "外牆" }),
            json!({ "op": "edit_tag", "tag": "外牆", "hidden": true, "delete": true }),
        ] {
            assert!(run(&mut s, &[bad]).is_err());
        }
        run(&mut s, &[json!({ "op": "edit_tag", "tag": "外牆", "delete": true })]).unwrap();
        assert_eq!(s.doc.flatten(false).len(), 2);
    }

    #[test]
    fn editing_inside_a_group_from_the_command_line() {
        let mut api = Api::new(Paths::unrestricted());
        let mut s = Session::default();
        let out = api
            .run_batch(&mut s, &[
                json!({ "op": "add_prim", "kind": "box", "as": "a" }),
                json!({ "op": "add_prim", "kind": "box", "pos": [40, 0, 0], "as": "b" }),
                json!({ "op": "group", "ids": ["$a", "$b"], "as": "g" }),
                json!({ "op": "open_group", "id": "$g" }),
                json!({ "op": "translate", "ids": ["$a"], "delta": [0, 7, 0] }),
                json!({ "op": "add_prim", "kind": "sphere", "as": "c" }),
            ], &BatchOptions::default())
            .unwrap();
        assert!(!s.doc.group_open(), "整批做完就合起來");
        assert_eq!(out["results"][3]["created"], json!([]), "打開群組沒有新增東西");
        let objects = info_json(&s.doc, "x")["objects"].clone();
        assert_eq!(objects.as_array().unwrap().len(), 1);
        assert_eq!(objects[0]["children"].as_array().unwrap().len(), 3);
        let a = s.doc.world_of(out["aliases"]["a"][0].as_str().unwrap()).unwrap();
        assert!((a.w_axis.y - 7.0).abs() < 1e-9);
        assert!(api.run_batch(&mut s, &[json!({ "op": "close_group" })], &BatchOptions::default()).is_err());
    }
}
