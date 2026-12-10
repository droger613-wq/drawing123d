//! `run`：依序執行一串 JSON 操作。全部成功才寫檔；任何一步失敗，檔案完全不變。

use crate::args::RunArgs;
use crate::ops::{manage, Op};
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiError, ApiResult, Code};
use doc::{Doc, SceneNode};
use serde_json::{json, Value};
use session::Session;
use std::collections::{BTreeMap, HashMap};

const MAX_OPS: usize = 1000;

impl Api {
    pub fn run(&mut self, a: &RunArgs) -> ApiResult {
        let modes = [a.out.is_some(), a.in_place, a.dry_run].iter().filter(|x| **x).count();
        if modes != 1 {
            return Err(ApiError::new(Code::Usage, "請指定 out、in_place、dry_run 其中一個"));
        }
        if a.ops.is_empty() || a.ops.len() > MAX_OPS {
            return Err(ApiError::new(Code::Schema, format!("操作數量需在 1 到 {MAX_OPS} 之間")));
        }
        let loaded = project::load(&self.paths, &a.file)?;
        // 寫入路徑在做任何操作前就檢查，避免全部做完才發現寫不出去
        let out_path = match &a.out {
            Some(out) => Some(self.paths.output(out, &PROJECT_EXTS, a.force)?),
            None => None,
        };

        let mut session = loaded.session;
        let mut aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut last_created: Vec<String> = Vec::new();
        let mut results = Vec::new();

        for (i, raw) in a.ops.iter().enumerate() {
            let step = run_one(&mut session, &mut self.kernel, &self.paths, raw, i, &aliases, &last_created)
                .map_err(|e| e.at(i))?;
            if let Some(name) = step.alias {
                if step.created.is_empty() {
                    return Err(ApiError::new(Code::Schema, "這個操作沒有新增物件，不能用 as").at(i));
                }
                aliases.insert(name, step.created.clone());
            }
            if !step.created.is_empty() {
                last_created = step.created.clone();
            }
            results.push(json!({
                "index": i,
                "op": step.op,
                "message": step.message,
                "created": step.created,
                "removed": step.removed,
                "modified": step.modified,
            }));
        }

        let file = loaded.path.display().to_string();
        let out_display = out_path.as_ref().map(|p| p.display().to_string());
        let saved = if a.dry_run {
            false
        } else if let Some(out) = &out_path {
            project::save(&session, out)?;
            true
        } else {
            // 原地存檔前確認原檔沒被別人改過；先留一份 .bak 再寫
            let current = std::fs::read(&loaded.path)
                .map_err(|e| ApiError::new(Code::Io, format!("讀取 {file} 失敗：{e}")))?;
            if geom::hash_bytes(&current) != loaded.hash {
                return Err(ApiError::new(Code::Conflict, "原檔在讀入後已被改動，未寫入")
                    .with_hint("請用 out 另存新檔，或重新執行"));
            }
            let mut bak = loaded.path.as_os_str().to_owned();
            bak.push(".bak");
            std::fs::copy(&loaded.path, &bak)
                .map_err(|e| ApiError::new(Code::Io, format!("建立備份失敗：{e}")))?;
            project::save(&session, &loaded.path)?;
            true
        };

        Ok(json!({
            "file": file,
            "out": out_display,
            "saved": saved,
            "results": results,
            "aliases": aliases,
        }))
    }
}

struct Step {
    op: String,
    message: String,
    alias: Option<String>,
    created: Vec<String>,
    removed: Vec<String>,
    modified: Vec<String>,
}

