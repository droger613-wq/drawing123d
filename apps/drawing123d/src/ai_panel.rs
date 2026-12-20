//! 內建 AI 面板（0.28.0 步驟 5，桌面）：用文字描述讓 LLM 產生 ops，
//! dry-run 預覽（diff＋lint＋預覽圖）確認後才套用，整批一筆 Undo。
//!
//! 決策（AI_DESIGN_0.28.0.md §4、D2=C／D3=A／D4=A／D7）：
//! - 雙協定：OpenAI 相容 Chat Completions（自訂 base URL，涵蓋本機
//!   Ollama／LM Studio）＋ Anthropic Messages 原生；無預設供應商，
//!   base URL／模型由使用者填，設定存 settings（非 key）。
//! - 不用原生 tool calling：模型只回 ops JSON 陣列，本地解析 →
//!   in-memory 批次試跑（`automation::run_batch` 白名單）→ 失敗把
//!   錯誤回饋模型修正，最多重試 2 次。
//! - API key 存 OS 鑰匙圈（keyring crate），失敗退回僅記憶體；
//!   key 不進 .d123、不進 log／錯誤訊息、輸入遮罩、只送往使用者
//!   設定的 base URL。
//! - WASM 第一期不支援：入口照常可見，面板顯示不可用原因。
//! - HTTP 用 ureq 同步＋背景執行緒＋mpsc poll，不引入 async runtime、
//!   不做串流。vision 截圖回饋第二期，預覽圖只給使用者看。

use crate::dock::DockTab;
use doc::Doc;
use i18n::I18n;
use automation::lint::{LintOptions, LintReport, Severity, lint_doc};
use automation::{Api, BatchOptions, OpPolicy, Paths, compact_catalog, estimate_tokens};
use eframe::egui::{self, Color32, RichText, TextureHandle, TextureOptions, Ui};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use session::Session;
use std::sync::mpsc::{Receiver, Sender};

/// 錯誤回饋重試上限（首次之外再修正幾次）。
const MAX_RETRIES: usize = 2;
/// 送進 prompt 的對話歷史上限（則數，user/assistant 各算一則）。
const HISTORY_MAX: usize = 12;
/// 文件摘要截斷上限（字元），避免大文件把 prompt 撐爆。
const DOC_SUMMARY_MAX: usize = 12_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AiProvider {
    #[default]
    OpenAiCompat,
    Anthropic,
}

impl AiProvider {
    fn code(self) -> &'static str {
        match self {
            AiProvider::OpenAiCompat => "openai",
            AiProvider::Anthropic => "anthropic",
        }
    }
    fn from_code(s: &str) -> Self {
        match s {
            "anthropic" => AiProvider::Anthropic,
            _ => AiProvider::OpenAiCompat,
        }
    }
    /// 鑰匙圈裡的帳號名：兩種協定各存一把 key，互不覆蓋。
    fn key_account(self) -> &'static str {
        match self {
            AiProvider::OpenAiCompat => "ai-api-key-openai",
            AiProvider::Anthropic => "ai-api-key-anthropic",
        }
    }
}

/// 一則對話（顯示用；送 prompt 時取最近 HISTORY_MAX 則）。
struct ChatMsg {
    role: &'static str, // "user" | "assistant" | "system"
    text: String,
}

/// dry-run 成功、等使用者確認的預覽。
struct Preview {
    ops: Vec<Value>,
    /// ops 人話摘要（op 名＋關鍵參數）。
    lines: Vec<String>,
    /// created/removed/modified 彙總文字。
    diff: String,
    lint: LintReport,
    /// 預覽圖（raster 等角視圖）；算不出來時 None，不擋套用。
    image: Option<TextureHandle>,
}

/// 背景 HTTP 執行緒回來的結果。
#[derive(Debug)]
struct LlmReply {
    text: String,
    usage: Option<(u64, u64)>,
}

pub(crate) struct AiState {
    pub(crate) open: bool,
    /// 開面板前 dock 是否開著（關面板時還原）。
    dock_was_visible: bool,
    provider: AiProvider,
    base_url: String,
    model: String,
    /// key 輸入欄（遮罩）；存入鑰匙圈後清空，不長期留在欄位裡。
    key_buf: String,
    /// 僅記憶體的 key（鑰匙圈不可用時的退路，或使用者剛輸入未存）。
    mem_key: String,
    /// 鑰匙圈狀態文字 key 後綴：saved / memory / none / error。
    key_status: &'static str,
    settings_loaded: bool,
    input: String,
    chat: Vec<ChatMsg>,
    busy: bool,
    rx: Option<Receiver<Result<LlmReply, String>>>,
    /// 本輪已重試次數與原始需求（錯誤修正迴圈用）。
    retries: usize,
    last_request: String,
    preview: Option<Preview>,
    /// 獨立 lint 按鈕的結果（對目前文件）。
    lint_result: Option<LintReport>,
    /// 上次回應的 token 用量（供應商有回才顯示）。
    last_usage: Option<(u64, u64)>,
    /// 精簡 catalog 快取（每輪送出；先算好估 token 顯示）。
    catalog: String,
}

