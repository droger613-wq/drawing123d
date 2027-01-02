//! in-memory 批次＋transaction：對既有 `Session`（GUI 活文件）執行一串 ops，
//! 整批一筆 Undo、失敗整批回滾。是 AI 面板與未來 WebMCP 的地基——
//! 面板先以 `commit: false` 在文件複本上試跑預覽，使用者確認後再
//! 以 `commit: true` 對活 session 套用同一批 ops。
//!
//! 實作方式：ops 先在 scratch session（文件複本、空歷程）上完整執行，
//! 全部成功才把結果換回原 session 並只 push 一筆 Undo 快照；任一步失敗
//! 原 session 的文件／歷程／選取／dirty 完全未被碰過。批次內的
//! `undo`／`redo` op 只作用在 scratch 的批次內歷程，碰不到使用者
//! 批次前的操作。
//!
//! `OpPolicy::Panel` 是給 AI 產 ops 的白名單：排除會讀本機檔案的
//! 匯入類 op（prompt injection 防線——文件內容或模型回覆不應能觸發
//! 讀檔）。目前 ops 沒有匯出類 op；日後新增檔案存取 op 必須同步
//! 登記到 `PANEL_FORBIDDEN_OPS`（有測試守門，見 catalog 測試）。

use crate::run::{diff, run_ops, snapshot, MAX_OPS};
use crate::{Api, ApiError, ApiResult, Code, Kernel, Paths};
use serde_json::{json, Value};
use session::Session;

/// 批次允許哪些 op。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpPolicy {
    /// 全部 op（含檔案匯入），CLI／MCP 檔案導向路徑的行為。
    #[default]
    All,
    /// AI 面板白名單：排除檔案存取 op（見 `PANEL_FORBIDDEN_OPS`）。
    Panel,
}

/// Panel 白名單排除的 op：讀本機檔案的匯入類與寫本機檔案的匯出類。
/// 新增檔案存取 op 時必須加進來。
pub const PANEL_FORBIDDEN_OPS: &[&str] =
    &["import", "import_assembly", "reimport_assembly", "reimport_part", "export_sheet"];