fn run_one(
    session: &mut Session,
    kernel: &mut crate::Kernel,
    paths: &crate::Paths,
    raw: &Value,
    _index: usize,
    aliases: &BTreeMap<String, Vec<String>>,
    last_created: &[String],
) -> Result<Step, ApiError> {
    if !raw.is_object() {
        return Err(ApiError::new(Code::Schema, "操作必須是物件"));
    }
    let mut v = raw.clone();
    let alias = match v.as_object_mut().and_then(|m| m.remove("as")) {
        None => None,
        Some(Value::String(s)) if s == "last" => {
            return Err(ApiError::new(Code::Schema, "last 是保留字，不能用來當別名"));
        }
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(ApiError::new(Code::Schema, "as 必須是字串")),
    };
    resolve_aliases(&mut v, aliases, last_created)?;
    let op_name = v["op"].as_str().unwrap_or_default().to_owned();
    let op: Op = serde_json::from_value(v).map_err(|e| ApiError::new(Code::Schema, e.to_string()))?;

    let before = snapshot(&session.doc);
    let message = manage::apply(session, kernel, paths, &op)?;
    let after = snapshot(&session.doc);

    let created: Vec<String> = after.order.iter().filter(|id| !before.map.contains_key(*id)).cloned().collect();
    let removed: Vec<String> = before.order.iter().filter(|id| !after.map.contains_key(*id)).cloned().collect();
    let modified: Vec<String> = after
        .order
        .iter()
        .filter(|id| match (before.map.get(*id), after.map.get(*id)) {
            (Some(b), Some(a)) => b != a,
            _ => false,
        })
        .cloned()
        .collect();

    Ok(Step { op: op_name, message, alias, created, removed, modified })
}