impl Default for AiState {
    fn default() -> Self {
        Self {
            open: false,
            dock_was_visible: false,
            provider: AiProvider::default(),
            base_url: String::new(),
            model: String::new(),
            key_buf: String::new(),
            mem_key: String::new(),
            key_status: "none",
            settings_loaded: false,
            input: String::new(),
            chat: Vec::new(),
            busy: false,
            rx: None,
            retries: 0,
            last_request: String::new(),
            preview: None,
            lint_result: None,
            last_usage: None,
            catalog: compact_catalog(OpPolicy::Panel),
        }
    }
}

// ---------------------------------------------------------------------------
// 純函式：請求組裝／回應解析／ops 擷取（可單元測試，不打真 API）
// ---------------------------------------------------------------------------

/// 系統 prompt：輸出格式＋慣例＋精簡 catalog。文件摘要另外每輪附上。
fn system_prompt(catalog: &str) -> String {
    format!(
        "You are the modeling assistant inside Drawing123D, a parametric 3D CAD.\n\
         Reply with ONLY a JSON array of operations (ops). No prose, no markdown fences.\n\
         Units are always mm, angles are degrees, Z is up. Object references may be ids from the document summary, \"$alias\" bound via \"as\", or \"$last\".\n\
         Face/edge fields accept semantic selectors (e.g. \"top_face\", \"vertical_edges\", {{\"select\":\"faces_by_normal\",\"normal\":[0,0,1]}}) evaluated in world coordinates at execution time; prefer selectors over raw indices.\n\
         If a previous attempt failed, fix the ops using the error (op_index/op_name/field/hint) and reply with the full corrected array.\n\
         Available ops (name(param:type! required, param:type? optional=default) — summary):\n{catalog}"
    )
}

/// 文件摘要：info_json 去掉靜態表，過長截斷並註明。
fn doc_summary(doc: &doc::Doc, selection: &[String]) -> String {
    let mut info = automation::info::info_json(doc, "in-memory");
    if let Some(map) = info.as_object_mut() {
        map.remove("thread_presets");
    }
    let mut text = serde_json::to_string(&info).unwrap_or_default();
    if text.chars().count() > DOC_SUMMARY_MAX {
        text = text.chars().take(DOC_SUMMARY_MAX).collect();
        text.push_str("…(truncated)");
    }
    if selection.is_empty() {
        format!("Current document summary (JSON):\n{text}")
    } else {
        format!(
            "Current document summary (JSON):\n{text}\nCurrently selected object ids: {}",
            selection.join(", ")
        )
    }
}

/// 組出要送的訊息清單（role, content）：歷史＋本輪（文件摘要＋需求）。
fn build_messages(
    catalog: &str,
    history: &[ChatMsg],
    doc_text: &str,
    request: &str,
) -> Vec<(String, String)> {
    let mut out = vec![("system".to_string(), system_prompt(catalog))];
    let start = history.len().saturating_sub(HISTORY_MAX);
    for m in &history[start..] {
        if m.role == "user" || m.role == "assistant" {
            out.push((m.role.to_string(), m.text.clone()));
        }
    }
    out.push((
        "user".to_string(),
        format!("{doc_text}\n\nRequest: {request}"),
    ));
    out
}

/// OpenAI 相容 Chat Completions 請求 body。
fn openai_body(model: &str, messages: &[(String, String)]) -> Value {
    json!({
        "model": model,
        "messages": messages.iter().map(|(r, c)| json!({"role": r, "content": c})).collect::<Vec<_>>(),
        "temperature": 0.2,
    })
}

/// Anthropic Messages 請求 body（system 獨立欄位）。
fn anthropic_body(model: &str, messages: &[(String, String)]) -> Value {
    let system = messages
        .iter()
        .find(|(r, _)| r == "system")
        .map(|(_, c)| c.clone())
        .unwrap_or_default();
    json!({
        "model": model,
        "max_tokens": 8192,
        "system": system,
        "messages": messages.iter().filter(|(r, _)| r != "system")
            .map(|(r, c)| json!({"role": r, "content": c})).collect::<Vec<_>>(),
        "temperature": 0.2,
    })
}

/// 解析 OpenAI 相容回應：choices[0].message.content＋usage。
fn parse_openai(v: &Value) -> Result<LlmReply, String> {
    if let Some(err) = v.get("error") {
        return Err(provider_error_text(err));
    }
    let text = v
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| "回應缺少 choices[0].message.content".to_string())?
        .to_string();
    let usage = v.get("usage").and_then(|u| {
        Some((
            u.get("prompt_tokens")?.as_u64()?,
            u.get("completion_tokens")?.as_u64()?,
        ))
    });
    Ok(LlmReply { text, usage })
}