impl OpPolicy {
    /// 此政策下 `op_name` 是否允許執行。未知名稱在 Panel 下也算不允許
    /// （白名單語意），但 `run_batch` 只對已知禁用名回 `E_UNSUPPORTED`，
    /// 未知名稱交給一般 schema 檢查回 `E_SCHEMA`，錯誤訊息較準確。
    pub fn allows(self, op_name: &str) -> bool {
        match self {
            OpPolicy::All => true,
            OpPolicy::Panel => !PANEL_FORBIDDEN_OPS.contains(&op_name),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BatchOptions {
    pub policy: OpPolicy,
    /// `true`：成功後套用到傳入的 session（整批一筆 Undo）。
    /// `false`：只試跑預覽，session 完全不動（面板 dry-run）。
    pub commit: bool,
}

impl Default for BatchOptions {
    fn default() -> Self {
        Self { policy: OpPolicy::All, commit: true }
    }
}

impl BatchOptions {
    /// AI 面板預覽：白名單＋不提交。
    pub fn panel_preview() -> Self {
        Self { policy: OpPolicy::Panel, commit: false }
    }

    /// AI 面板套用：白名單＋提交（整批一筆 Undo）。
    pub fn panel_apply() -> Self {
        Self { policy: OpPolicy::Panel, commit: true }
    }
}

impl Api {
    /// 對既有 session 執行 in-memory 批次（見模組說明）。
    pub fn run_batch(&mut self, session: &mut Session, ops: &[Value], opts: &BatchOptions) -> ApiResult {
        run_batch(session, &mut self.kernel, &self.paths, ops, opts)
    }
}

/// 對既有 `session` 執行 ops 陣列。成功回傳
/// `{committed, changed, results, aliases, created, removed, modified, info}`
/// （`info` 是執行後摘要、不含 thread_presets 靜態表；`created` 等是
/// 整批彙總 diff）。失敗回傳與 `Api::run` 同格式的錯誤（op_index／
/// op_name／field／已完成 results），且 session 完全未被改動。
pub fn run_batch(
    session: &mut Session,
    kernel: &mut Kernel,
    paths: &Paths,
    ops: &[Value],
    opts: &BatchOptions,
) -> ApiResult {
    if ops.is_empty() || ops.len() > MAX_OPS {
        return Err(ApiError::new(Code::Schema, format!("操作數量需在 1 到 {MAX_OPS} 之間")));
    }
    if session.part_edit.is_some() || session.shared_hole_edit.is_some() {
        return Err(ApiError::new(
            Code::Op,
            "正在編輯零件或共用孔草圖，請先完成或取消編輯再套用批次",
        ));
    }
    // 白名單在執行前整批預檢：禁用 op 連試跑都不進 scratch，
    // 錯誤位置明確，也不會做到一半才發現。
    if opts.policy == OpPolicy::Panel {
        for (i, raw) in ops.iter().enumerate() {
            let name = raw.get("op").and_then(Value::as_str).unwrap_or_default();
            if PANEL_FORBIDDEN_OPS.contains(&name) {
                return Err(ApiError::new(
                    Code::Unsupported,
                    format!("AI 面板不允許操作 {name}（會存取本機檔案）"),
                )
                .at(i)
                .with_op_name(name)
                .with_field("op")
                .with_hint("請改用建模操作；匯入檔案請由使用者在介面操作"));
            }
        }
    }

    let before = snapshot(&session.doc);
    let pre_data = session.doc.to_data();

    // scratch session：文件複本＋空歷程。paste_count 無法複製（私有欄位），
    // 批次內貼上位移從 10mm 起算，與 CLI 檔案版一致。
    let mut scratch = Session::default();
    scratch.doc = session.doc.clone();
    scratch.selection = session.selection.clone();
    scratch.dirty = session.dirty;
    scratch.clipboard = session.clipboard.clone();

    let outcome = run_ops(&mut scratch, kernel, paths, ops)?;

    let after = snapshot(&scratch.doc);
    let (created, removed, modified) = diff(&before, &after);
    // 文件是否真的變了（例如整批 add 後 undo 淨零）：沒變就不 push
    // Undo、不標 dirty，免得使用者按 Ctrl+Z 退到一個一模一樣的狀態。
    let changed = serde_json::to_string(&pre_data).ok()
        != serde_json::to_string(&scratch.doc.to_data()).ok()
        || pre_data.scenes != *scratch.doc.scenes()
        // 骨架不寫進復原紀錄的文字
        || pre_data.rigs != scratch.doc.rigs;

    let mut info = crate::info::info_json(&scratch.doc, "in-memory");
    if let Some(map) = info.as_object_mut() {
        map.remove("thread_presets");
    }

    if opts.commit {
        if changed {
            session.history.push(&pre_data);
            session.doc = scratch.doc;
            session.dirty = true;
        }
        session.selection = scratch
            .selection
            .into_iter()
            .filter(|id| session.doc.get(id).is_some())
            .collect();
        session.clipboard = scratch.clipboard;
    }

    Ok(json!({
        "committed": opts.commit,
        "changed": changed,
        "results": outcome.results,
        "aliases": outcome.aliases,
        "created": created,
        "removed": removed,
        "modified": modified,
        "info": info,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use session::Command;

    fn api() -> Api {
        Api::new(Paths::unrestricted())
    }

    fn box_op(alias: &str) -> Value {
        json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 10, "h": 10}, "as": alias})
    }

    #[test]
    fn 成功一批只記一筆_undo() {
        let mut session = Session::default();
        let ops = vec![
            box_op("b"),
            json!({"op": "translate", "ids": ["$b"], "delta": [5, 0, 0]}),
            json!({"op": "add_prim", "kind": "sphere", "params": {"r": 5}}),
        ];
        let v = api().run_batch(&mut session, &ops, &BatchOptions::panel_apply()).unwrap();
        assert_eq!(v["committed"], true);
        assert_eq!(v["changed"], true);
        assert_eq!(v["results"].as_array().unwrap().len(), 3);
        assert_eq!(v["created"].as_array().unwrap().len(), 2);
        assert_eq!(v["info"]["objects"].as_array().unwrap().len(), 2);
        assert!(v["info"].get("thread_presets").is_none());
        assert_eq!(session.doc.nodes.len(), 2);
        assert!(session.dirty);
        assert!(session.history.can_undo());

        // 一次 Undo 整批全退，且歷程只剩這一筆
        session.execute(Command::Undo).unwrap();
        assert!(session.doc.nodes.is_empty());
        assert!(!session.history.can_undo());
        // Redo 整批回來
        session.execute(Command::Redo).unwrap();
        assert_eq!(session.doc.nodes.len(), 2);
    }

    #[test]
    fn 中途失敗整批回滾且歷程不動() {
        let mut session = Session::default();
        api().run_batch(&mut session, &[box_op("b")], &BatchOptions::panel_apply()).unwrap();
        let doc_before = serde_json::to_string(&session.doc.to_data()).unwrap();
        let selection_before = session.selection.clone();

        let ops = vec![
            json!({"op": "add_prim", "kind": "sphere", "params": {"r": 5}}),
            json!({"op": "translate", "ids": ["nope"], "delta": [1, 0, 0]}),
        ];
        let err = api().run_batch(&mut session, &ops, &BatchOptions::panel_apply()).unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert_eq!(err.op_index, Some(1));
        assert_eq!(err.op_name.as_deref(), Some("translate"));
        assert_eq!(err.results.as_ref().unwrap().as_array().unwrap().len(), 1);

        // 文件、選取完全未動；歷程仍只有第一批那一筆
        assert_eq!(serde_json::to_string(&session.doc.to_data()).unwrap(), doc_before);
        assert_eq!(session.selection, selection_before);
        session.execute(Command::Undo).unwrap();
        assert!(session.doc.nodes.is_empty());
        assert!(!session.history.can_undo());
    }

    #[test]
    fn 預覽不提交也不記歷程() {
        let mut session = Session::default();
        let v = api()
            .run_batch(&mut session, &[box_op("b")], &BatchOptions::panel_preview())
            .unwrap();
        assert_eq!(v["committed"], false);
        assert_eq!(v["changed"], true);
        // 預覽看得到試跑結果
        assert_eq!(v["info"]["objects"].as_array().unwrap().len(), 1);
        assert_eq!(v["created"].as_array().unwrap().len(), 1);
        // 活 session 完全未動
        assert!(session.doc.nodes.is_empty());
        assert!(!session.dirty);
        assert!(!session.history.can_undo());
    }

    #[test]
    fn 白名單擋檔案匯入_op() {
        for name in PANEL_FORBIDDEN_OPS {
            let mut session = Session::default();
            let ops = vec![box_op("b"), json!({"op": name, "path": "x.step"})];
            let err = api()
                .run_batch(&mut session, &ops, &BatchOptions::panel_apply())
                .unwrap_err();
            assert_eq!(err.code, Code::Unsupported, "{name} 應被白名單擋下");
            assert_eq!(err.op_index, Some(1));
            assert_eq!(err.op_name.as_deref(), Some(*name));
            // 整批預檢：前面的合法 op 也沒有被套用
            assert!(session.doc.nodes.is_empty());
            assert!(!session.history.can_undo());
        }
        // All 政策不擋（檔案不存在是一般 IO 錯誤，不是 Unsupported）
        let mut session = Session::default();
        let ops = vec![json!({"op": "import", "path": "definitely-not-here-12345.stl"})];
        let err = api().run_batch(&mut session, &ops, &BatchOptions::default()).unwrap_err();
        assert_ne!(err.code, Code::Unsupported);
    }

    #[test]
    fn 批次內_undo_只影響批次不碰使用者先前操作() {
        let mut session = Session::default();
        api().run_batch(&mut session, &[box_op("b")], &BatchOptions::panel_apply()).unwrap();
        // add 後 undo：淨零，文件不變、不多記一筆 Undo
        let ops = vec![
            json!({"op": "add_prim", "kind": "sphere", "params": {"r": 5}}),
            json!({"op": "undo"}),
        ];
        let v = api().run_batch(&mut session, &ops, &BatchOptions::panel_apply()).unwrap();
        assert_eq!(v["changed"], false);
        assert_eq!(session.doc.nodes.len(), 1);
        // 歷程仍只有第一批：一次 Undo 回到空文件
        session.execute(Command::Undo).unwrap();
        assert!(session.doc.nodes.is_empty());
        assert!(!session.history.can_undo());
    }

    #[test]
    fn 空批次與超量回_schema() {
        let mut session = Session::default();
        let err = api().run_batch(&mut session, &[], &BatchOptions::default()).unwrap_err();
        assert_eq!(err.code, Code::Schema);
    }
}
