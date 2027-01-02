//! `run`：依序執行一串 JSON 操作。全部成功才寫檔；任何一步失敗，檔案完全不變。
//! 失敗錯誤帶 op_index／op_name／field 與已完成步驟的 results，供代理修正重跑；
//! `--dry-run` 試跑成功時回傳附執行後的 info 摘要（不含 thread_presets 靜態表）。

use crate::args::RunArgs;
use crate::ops::{manage, Op};
use crate::project::{self, PROJECT_EXTS};
use crate::{Api, ApiError, ApiResult, Code};
use doc::{Doc, SceneNode};
use serde_json::{json, Value};
use session::Session;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) const MAX_OPS: usize = 1000;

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
        let BatchOutcome { results, aliases } =
            run_ops(&mut session, &mut self.kernel, &self.paths, &a.ops)?;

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

        let mut data = json!({
            "file": file,
            "out": out_display,
            "saved": saved,
            "results": results,
            "aliases": aliases,
        });
        if a.dry_run {
            // 試跑回執行後狀態摘要，讓代理一輪看結果、不必寫暫存檔再查；
            // thread_presets 是靜態表，摘要不附（正式 info 才有）
            let mut info = crate::info::info_json(&session.doc, &file);
            if let Some(map) = info.as_object_mut() {
                map.remove("thread_presets");
            }
            data["info"] = info;
        }
        Ok(data)
    }
}

/// 一批 ops 全部成功後的結果：每步 results 與 `as` 別名表。
/// 檔案導向 `Api::run` 與 in-memory 批次（`batch::run_batch`）共用。
pub(crate) struct BatchOutcome {
    pub results: Vec<Value>,
    pub aliases: BTreeMap<String, Vec<String>>,
}