/// 解析 Anthropic 回應：content[] 的 text 區塊串接＋usage。
fn parse_anthropic(v: &Value) -> Result<LlmReply, String> {
    if let Some(err) = v.get("error") {
        return Err(provider_error_text(err));
    }
    let blocks = v
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| "回應缺少 content 陣列".to_string())?;
    let text: String = blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect();
    if text.is_empty() {
        return Err("回應沒有文字內容".to_string());
    }
    let usage = v.get("usage").and_then(|u| {
        Some((
            u.get("input_tokens")?.as_u64()?,
            u.get("output_tokens")?.as_u64()?,
        ))
    });
    Ok(LlmReply { text, usage })
}

fn provider_error_text(err: &Value) -> String {
    err.get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| err.to_string())
}

/// 從模型回覆擷取 ops 陣列：容忍 markdown fence 與前後雜訊，
/// 取第一個可解析的 JSON 陣列，且每筆是帶 "op" 的物件。
fn extract_ops(text: &str) -> Result<Vec<Value>, String> {
    let trimmed = text.trim();
    let candidates: Vec<&str> = {
        let mut v = vec![trimmed];
        // fence 內容
        if let Some(start) = trimmed.find("```") {
            let rest = &trimmed[start + 3..];
            let rest = rest.strip_prefix("json").unwrap_or(rest);
            if let Some(end) = rest.find("```") {
                v.push(rest[..end].trim());
            }
        }
        v
    };
    for cand in candidates {
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(cand) {
            return validate_ops(arr);
        }
    }
    // 最後手段：掃描第一個 '[' 起的平衡括號區段
    let bytes = trimmed.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'[' {
            continue;
        }
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        for (j, &c) in bytes.iter().enumerate().skip(i) {
            if in_str {
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    in_str = false;
                }
                continue;
            }
            match c {
                b'"' => in_str = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Ok(Value::Array(arr)) =
                            serde_json::from_str::<Value>(&trimmed[i..=j])
                        {
                            return validate_ops(arr);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    Err("回覆裡找不到 ops JSON 陣列".to_string())
}

fn validate_ops(arr: Vec<Value>) -> Result<Vec<Value>, String> {
    if arr.is_empty() {
        return Err("ops 陣列是空的".to_string());
    }
    for (i, op) in arr.iter().enumerate() {
        if op.get("op").and_then(Value::as_str).is_none() {
            return Err(format!("第 {} 筆操作缺少 \"op\" 欄位", i + 1));
        }
    }
    Ok(arr)
}

/// ops 人話摘要一行：op 名＋幾個關鍵參數。
fn op_line(op: &Value) -> String {
    let name = op.get("op").and_then(Value::as_str).unwrap_or("?");
    let mut parts = Vec::new();
    for key in [
        "kind", "id", "name", "as", "dist", "r", "d", "t", "delta", "faces", "edges", "face",
    ] {
        if let Some(v) = op.get(key) {
            parts.push(format!("{key}={v}"));
        }
        if parts.len() >= 3 {
            break;
        }
    }
    if parts.is_empty() {
        name.to_string()
    } else {
        format!("{name} {}", parts.join(" "))
    }
}

/// 端點 URL：base_url 可帶或不帶尾斜線／已含路徑尾段。
fn endpoint_url(provider: AiProvider, base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    match provider {
        AiProvider::OpenAiCompat => {
            if base.ends_with("/chat/completions") {
                base.to_string()
            } else {
                format!("{base}/chat/completions")
            }
        }
        AiProvider::Anthropic => {
            if base.ends_with("/messages") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// key 儲存（桌面 OS 鑰匙圈；WASM 不支援面板，不會走到這裡）
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn keyring_entry(provider: AiProvider) -> Result<keyring::Entry, String> {
    keyring::Entry::new("Drawing123D", provider.key_account()).map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn key_load(provider: AiProvider) -> Option<String> {
    keyring_entry(provider)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

#[cfg(not(target_arch = "wasm32"))]
fn key_save(provider: AiProvider, key: &str) -> Result<(), String> {
    keyring_entry(provider)?
        .set_password(key)
        .map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn key_delete(provider: AiProvider) {
    if let Ok(entry) = keyring_entry(provider) {
        let _ = entry.delete_credential();
    }
}

#[cfg(target_arch = "wasm32")]
fn key_load(_provider: AiProvider) -> Option<String> {
    None
}
#[cfg(target_arch = "wasm32")]
fn key_save(_provider: AiProvider, _key: &str) -> Result<(), String> {
    Err("wasm".to_string())
}
#[cfg(target_arch = "wasm32")]
fn key_delete(_provider: AiProvider) {}

// ---------------------------------------------------------------------------
// HTTP（桌面背景執行緒；ureq 同步）
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn http_call(
    provider: AiProvider,
    base_url: &str,
    model: &str,
    key: &str,
    messages: &[(String, String)],
) -> Result<LlmReply, String> {
    let url = endpoint_url(provider, base_url);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent.post(&url).header("content-type", "application/json");
    let body = match provider {
        AiProvider::OpenAiCompat => {
            if !key.is_empty() {
                req = req.header("authorization", &format!("Bearer {key}"));
            }
            openai_body(model, messages)
        }
        AiProvider::Anthropic => {
            req = req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01");
            anthropic_body(model, messages)
        }
    };
    let mut resp = req.send_json(&body).map_err(|e| format!("連線失敗：{e}"))?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("讀取回應失敗：{e}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|_| {
        format!(
            "HTTP {status}，回應不是 JSON：{}",
            text.chars().take(300).collect::<String>()
        )
    })?;
    let parsed = match provider {
        AiProvider::OpenAiCompat => parse_openai(&value),
        AiProvider::Anthropic => parse_anthropic(&value),
    };
    match parsed {
        Ok(reply) if (200..300).contains(&status) => Ok(reply),
        Ok(_) => Err(format!("HTTP {status}")),
        Err(msg) => Err(format!("HTTP {status}：{msg}")),
    }
}

#[cfg(target_arch = "wasm32")]
fn http_call(
    _p: AiProvider,
    _b: &str,
    _m: &str,
    _k: &str,
    _msgs: &[(String, String)],
) -> Result<LlmReply, String> {
    Err("wasm".to_string())
}

// ---------------------------------------------------------------------------
// App 整合
// ---------------------------------------------------------------------------


/// AI 面板唯讀 core：文件/選取/語系參照＋dock 與錄製狀態的蒸餾值。
/// 面板只碰 AiState，跨領域效果（dock 開關、套用 ops、狀態列）走出口。
pub(crate) struct AiCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a I18n,
    pub(crate) dock_visible: bool,
    pub(crate) dock_tab: DockTab,
    pub(crate) anim_recording: bool,
}

pub(crate) enum AiExit {
    SetOk(String),
    SetErr(String),
    DockHide,
    DockSelect(DockTab),
    /// 套用預覽 ops：adapter 執行後以 ai_apply_finish 回報結果。
    ApplyOps(Vec<Value>),
}

pub(crate) struct AiCtx<'a> {
    pub(crate) state: &'a mut AiState,
    pub(crate) core: AiCore<'a>,
    pub(crate) exits: &'a mut Vec<AiExit>,
}

impl<'a> AiCtx<'a> {
    fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    fn selection(&self) -> &'a [String] {
        self.core.selection
    }

    fn tr<'k>(&self, key: &'k str) -> &'k str {
        self.core.i18n.t(key)
    }
    fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(AiExit::SetOk(msg.into()));
    }
    fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(AiExit::SetErr(msg.into()));
    }

    /// adapter 套用 ops 後的收尾：對話紀錄與狀態列（doc_rev/sub_sel 由 adapter 處理）。
    // 為什麼分段：套用結果決定對話紀錄與狀態列，ops 先經出口由 adapter
    // 執行（整批一筆 Undo 在 apply_ai_ops 內），結果再回來收尾，
    // 預覽 take 時機與失敗不還原的原行為不變。
    pub(crate) fn ai_apply_finish(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                let msg = self.tr("panel.ai.applied").to_owned();
                self.ai_push_chat("system", msg.clone());
                self.set_ok(msg);
            }
            Err(err) => {
                let msg = self.tr_args("panel.ai.err_apply", &[("msg", &err)]);
                self.ai_push_chat("system", msg);
            }
        }
    }

    /// 工具列「AI 畫圖」磚：開關面板；開啟時自動收 dock、關閉時還原。
    pub(crate) fn toggle_ai_panel(&mut self) {
        self.state.open = !self.state.open;
        if self.state.open {
            self.state.dock_was_visible = self.core.dock_visible;
            self.exits.push(AiExit::DockHide);
            self.ai_load_settings();
        } else if self.state.dock_was_visible {
            // 還原 dock：用 dock_select 重開上次分頁
            self.exits.push(AiExit::DockSelect(self.core.dock_tab));
        }
    }

    fn ai_load_settings(&mut self) {
        if self.state.settings_loaded {
            return;
        }
        self.state.settings_loaded = true;
        if let Some(v) = crate::load_setting("ai_provider") {
            self.state.provider = AiProvider::from_code(&v);
        }
        if let Some(v) = crate::load_setting("ai_base_url") {
            self.state.base_url = v;
        }
        if let Some(v) = crate::load_setting("ai_model") {
            self.state.model = v;
        }
        self.ai_refresh_key_status();
    }

    fn ai_refresh_key_status(&mut self) {
        self.state.key_status = if key_load(self.state.provider).is_some() {
            "saved"
        } else if !self.state.mem_key.is_empty() {
            "memory"
        } else {
            "none"
        };
    }

    fn ai_save_settings(&self) {
        crate::save_setting("ai_provider", self.state.provider.code());
        crate::save_setting("ai_base_url", self.state.base_url.trim());
        crate::save_setting("ai_model", self.state.model.trim());
    }

    /// 目前可用的 key：欄位剛輸入的優先，其次記憶體，其次鑰匙圈。
    fn ai_current_key(&self) -> String {
        if !self.state.key_buf.trim().is_empty() {
            return self.state.key_buf.trim().to_string();
        }
        if !self.state.mem_key.is_empty() {
            return self.state.mem_key.clone();
        }
        key_load(self.state.provider).unwrap_or_default()
    }

    fn ai_push_chat(&mut self, role: &'static str, text: String) {
        self.state.chat.push(ChatMsg { role, text });
    }

    /// 送出需求（或錯誤修正重送）：組 prompt、背景執行緒呼叫 LLM。
    fn ai_send(&mut self, request: String, ctx: &egui::Context) {
        if self.state.busy {
            return;
        }
        if self.state.base_url.trim().is_empty() || self.state.model.trim().is_empty() {
            let msg = self.tr("panel.ai.err_no_config").to_owned();
            self.ai_push_chat("system", msg);
            return;
        }
        self.ai_save_settings();
        let doc_text = doc_summary(self.doc(), self.selection());
        let messages = build_messages(&self.state.catalog, &self.state.chat, &doc_text, &request);
        let (provider, base, model, key) = (
            self.state.provider,
            self.state.base_url.clone(),
            self.state.model.clone(),
            self.ai_current_key(),
        );
        let (tx, rx): (
            Sender<Result<LlmReply, String>>,
            Receiver<Result<LlmReply, String>>,
        ) = std::sync::mpsc::channel();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let result = http_call(provider, &base, &model, &key, &messages);
            let _ = tx.send(result);
            ctx2.request_repaint();
        });
        self.state.rx = Some(rx);
        self.state.busy = true;
    }

    /// 每幀 poll 背景結果：解析 ops → dry-run 預覽；失敗自動回饋重試。
    pub(crate) fn ai_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.state.rx else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint();
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("背景執行緒中斷".to_string()),
        };
        self.state.rx = None;
        self.state.busy = false;
        match result {
            Err(msg) => {
                let text = self.tr_args("panel.ai.err_http", &[("msg", &msg)]);
                self.ai_push_chat("system", text);
            }
            Ok(reply) => {
                if reply.usage.is_some() {
                    self.state.last_usage = reply.usage;
                }
                self.ai_handle_reply(reply.text, ctx);
            }
        }
    }

    fn ai_handle_reply(&mut self, text: String, ctx: &egui::Context) {
        let ops = match extract_ops(&text) {
            Ok(ops) => ops,
            Err(msg) => {
                self.ai_retry_or_report(
                    format!(
                        "Your reply could not be parsed: {msg}. Reply with ONLY the ops JSON array."
                    ),
                    msg,
                    ctx,
                );
                return;
            }
        };
        // dry-run：在文件複本上套用（白名單），成功才產生預覽，活文件未動。
        let mut scratch = Session::default();
        scratch.doc = self.doc().clone();
        scratch.selection = self.selection().to_vec();
        let mut api = Api::new(Paths::unrestricted());
        match api.run_batch(&mut scratch, &ops, &BatchOptions::panel_apply()) {
            Ok(result) => {
                self.state.retries = 0;
                let lines: Vec<String> = ops.iter().map(op_line).collect();
                let diff = self.ai_diff_text(&result);
                let lint = lint_doc(&scratch.doc, &mut api.kernel, &LintOptions::default());
                let image = self.ai_preview_image(ctx, &scratch, &mut api);
                self.state.preview = Some(Preview {
                    ops,
                    lines,
                    diff,
                    lint,
                    image,
                });
                let msg = self.tr("panel.ai.preview_ready").to_owned();
                self.ai_push_chat("assistant", msg);
            }
            Err(err) => {
                let detail = format!(
                    "code={:?} op_index={:?} op_name={:?} field={:?} message={} hint={:?}",
                    err.code, err.op_index, err.op_name, err.field, err.message, err.hint
                );
                let shown = err.message.clone();
                self.ai_retry_or_report(
                    format!("The ops failed dry-run validation: {detail}. Reply with the full corrected ops JSON array only."),
                    shown,
                    ctx,
                );
            }
        }
    }

    fn ai_retry_or_report(&mut self, feedback: String, shown: String, ctx: &egui::Context) {
        if self.state.retries < MAX_RETRIES {
            self.state.retries += 1;
            let msg = self.tr_args(
                "panel.ai.retrying",
                &[("n", &self.state.retries.to_string()), ("msg", &shown)],
            );
            self.ai_push_chat("system", msg);
            let request = format!("{}\n\n{feedback}", self.state.last_request);
            self.ai_send(request, ctx);
        } else {
            self.state.retries = 0;
            let msg = self.tr_args("panel.ai.err_give_up", &[("msg", &shown)]);
            self.ai_push_chat("system", msg);
        }
    }

    fn ai_diff_text(&self, result: &Value) -> String {
        let count = |key: &str| {
            result
                .get(key)
                .and_then(Value::as_array)
                .map_or(0, |a| a.len())
        };
        self.tr_args(
            "panel.ai.diff",
            &[
                ("created", &count("created").to_string()),
                ("removed", &count("removed").to_string()),
                ("modified", &count("modified").to_string()),
            ],
        )
    }

    /// 預覽圖：scratch 文件攤平 → kernel 網格 → raster 等角視圖。
    fn ai_preview_image(
        &self,
        ctx: &egui::Context,
        scratch: &Session,
        api: &mut Api,
    ) -> Option<TextureHandle> {
        let mut scene = automation::raster::Scene {
            triangles: Vec::new(),
            lines: Vec::new(),
            render: false,
        };
        for f in scratch.doc.flatten_display(false) {
            let out = api.kernel.mesh(&f.geom).ok()?;
            let m = &out.mesh;
            let world = f.world.to_cols_array();
            let color = parse_hex_color(&f.color);
            let pos = |i: u32| {
                let i = i as usize * 3;
                xform(
                    &world,
                    [
                        m.positions[i] as f64,
                        m.positions[i + 1] as f64,
                        m.positions[i + 2] as f64,
                    ],
                )
            };
            for t in m.indices.chunks_exact(3) {
                scene
                    .triangles
                    .push(([pos(t[0]), pos(t[1]), pos(t[2])], color, Default::default()));
            }
            for seg in m.edges.chunks_exact(6) {
                let p = |k: usize| {
                    xform(
                        &world,
                        [seg[k] as f64, seg[k + 1] as f64, seg[k + 2] as f64],
                    )
                };
                scene.lines.push(([p(0), p(3)], [40, 40, 40]));
            }
        }
        if scene.triangles.is_empty() && scene.lines.is_empty() {
            return None;
        }
        let (dir, up) = automation::views::view("iso")?;
        let (w, h) = (480u32, 360u32);
        let rgba = automation::raster::render(&scene, dir, up, w, h);
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        Some(ctx.load_texture("ai-preview", img, TextureOptions::LINEAR))
    }

    /// 套用預覽：對活 session 執行同一批次，整批一筆 Undo。
    fn ai_apply_preview(&mut self) {
        // 動畫錄製中只接受移動類指令；整批套用會繞過錄製
        if self.core.anim_recording {
            let msg = self.tr("err.anim.rec_blocked").to_owned();
            self.set_err(msg);
            return;
        }
        let Some(preview) = self.state.preview.take() else {
            return;
        };
        self.exits.push(AiExit::ApplyOps(preview.ops));
    }

    /// 獨立 lint 按鈕：對目前文件跑幾何檢查。
    fn ai_run_lint(&mut self) {
        let mut api = Api::new(Paths::unrestricted());
        self.state.lint_result = Some(lint_doc(
            self.doc(),
            &mut api.kernel,
            &LintOptions::default(),
        ));
    }

    fn ai_lint_ui(&self, ui: &mut Ui, report: &LintReport) {
        let summary = self.tr_args(
            "panel.ai.lint_summary",
            &[
                ("errors", &report.summary.errors.to_string()),
                ("warnings", &report.summary.warnings.to_string()),
                ("infos", &report.summary.infos.to_string()),
            ],
        );
        ui.label(RichText::new(summary).strong());
        for issue in &report.issues {
            let label_key = format!("lint.{}.label", issue.rule);
            let label = self.tr(&label_key);
            let label = if label == label_key {
                issue.rule
            } else {
                label
            };
            let color = match issue.severity {
                Severity::Error => Color32::from_rgb(190, 40, 40),
                Severity::Warning => Color32::from_rgb(180, 110, 0),
                Severity::Info => Color32::from_rgb(90, 100, 110),
            };
            let mut line = format!("• {label}");
            if let Some(name) = &issue.object_name {
                line.push_str(&format!("（{name}）"));
            }
            if let (Some(m), Some(t)) = (issue.measured, issue.threshold) {
                line.push_str(&format!(" {m:.2} / {t:.2}"));
            }
            ui.label(RichText::new(line).color(color).size(12.0))
                .on_hover_text(format!("{}\n{}", issue.message, issue.hint));
        }
        for c in &report.contacts {
            ui.label(
                RichText::new(format!(
                    "• {} ↔ {}：{}（{:.2} mm）",
                    c.a_name,
                    c.b_name,
                    c.class.as_str(),
                    c.distance_mm
                ))
                .size(11.0),
            );
        }
        for skipped in &report.skipped {
            ui.label(
                RichText::new(format!("• {}: {}", skipped.check, skipped.reason))
                    .size(11.0)
                    .weak(),
            );
        }
    }

    /// 右側獨立面板。要在 CentralPanel 之前呼叫。
    pub(crate) fn ai_panel_ui(&mut self, ui: &mut Ui) {
        if !self.state.open {
            return;
        }
        let ctx = ui.ctx().clone();
        egui::Panel::right("ai_panel")
            .resizable(true)
            .default_size(340.0)
            .size_range(280.0..=520.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.tr("panel.ai.title")).strong().size(15.0));
                    if ui.button(self.tr("panel.ai.close")).clicked() {
                        self.toggle_ai_panel();
                    }
                });
                ui.separator();
                if cfg!(target_arch = "wasm32") {
                    ui.label(self.tr("panel.ai.wasm_unsupported"));
                    return;
                }
                self.ai_settings_ui(ui);
                ui.separator();
                // 對話紀錄＋預覽（可捲動）
                let reserve = 150.0;
                let body_h = (ui.available_height() - reserve).max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt("ai_chat_scroll")
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if self.state.chat.is_empty() {
                            ui.label(
                                RichText::new(self.tr("panel.ai.privacy_note"))
                                    .size(12.0)
                                    .weak(),
                            );
                        }
                        for msg in &self.state.chat {
                            let (who, color) = match msg.role {
                                "user" => (self.tr("panel.ai.you"), Color32::from_rgb(30, 90, 160)),
                                "assistant" => ("AI", Color32::from_rgb(40, 130, 70)),
                                _ => (self.tr("panel.ai.system"), Color32::from_rgb(150, 90, 0)),
                            };
                            ui.label(RichText::new(who).strong().color(color).size(12.0));
                            ui.label(&msg.text);
                            ui.add_space(4.0);
                        }
                        if self.state.busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(self.tr("panel.ai.thinking"));
                            });
                        }
                        if let Some(preview) = &self.state.preview {
                            ui.separator();
                            ui.label(RichText::new(self.tr("panel.ai.preview_title")).strong());
                            if let Some(tex) = &preview.image {
                                let w = ui.available_width().min(460.0);
                                ui.image(egui::load::SizedTexture::new(
                                    tex.id(),
                                    egui::vec2(w, w * 0.75),
                                ));
                            }
                            for line in &preview.lines {
                                ui.label(RichText::new(format!("• {line}")).size(12.0).monospace());
                            }
                            ui.label(&preview.diff);
                            self.ai_lint_ui(ui, &preview.lint);
                        }
                        if let Some(report) = &self.state.lint_result {
                            ui.separator();
                            ui.label(RichText::new(self.tr("lint.title")).strong());
                            self.ai_lint_ui(ui, report);
                        }
                    });
                ui.separator();
                // 套用／取消／檢查
                ui.horizontal(|ui| {
                    let has_preview = self.state.preview.is_some();
                    if ui
                        .add_enabled(
                            has_preview && !self.state.busy,
                            egui::Button::new(self.tr("panel.ai.apply")),
                        )
                        .clicked()
                    {
                        self.ai_apply_preview();
                    }
                    if ui
                        .add_enabled(has_preview, egui::Button::new(self.tr("panel.ai.discard")))
                        .clicked()
                    {
                        self.state.preview = None;
                    }
                    if ui
                        .button(self.tr("lint.check"))
                        .on_hover_text(self.tr("panel.ai.lint_tip"))
                        .clicked()
                    {
                        self.ai_run_lint();
                    }
                });
                // 輸入框＋送出
                let mut send = false;
                let input_hint = self.tr("panel.ai.input_hint").to_owned();
                ui.add(
                    egui::TextEdit::multiline(&mut self.state.input)
                        .hint_text(input_hint)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.state.busy && !self.state.input.trim().is_empty(),
                            egui::Button::new(self.tr("panel.ai.send")),
                        )
                        .clicked()
                    {
                        send = true;
                    }
                    if let Some((input, output)) = self.state.last_usage {
                        ui.label(
                            RichText::new(self.tr_args(
                                "panel.ai.usage",
                                &[
                                    ("input", &input.to_string()),
                                    ("output", &output.to_string()),
                                ],
                            ))
                            .size(11.0)
                            .weak(),
                        );
                    }
                });
                if send {
                    let request = std::mem::take(&mut self.state.input);
                    self.state.last_request = request.clone();
                    self.state.retries = 0;
                    self.state.preview = None;
                    self.ai_push_chat("user", request.clone());
                    self.ai_send(request, &ctx);
                }
            });
    }

    fn ai_settings_ui(&mut self, ui: &mut Ui) {
        let title = self.tr("panel.ai.settings").to_owned();
        egui::CollapsingHeader::new(RichText::new(title).strong())
            .default_open(self.state.base_url.is_empty())
            .show(ui, |ui| {
                ui.label(self.tr("panel.ai.provider"));
                let mut provider = self.state.provider;
                egui::ComboBox::from_id_salt("ai_provider")
                    .selected_text(match provider {
                        AiProvider::OpenAiCompat => self.tr("panel.ai.provider_openai"),
                        AiProvider::Anthropic => self.tr("panel.ai.provider_anthropic"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut provider,
                            AiProvider::OpenAiCompat,
                            self.tr("panel.ai.provider_openai"),
                        );
                        ui.selectable_value(
                            &mut provider,
                            AiProvider::Anthropic,
                            self.tr("panel.ai.provider_anthropic"),
                        );
                    });
                if provider != self.state.provider {
                    self.state.provider = provider;
                    self.state.mem_key.clear();
                    self.state.key_buf.clear();
                    self.ai_refresh_key_status();
                    self.ai_save_settings();
                }
                ui.label(self.tr("panel.ai.base_url"));
                let base_url_hint = self.tr("panel.ai.base_url_hint").to_owned();
                ui.add(
                    egui::TextEdit::singleline(&mut self.state.base_url)
                        .hint_text(base_url_hint)
                        .desired_width(f32::INFINITY),
                );
                ui.label(self.tr("panel.ai.model"));
                let model_hint = self.tr("panel.ai.model_hint").to_owned();
                ui.add(
                    egui::TextEdit::singleline(&mut self.state.model)
                        .hint_text(model_hint)
                        .desired_width(f32::INFINITY),
                );
                ui.label(self.tr("panel.ai.api_key"));
                let api_key_hint = self.tr("panel.ai.api_key_hint").to_owned();
                ui.add(
                    egui::TextEdit::singleline(&mut self.state.key_buf)
                        .password(true)
                        .hint_text(api_key_hint)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui.button(self.tr("panel.ai.save_key")).clicked() {
                        let key = self.state.key_buf.trim().to_string();
                        if !key.is_empty() {
                            match key_save(self.state.provider, &key) {
                                Ok(()) => {
                                    self.state.mem_key.clear();
                                    self.state.key_status = "saved";
                                }
                                Err(_) => {
                                    // 鑰匙圈不可用：退回僅記憶體，不落盤
                                    self.state.mem_key = key;
                                    self.state.key_status = "memory";
                                }
                            }
                            self.state.key_buf.clear();
                        }
                        self.ai_save_settings();
                    }
                    if ui.button(self.tr("panel.ai.delete_key")).clicked() {
                        key_delete(self.state.provider);
                        self.state.mem_key.clear();
                        self.state.key_buf.clear();
                        self.state.key_status = "none";
                    }
                });
                let status_key = format!("panel.ai.key_status_{}", self.state.key_status);
                ui.label(RichText::new(self.tr(&status_key)).size(11.0).weak());
                let tokens =
                    estimate_tokens(&self.state.catalog) + estimate_tokens(&system_prompt(""));
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.ai.catalog_tokens",
                        &[("tokens", &tokens.to_string())],
                    ))
                    .size(11.0)
                    .weak(),
                );
                ui.label(
                    RichText::new(self.tr("panel.ai.privacy_note"))
                        .size(11.0)
                        .weak(),
                );
            });
    }
}