/// 把 `id`、`sketch`、`host` 的 `$名稱`，以及 `ids` 陣列裡的 `$名稱`，換成實際的 id。
/// `$last` 指最近一個有新增物件的操作。
fn resolve_aliases(v: &mut Value, aliases: &BTreeMap<String, Vec<String>>, last: &[String]) -> Result<(), ApiError> {
    let Some(map) = v.as_object_mut() else { return Ok(()) };
    for (key, val) in map.iter_mut() {
        match key.as_str() {
            "id" | "sketch" | "host" => {
                if let Value::String(s) = val
                    && let Some(name) = s.strip_prefix('$')
                {
                    let ids = lookup(name, aliases, last)?;
                    if ids.len() != 1 {
                        return Err(ApiError::new(Code::Ambiguous, format!("別名 ${name} 對應到 {} 個物件，這裡只能用一個", ids.len())));
                    }
                    *s = ids[0].clone();
                }
            }
            "ids" => {
                if let Value::Array(arr) = val {
                    let mut out = Vec::new();
                    for item in arr.drain(..) {
                        match item {
                            Value::String(s) if s.starts_with('$') => {
                                out.extend(lookup(&s[1..], aliases, last)?.into_iter().map(Value::String));
                            }
                            other => out.push(other),
                        }
                    }
                    *arr = out;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn lookup(name: &str, aliases: &BTreeMap<String, Vec<String>>, last: &[String]) -> Result<Vec<String>, ApiError> {
    if name == "last" {
        if last.is_empty() {
            return Err(ApiError::new(Code::NotFound, "目前沒有可用的 $last"));
        }
        return Ok(last.to_vec());
    }
    aliases
        .get(name)
        .cloned()
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到別名：${name}")))
}

/// 文件的快照：節點的文件順序（遞迴，含群組內的物件）與各 id 的內容。
struct Snapshot {
    order: Vec<String>,
    map: HashMap<String, SceneNode>,
}

fn snapshot(doc: &Doc) -> Snapshot {
    fn walk(n: &SceneNode, snap: &mut Snapshot) {
        snap.order.push(n.id().to_owned());
        snap.map.insert(n.id().to_owned(), n.clone());
        if let SceneNode::Group(g) = n {
            for c in &g.children {
                walk(c, snap);
            }
        }
    }
    let mut snap = Snapshot { order: Vec::new(), map: HashMap::new() };
    for n in &doc.nodes {
        walk(n, &mut snap);
    }
    snap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_dir, Paths};
    use std::path::Path;

    fn api(dir: &Path) -> Api {
        Api::new(Paths::rooted(dir).unwrap())
    }

    fn new_project(dir: &Path, name: &str) {
        project::save(&Session::default(), &dir.join(name)).unwrap();
    }

    fn run_args(file: &str, ops: Vec<Value>) -> RunArgs {
        RunArgs { file: file.into(), ops, ..Default::default() }
    }

    #[test]
    fn add_prim_as_別名_再_translate_存到_out() {
        let dir = test_dir("run-alias");
        new_project(&dir, "p.d123");
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": "plate"}),
            json!({"op": "translate", "ids": ["$plate"], "delta": [5, 0, 0]}),
        ];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let v = api(&dir).run(&a).unwrap();
        assert_eq!(v["saved"], true);
        let id = v["aliases"]["plate"][0].as_str().unwrap().to_owned();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let p = loaded.session.doc.find(&id).unwrap().transform().p;
        assert!((p[0] - 5.0).abs() < 1e-9, "x 應為 5，實際 {p:?}");
    }

    #[test]
    fn 第二步找不到物件時不寫出檔案() {
        let dir = test_dir("run-atomic");
        new_project(&dir, "p.d123");
        let ops = vec![
            json!({"op": "add_prim", "kind": "box"}),
            json!({"op": "translate", "ids": ["nope"], "delta": [1, 0, 0]}),
        ];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let err = api(&dir).run(&a).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert_eq!(err.op_index, Some(1));
        assert!(!dir.join("out.d123").exists());
    }

    #[test]
    fn 打錯欄位名回傳_schema() {
        let dir = test_dir("run-schema");
        new_project(&dir, "p.d123");
        let ops = vec![json!({"op": "translate", "ids": ["x"], "delat": [1, 0, 0]})];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let err = api(&dir).run(&a).unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }

    #[test]
    fn dry_run_不寫檔且原檔位元組不變() {
        let dir = test_dir("run-dry");
        new_project(&dir, "p.d123");
        let before = std::fs::read(dir.join("p.d123")).unwrap();
        let mut a = run_args("p.d123", vec![json!({"op": "add_prim", "kind": "box"})]);
        a.dry_run = true;
        let v = api(&dir).run(&a).unwrap();
        assert_eq!(v["saved"], false);
        assert_eq!(std::fs::read(dir.join("p.d123")).unwrap(), before);
    }

    #[test]
    fn in_place_產生_bak_內容等於修改前() {
        let dir = test_dir("run-inplace");
        new_project(&dir, "p.d123");
        let before = std::fs::read(dir.join("p.d123")).unwrap();
        let mut a = run_args("p.d123", vec![json!({"op": "add_prim", "kind": "box"})]);
        a.in_place = true;
        api(&dir).run(&a).unwrap();
        assert_eq!(std::fs::read(dir.join("p.d123.bak")).unwrap(), before);
        let now = project::load(&Paths::rooted(&dir).unwrap(), "p.d123").unwrap();
        assert_eq!(now.session.doc.nodes.len(), 1);
    }

    #[test]
    fn 加方塊再_undo_文件是空的() {
        let dir = test_dir("run-undo");
        new_project(&dir, "p.d123");
        let ops = vec![json!({"op": "add_prim", "kind": "box"}), json!({"op": "undo"})];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        api(&dir).run(&a).unwrap();
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        assert!(loaded.session.doc.nodes.is_empty());
    }

    #[test]
    fn 對非群組執行_ungroup_回傳_op() {
        let dir = test_dir("run-ungroup");
        new_project(&dir, "p.d123");
        let ops = vec![
            json!({"op": "add_prim", "kind": "box", "as": "b"}),
            json!({"op": "ungroup", "id": "$b"}),
        ];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let err = api(&dir).run(&a).unwrap_err();
        assert_eq!(err.code, Code::Op);
    }

    #[test]
    fn add_prim_參數名稱錯誤回傳_schema() {
        let dir = test_dir("run-params");
        new_project(&dir, "p.d123");
        let ops = vec![json!({"op": "add_prim", "kind": "box", "params": {"x": 1}})];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let err = api(&dir).run(&a).unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }
}