/// 依序對 `session` 執行 ops（含 `$別名`／`$last` 解析與每步 diff）。
/// 任一步失敗即回傳帶 op_index／op_name／已完成 results 的錯誤；
/// 此時 session 可能已被前面步驟改動——需要全有全無的呼叫端
/// （檔案版靠不寫檔、in-memory 版靠 scratch session）自行保證回滾。
pub(crate) fn run_ops(
    session: &mut Session,
    kernel: &mut crate::Kernel,
    paths: &crate::Paths,
    ops: &[Value],
) -> Result<BatchOutcome, ApiError> {
    let mut aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut last_created: Vec<String> = Vec::new();
    let mut results = Vec::new();
    let was_open = session.doc.group_open();

    for (i, raw) in ops.iter().enumerate() {
        let raw_op_name = raw.get("op").and_then(Value::as_str).unwrap_or_default().to_owned();
        let step = match run_one(session, kernel, paths, raw, i, &aliases, &last_created) {
            Ok(step) => step,
            Err(e) => {
                return Err(e.at(i).with_op_name(raw_op_name).with_results(Value::Array(results)));
            }
        };
        if let Some(name) = step.alias {
            if step.created.is_empty() {
                return Err(ApiError::new(Code::Schema, "這個操作沒有新增物件，不能用 as")
                    .at(i)
                    .with_op_name(raw_op_name)
                    .with_field("as")
                    .with_results(Value::Array(results)));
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
    // 這一批自己打開的群組，做完就合起來
    if !was_open {
        session.doc.close_groups();
    }
    Ok(BatchOutcome { results, aliases })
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
        return Err(ApiError::new(Code::Schema, "操作必須是物件").with_field("op"));
    }
    let mut v = raw.clone();
    let alias = match v.as_object_mut().and_then(|m| m.remove("as")) {
        None => None,
        Some(Value::String(s)) if s == "last" => {
            return Err(ApiError::new(Code::Schema, "last 是保留字，不能用來當別名").with_field("as"));
        }
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(ApiError::new(Code::Schema, "as 必須是字串").with_field("as")),
    };
    resolve_aliases(&mut v, aliases, last_created)?;
    let op_name = v["op"].as_str().unwrap_or_default().to_owned();
    let op: Op = serde_json::from_value(v).map_err(|e| {
        let message = e.to_string();
        let mut err = ApiError::new(Code::Schema, message.clone());
        if let Some(field) = schema_field(&message) {
            err = err.with_field(field);
        }
        err
    })?;

    let before = snapshot(&session.doc);
    let message = manage::apply(session, kernel, paths, &op)?;
    let after = snapshot(&session.doc);
    let (mut created, removed, modified) = diff(&before, &after);
    if matches!(op, Op::SceneAdd { .. }) {
        // 別名要指向場景本身，複製過來的物件沿用原來的 id，不算新增
        created = vec![session.doc.scenes().active().to_owned()];
    }

    if matches!(op, Op::AddSection { .. }) {
        // 別名指向剖面本身，之後 edit_section 的 section 可以用 $別名
        created = session.doc.sections().last().map(|s| vec![s.id.clone()]).unwrap_or_default();
    }

    if matches!(op, Op::AddSheet { .. }) {
        // 別名指向圖紙本身，之後 edit_sheet／export_sheet 的 sheet 可以用 $別名
        created = session.doc.sheets().last().map(|s| vec![s.id.clone()]).unwrap_or_default();
    }

    if matches!(op, Op::AddOpening { .. } | Op::AddStorey { .. } | Op::AddComponent { .. }) {
        // 別名指向門窗或元件群組本身，裡面的子零件不算
        created.retain(|id| session.doc.get(id).is_some());
    }

    Ok(Step { op: op_name, message, alias, created, removed, modified })
}

/// 從 serde 的 schema 錯誤訊息擷取欄位名（`unknown field \`x\``／
/// `missing field \`x\``）；擷取不到回 None，錯誤仍帶完整 message。
fn schema_field(message: &str) -> Option<String> {
    for prefix in ["unknown field `", "missing field `"] {
        if let Some(rest) = message.split(prefix).nth(1) {
            if let Some(field) = rest.split('`').next() {
                if !field.is_empty() {
                    return Some(field.to_owned());
                }
            }
        }
    }
    None
}

/// 把 id 引用欄位的 `$名稱` 換成實際的 id：單值欄位是 `id`、`sketch`、`host`、`wall`、`section`、`sheet`、`storey`
/// 與所有以 `_id` 結尾的鍵名（`sketch_id`、`constraint_id`、`part_id`、
/// `spec_id`、`hole_id`、`assembly_id`、`instance_id`、`from_spec_id`…），
/// 陣列欄位是 `ids` 與所有以 `_ids` 結尾的鍵名。巢狀物件／陣列裡的同名鍵
/// 一併處理。`$last` 指最近一個有新增物件的操作。
///
/// 目前沒有「以 `_id` 結尾但不是 id 引用」的欄位；值不是 `$` 開頭的字串
/// 一律不動，所以一般 id、名稱等欄位不會被誤傷。
fn resolve_aliases(v: &mut Value, aliases: &BTreeMap<String, Vec<String>>, last: &[String]) -> Result<(), ApiError> {
    match v {
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                let single = matches!(key.as_str(), "id" | "sketch" | "host" | "wall" | "section" | "sheet" | "storey") || key.ends_with("_id");
                if single
                    && let Value::String(s) = val
                    && let Some(name) = s.strip_prefix('$')
                {
                    let ids = lookup(name, aliases, last)?;
                    if ids.len() != 1 {
                        return Err(ApiError::new(
                            Code::Ambiguous,
                            format!("別名 ${name} 對應到 {} 個物件，這裡只能用一個", ids.len()),
                        ));
                    }
                    *s = ids[0].clone();
                    continue;
                }
                if (key == "ids" || key.ends_with("_ids"))
                    && let Value::Array(arr) = val
                {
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
                    continue;
                }
                resolve_aliases(val, aliases, last)?;
            }
            Ok(())
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                resolve_aliases(item, aliases, last)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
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

/// 文件的快照：節點的文件順序（遞迴，含群組內的物件）與各 id 的內容，
/// 外加非節點的新增 id（場景 id、零件庫 part_id、孔規格 id、孔 id、約束 id）。
///
/// 非節點 id 只進 `created`（讓 `as` 別名能綁、後續操作能用 `$別名` 引用），
/// 不進 `removed`／`modified`，那兩個維持「場景節點」的語義不變。
/// 內部鍵帶 owner（孔帶所屬 instance、約束帶所屬草圖）：約束 id 是每張草圖
/// 各自的命名空間，兩張草圖都有 `c_1` 時，新加的那條仍要能被 diff 抓到。
pub(crate) struct Snapshot {
    /// (場景 id, 節點 id)：複製出來的場景物件 id 相同，要分開記。
    order: Vec<(String, String)>,
    map: HashMap<(String, String), SceneNode>,
    /// (內部鍵, 對外 id)，依文件順序：零件庫、孔規格、再走節點樹的孔／約束。
    extra_order: Vec<(String, String)>,
    extra: HashSet<String>,
}

impl Snapshot {
    fn push_extra(&mut self, key: String, id: &str) {
        if self.extra.insert(key.clone()) {
            self.extra_order.push((key, id.to_owned()));
        }
    }
}

pub(crate) fn snapshot(doc: &Doc) -> Snapshot {
    fn walk(scene: &str, n: &SceneNode, snap: &mut Snapshot) {
        let key = (scene.to_owned(), n.id().to_owned());
        snap.order.push(key.clone());
        snap.map.insert(key, n.clone());
        match n {
            SceneNode::Group(g) => {
                for c in &g.children {
                    walk(scene, c, snap);
                }
            }
            SceneNode::Sketch(sk) => {
                for c in &sk.constraints {
                    snap.push_extra(format!("constraint\0{scene}\0{}\0{}", sk.id, c.id()), c.id());
                }
            }
            SceneNode::Assembly(a) => {
                for inst in &a.instances {
                    for h in &inst.holes {
                        snap.push_extra(format!("hole\0{scene}\0{}\0{}", inst.id, h.id), &h.id);
                    }
                    for h in &inst.shared_holes {
                        snap.push_extra(format!("shole\0{scene}\0{}\0{}", inst.id, h.id), &h.id);
                    }
                }
            }
            SceneNode::Instance(i) => {
                for h in &i.holes {
                    snap.push_extra(format!("hole\0{scene}\0{}\0{}", i.id, h.id), &h.id);
                }
                for h in &i.shared_holes {
                    snap.push_extra(format!("shole\0{scene}\0{}\0{}", i.id, h.id), &h.id);
                }
            }
            SceneNode::Solid(sol) => {
                for h in &sol.holes {
                    snap.push_extra(format!("hole\0{scene}\0{}\0{}", sol.id, h.id), &h.id);
                }
                for h in &sol.shared_holes {
                    snap.push_extra(format!("shole\0{scene}\0{}\0{}", sol.id, h.id), &h.id);
                }
            }
        }
    }
    let mut snap = Snapshot {
        order: Vec::new(),
        map: HashMap::new(),
        extra_order: Vec::new(),
        extra: HashSet::new(),
    };
    for p in &doc.part_library.parts {
        snap.push_extra(format!("part\0{}", p.part_id), &p.part_id);
    }
    for s in &doc.hole_specs {
        snap.push_extra(format!("spec\0{}", s.id), &s.id);
    }
    for h in &doc.part_library.shared_holes {
        snap.push_extra(format!("shared\0{}", h.id), &h.id);
    }
    // 打開群組不算改了物件
    let doc = &*doc.closed();
    for v in doc.scene_views() {
        let scene = v.id;
        snap.push_extra(format!("scene\0{scene}"), scene);
        for a in v.annotations {
            snap.push_extra(format!("annotation\0{scene}\0{}", a.id), &a.id);
        }
        for n in &v.interact.nodes {
            snap.push_extra(format!("node\0{scene}\0{}", n.id), &n.id);
        }
        for c in v.anim_clips {
            snap.push_extra(format!("clip\0{scene}\0{}", c.id), &c.id);
            for a in &c.actions {
                snap.push_extra(format!("act\0{scene}\0{}\0{}", c.id, a.id), &a.id);
            }
        }
        for n in v.nodes {
            walk(scene, n, &mut snap);
        }
    }
    snap
}

/// 執行前後快照的差異：`created` 是新節點加上新產生的 part／spec／hole／
/// constraint id（同一個 id 字串只出現一次）；`removed`／`modified` 只看節點。
pub(crate) fn diff(before: &Snapshot, after: &Snapshot) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut seen: HashSet<String> = HashSet::new();
    let created: Vec<String> = after
        .order
        .iter()
        .filter(|key| !before.map.contains_key(*key))
        .map(|key| &key.1)
        .chain(
            after
                .extra_order
                .iter()
                .filter(|(key, _)| !before.extra.contains(key))
                .map(|(_, id)| id),
        )
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect();
    let removed: Vec<String> =
        before.order.iter().filter(|key| !after.map.contains_key(*key)).map(|key| key.1.clone()).collect();
    let mut changed: HashSet<&String> = HashSet::new();
    let modified: Vec<String> = after
        .order
        .iter()
        .filter(|key| match (before.map.get(*key), after.map.get(*key)) {
            (Some(b), Some(a)) => b != a,
            _ => false,
        })
        // 共用模型在好幾個場景一起變，只回報一次
        .filter(|key| changed.insert(&key.1))
        .map(|key| key.1.clone())
        .collect();
    (created, removed, modified)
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
        assert_eq!(err.op_name.as_deref(), Some("translate"));
        // 失敗附已完成步驟的 results（第一步 add_prim 已完成）
        let done = err.results.as_ref().unwrap().as_array().unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0]["op"], "add_prim");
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
        assert_eq!(err.op_name.as_deref(), Some("translate"));
        assert_eq!(err.field.as_deref(), Some("delat"));
        assert_eq!(err.results.as_ref().unwrap().as_array().unwrap().len(), 0);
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
        // dry-run 附執行後 info 摘要：看得到試跑新增的物件，不附靜態規格表
        assert_eq!(v["info"]["objects"].as_array().unwrap().len(), 1);
        assert_eq!(v["info"]["units"], "mm");
        assert!(v["info"].get("thread_presets").is_none());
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
    #[test]
    fn 別名替換涵蓋所有_id_結尾欄位與巢狀物件() {
        let mut aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
        aliases.insert("s".into(), vec!["sketch_1".into()]);
        aliases.insert("c".into(), vec!["c_1".into()]);
        aliases.insert("spec".into(), vec!["spec_1".into()]);
        aliases.insert("many".into(), vec!["a_1".into(), "a_2".into()]);
        let mut v = json!({
            "op": "set_constraint_enabled",
            "sketch_id": "$s",
            "constraint_id": "$c",
            "wall": "$s",
            "from_spec_id": "$spec",
            "ids": ["$many", "keep"],
            "instance_ids": ["$s"],
            "nested": {"spec_id": "$spec", "name": "$s"},
            "name": "$s",
            "plain_id": "not-an-alias"
        });
        resolve_aliases(&mut v, &aliases, &["last_1".to_owned()]).unwrap();
        assert_eq!(v["sketch_id"], "sketch_1");
        assert_eq!(v["constraint_id"], "c_1");
        assert_eq!(v["wall"], "sketch_1");
        assert_eq!(v["from_spec_id"], "spec_1");
        assert_eq!(v["ids"], json!(["a_1", "a_2", "keep"]));
        assert_eq!(v["instance_ids"], json!(["sketch_1"]));
        assert_eq!(v["nested"]["spec_id"], "spec_1");
        // 非 id 欄位與非 $ 開頭的值不動
        assert_eq!(v["nested"]["name"], "$s");
        assert_eq!(v["name"], "$s");
        assert_eq!(v["plain_id"], "not-an-alias");
        // $last 在 *_id 欄位也可用
        let mut v = json!({"hole_id": "$last"});
        resolve_aliases(&mut v, &aliases, &["hole_9".to_owned()]).unwrap();
        assert_eq!(v["hole_id"], "hole_9");
        // 別名對應多個物件時單值欄位回 Ambiguous
        let mut v = json!({"part_id": "$many"});
        assert_eq!(resolve_aliases(&mut v, &aliases, &[]).unwrap_err().code, Code::Ambiguous);
    }

    #[test]
    fn 快照_diff_新_part_spec_hole_constraint_進_created_不進_removed() {
        use doc::{
            AssemblyInstance, AssemblyNode, HoleFeature, HoleSpec, InstanceNode, PartLibraryEntry,
            SketchNode,
        };
        use geom::{SketchConstraint, SketchEntity, Transform};

        let hole = |id: &str| HoleFeature {
            id: id.into(),
            position: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
            spec_id: "spec_1".into(),
            depth_override: None,
        };
        let mut doc = Doc::default();
        doc.part_library.parts.push(PartLibraryEntry {
            part_id: "part_1".into(),
            name: "零件".into(),
            source_name: "a.step".into(),
            source_step_hash: "h".into(),
            source_step_path: None,
            proto_id: 0,
            data: String::new(),
            color: None,
            holes: Vec::new(),
            shared_holes: Vec::new(),
        });
        doc.hole_specs.push(HoleSpec {
            id: "spec_1".into(),
            name: "M6".into(),
            diameter: 6.0,
            thread: None,
            pitch: None,
            depth: None,
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        });
        doc.nodes = vec![
            SceneNode::Instance(InstanceNode {
                mark: Default::default(),
                id: "inst_1".into(),
                name: "實例".into(),
                auto: None,
                t: Transform::default(),
                part_id: "part_1".into(),
                color: None,
                hidden: false,
                holes: vec![hole("hole_1")],
                shared_holes: Vec::new(),
                explode_dir: None,
                explode_dist: None,
                props: Vec::new(),
            }),
            SceneNode::Assembly(AssemblyNode {
                mark: Default::default(),
                id: "asm_1".into(),
                name: "組裝".into(),
                auto: None,
                t: Transform::default(),
                source_name: "a.step".into(),
                source_hash: "h".into(),
                source_path: None,
                data: String::new(),
                protos: Vec::new(),
                instances: vec![AssemblyInstance {
                    id: "ai_1".into(),
                    proto_id: 0,
                    matrix: [0.0; 16],
                    name: None,
                    parent: None,
                    color: None,
                    hidden: false,
                    part_id: None,
                    holes: vec![hole("hole_2")],
                    shared_holes: Vec::new(),
                    explode_dir: None,
                    explode_dist: None,
                }],
                hidden: false,
                props: Vec::new(),
            }),
            SceneNode::Sketch(SketchNode {
                mark: Default::default(),
                id: "sketch_1".into(),
                name: "草圖".into(),
                auto: None,
                t: Transform::default(),
                entities: vec![SketchEntity::Line { id: "e_1".into(), a: [0.0, 0.0], b: [1.0, 0.0] }],
                constraints: vec![SketchConstraint::Horizontal {
                    id: "c_1".into(),
                    line: "e_1".into(),
                    enabled: true,
                }],
                face_contours: None,
                split: false,
                on_face: None,
                fills: Vec::new(),
                host_id: None,
                hidden: false,
            }),
        ];

        let empty = snapshot(&Doc::default());
        let full = snapshot(&doc);
        let (created, removed, modified) = diff(&empty, &full);
        assert_eq!(
            created,
            vec!["inst_1", "asm_1", "sketch_1", "part_1", "spec_1", "hole_1", "hole_2", "c_1"]
        );
        assert!(removed.is_empty() && modified.is_empty());

        // 反向：removed 只含節點，part/spec/hole/constraint 不污染 removed/modified
        let (created, removed, modified) = diff(&full, &empty);
        assert!(created.is_empty());
        assert_eq!(removed, vec!["inst_1", "asm_1", "sketch_1"]);
        assert!(modified.is_empty());
    }

    #[test]
    fn add_constraint_的_created_可用_last_引用() {
        let dir = test_dir("run-constraint-last");
        new_project(&dir, "p.d123");
        let ops = vec![
            json!({"op": "add_sketch", "entities": [{"type": "line", "a": [0, 0], "b": [10, 0]}], "as": "s"}),
            json!({"op": "add_constraint", "sketch_id": "$s",
                   "constraint": {"type": "horizontal", "line": "e_1"}}),
            json!({"op": "set_constraint_enabled", "sketch_id": "$s", "constraint_id": "$last", "enabled": false}),
            json!({"op": "remove_constraint", "sketch_id": "$s", "constraint_id": "$last"}),
        ];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        let v = api(&dir).run(&a).unwrap();
        assert_eq!(v["results"][1]["created"], json!(["c_1"]));
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let sk = match &loaded.session.doc.nodes[0] {
            SceneNode::Sketch(sk) => sk,
            other => panic!("應是草圖，實際 {other:?}"),
        };
        assert!(sk.constraints.is_empty());
    }

    #[test]
    fn sketch_smart_scale_op_縮放草圖與_info_size() {
        let dir = test_dir("run-sketch-smart-scale");
        new_project(&dir, "p.d123");
        let ops = vec![
            json!({"op": "add_sketch", "entities": [
                {"type": "line", "a": [0, 0], "b": [20, 0]},
                {"type": "circle", "c": [10, 5], "r": 2}
            ], "as": "s"}),
            json!({"op": "sketch_smart_scale", "sketch_id": "$s", "factor": [2, 0.5], "offset": [-20, 0]}),
        ];
        let mut a = run_args("p.d123", ops);
        a.out = Some("out.d123".into());
        api(&dir).run(&a).unwrap();
        let info = api(&dir).info(&crate::args::InfoArgs { file: "out.d123".into() }).unwrap();
        // 寬：線 0..20 → -20..20；圓心 x=0、rx=4，外框寬 40
        // 高：圓心 y=2.5、ry=1，外框高 3.5（線在 y=0）
        assert_eq!(info["objects"][0]["size"], json!([40.0, 3.5]));
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "out.d123").unwrap();
        let sk = match &loaded.session.doc.nodes[0] {
            SceneNode::Sketch(sk) => sk,
            other => panic!("應是草圖，實際 {other:?}"),
        };
        assert!(matches!(&sk.entities[1], geom::SketchEntity::Ellipse { rx, ry, .. } if *rx == 4.0 && *ry == 1.0));
    }

}