fn parse_hex_color(s: &str) -> [u8; 3] {
    let hex = s.trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return [160, 160, 160];
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(160);
    [part(0), part(2), part(4)]
}

fn xform(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_ops_plain_fence_and_noise() {
        let plain = r#"[{"op":"add_prim","kind":"box"}]"#;
        assert_eq!(extract_ops(plain).unwrap().len(), 1);
        let fenced = "```json\n[{\"op\":\"add_prim\"}]\n```";
        assert_eq!(extract_ops(fenced).unwrap().len(), 1);
        let noisy = "Here you go: [{\"op\":\"translate\",\"delta\":[1,0,0]}] done";
        assert_eq!(extract_ops(noisy).unwrap().len(), 1);
        assert!(extract_ops("no ops here").is_err());
        assert!(extract_ops("[]").is_err());
        assert!(extract_ops(r#"[{"kind":"box"}]"#).is_err());
    }

    #[test]
    fn openai_body_and_parse() {
        let msgs = vec![("system".into(), "s".into()), ("user".into(), "u".into())];
        let body = openai_body("m1", &msgs);
        assert_eq!(body["model"], "m1");
        assert_eq!(body["messages"][0]["role"], "system");
        let resp = json!({"choices":[{"message":{"content":"[]"}}],"usage":{"prompt_tokens":10,"completion_tokens":5}});
        let reply = parse_openai(&resp).unwrap();
        assert_eq!(reply.text, "[]");
        assert_eq!(reply.usage, Some((10, 5)));
        let err = json!({"error":{"message":"bad key"}});
        assert_eq!(parse_openai(&err).unwrap_err(), "bad key");
    }

    #[test]
    fn anthropic_body_and_parse() {
        let msgs = vec![("system".into(), "s".into()), ("user".into(), "u".into())];
        let body = anthropic_body("m2", &msgs);
        assert_eq!(body["system"], "s");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        let resp = json!({"content":[{"type":"text","text":"[{\"op\":\"x\"}]"}],"usage":{"input_tokens":7,"output_tokens":3}});
        let reply = parse_anthropic(&resp).unwrap();
        assert_eq!(reply.usage, Some((7, 3)));
        assert!(parse_anthropic(&json!({"content":[]})).is_err());
    }

    #[test]
    fn endpoint_urls() {
        assert_eq!(
            endpoint_url(AiProvider::OpenAiCompat, "https://api.example.com/v1/"),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint_url(
                AiProvider::OpenAiCompat,
                "http://localhost:11434/v1/chat/completions"
            ),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            endpoint_url(AiProvider::Anthropic, "https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            endpoint_url(AiProvider::Anthropic, "https://api.anthropic.com/v1"),
            "https://api.anthropic.com/v1/messages"
        );
    }

    #[test]
    fn system_prompt_has_catalog_and_rules() {
        let p = system_prompt("add_prim(...) — 新增\n");
        assert!(p.contains("add_prim"));
        assert!(p.contains("ONLY a JSON array"));
        assert!(p.contains("top_face"));
    }
}
