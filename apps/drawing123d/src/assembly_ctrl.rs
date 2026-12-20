//! V0.19 階段 1：STEP 組裝匯入 UI。
//!
//! 流程：File 選單「匯入…」選 STEP 後分流為組裝、或組裝節點列「重新匯入」選檔（只接受
//! .step/.stp）→ 沿用既有 `WorkerTask::ImportStep` 背景解析 → 依
//! `AssemblyState::pending` 的模式分流：組裝匯入先開預覽對話框確認才
//! `exec(Command::ImportAssembly)`；重新匯入結構相同直接
//! `exec(Command::ReimportAssembly)`，結構不同先跳確認對話框。
//! 一般 STEP 匯入（`pending` 為 `None`）維持舊行為，不經這裡。
//!
//! 組裝樹畫在爆炸圖視窗的場景物件樹內（`draw_assembly_tree`，由 main 的
//! `draw_tree_node` 呼叫）；實例選取存 `selected_instance`，同時
//! `session.selection` 保持組裝的 top_id，維持既有選取語義。

// 本檔方法掛在 parts_library 的 PartsCtx 上（共用 context 的理由見
// parts_library.rs 的 PartsCore 前註解）；App 欄位 parts／assembly 已
// 收緊 pub(super)，root 層其他模組只能經 adapter 介面
// （parts_open／selected_instance 等）存取。
use crate::parts_library::{PartsAfter, PartsCtx, PartsExit};
use doc::{AssemblyNode, Doc, SceneNode};
use i18n::I18n;
use drawing123d_engine::direct::WorkerTask;
use eframe::egui::{self, Color32, Context, CornerRadius, Key, RichText, Sense, Stroke, Vec2};
use geom::{hash_text, StepAssembly};
use session::Command;
use std::collections::HashSet;
use ui_kit::LIGHT_CAD;

/// 等待背景解析的組裝匯入模式。`pending` 為 `None` 表示目前沒有組裝匯入
/// 在等解析結果，`WorkerDone::ImportStep` 就走舊的一般匯入路徑。
pub(crate) enum AssemblyImportMode {
    /// 新匯入：解析完先開預覽對話框。
    Import,
    /// 重新匯入既有組裝節點（值為 assembly id）。
    Reimport(String),
    /// 重新匯入零件庫零件的幾何（值為 part_id，階段 2）：解析完分流到
    /// parts_library 的 proto 選擇對話框，不開組裝對話框。
    ReimportPart(String),
}

/// 已選檔、等 `WorkerDone::ImportStep` 回來的組裝匯入。
pub(crate) struct PendingAssemblyImport {
    pub(crate) mode: AssemblyImportMode,
    /// 含副檔名的檔名（對話框顯示用）。
    file: String,
    /// 桌面版為完整路徑字串；WASM 沒有路徑，給檔名（見 `apply_assembly_step_bytes`）。
    path: Option<String>,
    /// 檔案大小（bytes，預覽對話框顯示用）。
    size: usize,
}

/// 對話框裡的解析結果：成功帶組裝內容，失敗帶錯誤種類（不建半個組裝）。
enum AssemblyDialogPayload {
    Parsed(StepAssembly),
    /// 背景解析失敗，值為 worker 回傳的原始錯誤訊息。
    ParseFailed(String),
    /// 解析成功但沒有任何實例（或原型數為 0）。
    NoInstances,
}

/// 預覽／重新匯入確認／錯誤共用的對話框狀態。
pub(crate) struct AssemblyDialog {
    mode: AssemblyImportMode,
    file: String,
    path: Option<String>,
    size: usize,
    /// 不含副檔名的名稱，匯入後成為組裝節點名稱（比照一般 STEP 匯入）。
    name: String,
    text: String,
    hash: String,
    payload: AssemblyDialogPayload,
}

/// App 內的組裝 UI 狀態（掛在 `App::assembly`）。
#[derive(Default)]
pub(crate) struct AssemblyState {
    /// 已選檔等解析中的組裝匯入；同時用來和一般 STEP 匯入分流。
    pub(crate) pending: Option<PendingAssemblyImport>,
    /// 開著的預覽／確認／錯誤對話框。
    pub(crate) dialog: Option<AssemblyDialog>,
    /// 已收合的組裝 id；不在集合裡就是展開（預設展開，含從專案檔載入的組裝）。
    collapsed: HashSet<String>,
    /// 選取的實例 `(assembly_id, instance_id)`；`session.selection` 同步為該組裝 top_id。
    pub(crate) selected_instance: Option<(String, String)>,
    /// 爆炸滑桿拖動中的預覽百分比（階段 3）；放開才 exec 寫入文件，
    /// 整段拖動只記一筆 Undo。`None` 表示用文件裡的百分比。
    pub(crate) explode_preview: Option<f64>,
    /// 選取實例的爆炸方向／距離編輯欄位（套用按鈕才 exec）。
    explode_edit: Option<ExplodeEdit>,
}

impl AssemblyState {
    pub(crate) fn collapsed_remove(&mut self, id: &str) {
        self.collapsed.remove(id);
    }
    pub(crate) fn collapsed_contains(&self, id: &str) -> bool {
        self.collapsed.contains(id)
    }
}

/// 爆炸方向／距離編輯欄位：目標實例與欄位值，目標改變時重新填入生效值。
struct ExplodeEdit {
    /// `Some` 是組裝內實例，`None` 是 Instance 節點（值同 `instance_id` 的節點）。
    assembly_id: Option<String>,
    instance_id: String,
    dir: [f64; 3],
    dist: f64,
}

/// 副檔名是否為 STEP（.step/.stp，大小寫不敏感）。
fn is_step_file(file: &str) -> bool {
    std::path::Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
}

impl<'a> PartsCtx<'a> {
    // ---------- 選檔 ----------

    /// 組裝節點列「重新匯入」入口（`id` 為 assembly id）。
    pub(crate) fn reimport_assembly(&mut self, id: String) {
        self.pick_assembly_file(Some(id));
    }

    /// 選 STEP 檔：桌面 rfd、WASM `web::pick_file`（重新匯入入口）。
    /// `target` 為 `None` 是新匯入，`Some(id)` 是重新匯入該組裝。
    /// `target` 編碼：`None` 新匯入、`Some(assembly_id)` 重新匯入組裝、
    /// `Some("part:<part_id>")` 重新匯入零件庫零件（組裝 id 不會以 `part:` 開頭）。
    pub(crate) fn pick_assembly_file(&mut self, target: Option<String>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.filter.step").to_owned(), &["step", "stp"])
                .pick_file()
            else {
                return;
            };
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.set_err(self.tr_args("err.import.step_failed", &[("e", &e.to_string())]));
                    return;
                }
            };
            let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("assembly.step").to_owned();
            // 桌面版把完整路徑存進節點 source_path，之後重新匯入可對照來源
            let shown_path = Some(path.display().to_string());
            self.apply_assembly_step_bytes(&file, &bytes, shown_path, target);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.core.last_ctx.clone() {
            let filter = self.tr("dialog.filter.step").to_owned();
            web_pick_assembly(ctx, filter, target);
        }
    }

    /// 選到的檔案進來：檢查副檔名、記下 pending 模式、送背景解析。
    /// `path` 桌面版為完整路徑；WASM 傳入 `None` 時改存檔名，讓節點至少留下來源名稱。
    pub(crate) fn apply_assembly_step_bytes(
        &mut self,
        file: &str,
        bytes: &[u8],
        path: Option<String>,
        target: Option<String>,
    ) {
        if self.assembly.pending.is_some() || self.core.step_parsing {
            self.set_ok(self.tr("msg.import.step_parsing").to_owned());
            return;
        }
        let is_part = target.as_deref().is_some_and(|t| t.starts_with("part:"));
        if !is_step_file(file) {
            let key = if is_part { "err.parts.bad_ext" } else { "err.assembly.bad_ext" };
            self.set_err(self.tr_args(key, &[("file", file)]));
            return;
        }
        let name = std::path::Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_else(|| self.tr("panel.node.step_part"))
            .to_owned();
        self.assembly.pending = Some(PendingAssemblyImport {
            mode: match target {
                Some(id) if id.starts_with("part:") => {
                    AssemblyImportMode::ReimportPart(id["part:".len()..].to_owned())
                }
                Some(id) => AssemblyImportMode::Reimport(id),
                None => AssemblyImportMode::Import,
            },
            file: file.to_owned(),
            path: Some(path.unwrap_or_else(|| file.to_owned())),
            size: bytes.len(),
        });
        let text = String::from_utf8_lossy(bytes).into_owned();
        let hash = hash_text(&text);
        self.worker.submit(WorkerTask::ImportStep { name, text, hash });
        self.set_ok(self.tr("msg.import.step_parsing").to_owned());
    }

    // ---------- 解析結果分流 ----------

    /// `poll_worker` 收到 `WorkerDone::ImportStep` 且有組裝 pending 時走這裡，
    /// 不直接 exec：新匯入開預覽、重新匯入比對結構、失敗開錯誤對話框。
    pub(crate) fn assembly_import_done(
        &mut self,
        name: String,
        text: String,
        hash: String,
        result: Result<StepAssembly, String>,
    ) {
        let Some(pending) = self.assembly.pending.take() else {
            return;
        };
        // 零件重新匯入：交給零件庫開 proto 選擇對話框，不走組裝對話框
        if let AssemblyImportMode::ReimportPart(part_id) = pending.mode {
            self.part_reimport_parsed(part_id, pending.file, pending.path, text, hash, result);
            return;
        }
        let payload = match result {
            Ok(asm) if asm.instances.is_empty() || asm.proto_count == 0 => {
                AssemblyDialogPayload::NoInstances
            }
            Ok(asm) => AssemblyDialogPayload::Parsed(asm),
            Err(e) => AssemblyDialogPayload::ParseFailed(e),
        };
        // 重新匯入且新舊結構相同（proto 數、instance 數、proto_id 序列一致）：
        // 不跳對話框，直接套用。結構不同或解析失敗才開對話框。
        let direct = match (&pending.mode, &payload) {
            (AssemblyImportMode::Reimport(id), AssemblyDialogPayload::Parsed(asm)) => {
                self.assembly_structure_same(id, asm)
            }
            _ => false,
        };
        if direct
            && let AssemblyImportMode::Reimport(id) = &pending.mode
            && let AssemblyDialogPayload::Parsed(asm) = payload
        {
            self.exec_reimport_assembly(id.clone(), name, text, hash, pending.path, asm);
            return;
        }
        self.assembly.dialog = Some(AssemblyDialog {
            mode: pending.mode,
            file: pending.file,
            path: pending.path,
            size: pending.size,
            name,
            text,
            hash,
            payload,
        });
    }

    /// 新解析結果與既有組裝結構是否相同（重新匯入免確認的條件）。
    fn assembly_structure_same(&self, id: &str, asm: &StepAssembly) -> bool {
        let Some(old) = self.doc().assembly(id) else {
            return false;
        };
        old.protos.len() == asm.proto_count as usize
            && old.instances.len() == asm.instances.len()
            && old
                .instances
                .iter()
                .zip(&asm.instances)
                .all(|(o, n)| o.proto_id == n.proto_id)
    }

    fn exec_import_assembly(
        &mut self,
        name: String,
        text: String,
        hash: String,
        path: Option<String>,
        asm: StepAssembly,
    ) {
        // 成功才取景、開爆炸圖、展開新組裝（收尾見 parts_after；
        // exec 已把 selection 設為新節點）
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::ImportAssembly { data: text, hash, name, path, asm },
            PartsAfter::ImportDone(rev),
        );
    }

    fn exec_reimport_assembly(
        &mut self,
        id: String,
        name: String,
        text: String,
        hash: String,
        path: Option<String>,
        asm: StepAssembly,
    ) {
        // 成功清失效實例選取、不強制取景（收尾見 parts_after）
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::ReimportAssembly { id, data: text, hash, name, path, asm },
            PartsAfter::ReimportDone(rev),
        );
    }

    // ---------- 對話框 ----------

    /// 預覽／重新匯入確認／錯誤對話框（egui::Modal，比照 svg_dialog_ui：
    /// Enter 確定、Esc 取消）。取消不留任何殘留（不 exec、不建節點）。
    pub(crate) fn assembly_dialog_ui(&mut self, ctx: &Context) {
        // 先把顯示文字全部算好，對話框 closure 只用區域變數，避免借用衝突
        let Some((title, lines, proto_lines, error, can_confirm, is_reimport)) =
            self.assembly_dialog_text()
        else {
            return;
        };
        let mut confirm = can_confirm && ctx.input(|i| i.key_pressed(Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut reselect = false;
        egui::Modal::new(egui::Id::unique("assembly_import_dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            for line in &lines {
                ui.label(RichText::new(line.as_str()).size(12.0));
            }
            if let Some(err) = &error {
                ui.label(RichText::new(err.as_str()).size(12.5).color(Color32::from_rgb(190, 40, 40)));
            }
            if !proto_lines.is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("assembly_proto_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for line in &proto_lines {
                            ui.label(RichText::new(line.as_str()).size(12.0));
                        }
                    });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui
                    .add_enabled(can_confirm, egui::Button::new(self.tr("dialog.confirm.ok")))
                    .clicked();
                if error.is_some() {
                    reselect |= ui.button(self.tr("dialog.assembly_import.reselect")).clicked();
                }
                cancel |= ui.button(self.tr("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.assembly.dialog = None;
            let key = if is_reimport { "msg.assembly.reimport_cancelled" } else { "msg.assembly.cancelled" };
            self.set_ok(self.tr(key).to_owned());
        } else if reselect {
            let target = match self.assembly.dialog.take().map(|d| d.mode) {
                Some(AssemblyImportMode::Reimport(id)) => Some(id),
                _ => None,
            };
            self.pick_assembly_file(target);
        } else if confirm
            && let Some(d) = self.assembly.dialog.take()
            && let AssemblyDialogPayload::Parsed(asm) = d.payload
        {
            match d.mode {
                AssemblyImportMode::Import => {
                    self.exec_import_assembly(d.name, d.text, d.hash, d.path, asm)
                }
                AssemblyImportMode::Reimport(id) => {
                    self.exec_reimport_assembly(id, d.name, d.text, d.hash, d.path, asm)
                }
                // 零件重新匯入在 assembly_import_done 已分流，不會進這個對話框；
                // 留著是為了 exhaustive，萬一走到也正確轉交零件庫
                AssemblyImportMode::ReimportPart(part_id) => {
                    self.part_reimport_parsed(part_id, d.file, d.path, d.text, d.hash, Ok(asm))
                }
            }
        }
    }

    /// 對話框顯示文字：(標題, 說明列, 每個 proto 的實例數列, 錯誤, 可否確認, 是否重新匯入)。
    fn assembly_dialog_text(
        &self,
    ) -> Option<(String, Vec<String>, Vec<String>, Option<String>, bool, bool)> {
        let d = self.assembly.dialog.as_ref()?;
        let is_reimport = matches!(d.mode, AssemblyImportMode::Reimport(_));
        let title = self
            .tr(if is_reimport {
                "dialog.assembly_reimport.title"
            } else {
                "dialog.assembly_import.title"
            })
            .to_owned();
        let size = if d.size >= 1024 {
            format!("{:.1} KB", d.size as f64 / 1024.0)
        } else {
            format!("{} B", d.size)
        };
        let mut lines = Vec::new();
        let mut proto_lines = Vec::new();
        let mut error = None;
        let mut can_confirm = false;
        match &d.payload {
            AssemblyDialogPayload::Parsed(asm) => {
                can_confirm = true;
                let protos = asm.proto_count.to_string();
                let instances = asm.instances.len().to_string();
                if let AssemblyImportMode::Reimport(id) = &d.mode {
                    let (old_protos, old_instances) = self.doc()
                        .assembly(id)
                        .map(|a| (a.protos.len(), a.instances.len()))
                        .unwrap_or((0, 0));
                    lines.push(self.tr_args(
                        "dialog.assembly_reimport.body",
                        &[
                            ("file", &d.file),
                            ("old_protos", &old_protos.to_string()),
                            ("old_instances", &old_instances.to_string()),
                            ("new_protos", &protos),
                            ("new_instances", &instances),
                        ],
                    ));
                } else {
                    lines.push(self.tr_args("dialog.assembly_import.prompt", &[("file", &d.file)]));
                    lines.push(self.tr_args(
                        "dialog.assembly_import.preview",
                        &[
                            ("file", &d.file),
                            ("size", &size),
                            ("protos", &protos),
                            ("instances", &instances),
                        ],
                    ));
                    lines.push(self.tr("dialog.assembly_import.note").to_owned());
                }
                for proto_id in 0..asm.proto_count {
                    let count = asm.instances.iter().filter(|i| i.proto_id == proto_id).count();
                    proto_lines.push(self.tr_args(
                        "dialog.assembly_import.proto_line",
                        &[("n", &(proto_id + 1).to_string()), ("count", &count.to_string())],
                    ));
                }
            }
            AssemblyDialogPayload::ParseFailed(e) => {
                // 解析失敗（worker error）顯示中文說明加原始原因；舊組裝不動、不建半個組裝
                let detail = crate::core_msg::localize_all(self.i18n(), e);
                error = Some(format!("{}\n{detail}", self.tr("err.assembly.parse_failed")));
            }
            AssemblyDialogPayload::NoInstances => {
                error = Some(self.tr("err.assembly.no_instances").to_owned());
            }
        }
        Some((title, lines, proto_lines, error, can_confirm, is_reimport))
    }

    // ---------- 組裝樹 ----------

    pub(crate) fn assembly_is_expanded(&self, id: &str) -> bool {
        !self.assembly.collapsed.contains(id)
    }

    pub(crate) fn toggle_assembly_expanded(&mut self, id: &str) {
        if !self.assembly.collapsed.remove(id) {
            self.assembly.collapsed.insert(id.to_owned());
        }
    }

    /// 確保組裝在物件樹中展開（3D 點選實例後用）。
    pub(crate) fn expand_assembly(&mut self, id: &str) {
        self.assembly.collapsed.remove(id);
    }

    /// 展開後的組裝內容：proto 摘要列＋扁平 instance 清單。
    /// 由 main 的 `draw_tree_node` 在組裝節點列之後呼叫（節點來自 clone，與 self 無借用衝突）。
    pub(crate) fn draw_assembly_tree(&mut self, ui: &mut egui::Ui, a: &AssemblyNode) {
        // 先算好每列的顯示資料（owned），UI closure 內只處理點擊
        let proto_header = format!(
            "{} · {}",
            self.tr_args("panel.assembly.proto_count", &[("count", &a.protos.len().to_string())]),
            self.tr_args("panel.assembly.instance_count", &[("count", &a.instances.len().to_string())]),
        );
        // 每 proto 一列：標籤＋右側操作。已納入零件庫（同來源同原型命中，
        // 或該 proto 的實例已有 part_id 連結）顯示零件庫標籤，未納入顯示按鈕。
        let proto_rows: Vec<AssemblyProtoRow> = a
            .protos
            .iter()
            .map(|p| {
                let count = a.instances.iter().filter(|i| i.proto_id == p.proto_id).count();
                let label = match &p.name {
                    Some(name) => self.tr_args(
                        "panel.assembly.proto_line_named",
                        &[("name", name), ("count", &count.to_string())],
                    ),
                    None => self.tr_args(
                        "panel.assembly.proto_line",
                        &[("n", &(p.proto_id + 1).to_string()), ("count", &count.to_string())],
                    ),
                };
                let linked_name = self.doc()
                    .part_for_proto(&a.source_hash, p.proto_id)
                    .map(|part| part.name.clone())
                    .or_else(|| {
                        a.instances
                            .iter()
                            .filter(|i| i.proto_id == p.proto_id)
                            .find_map(|i| i.part_id.as_deref())
                            .and_then(|part_id| self.doc().part(part_id))
                            .map(|part| part.name.clone())
                    });
                AssemblyProtoRow { proto_id: p.proto_id, label, linked_name }
            })
            .collect();
        let add_to_library_label = self.tr("panel.parts.add_to_library").to_owned();
        let add_to_library_hover = self.tr("panel.parts.add_to_library_hover").to_owned();
        let mut seen: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        let rows: Vec<AssemblyInstanceRow> = a
            .instances
            .iter()
            .map(|inst| {
                let occ = {
                    let e = seen.entry(inst.proto_id).or_insert(0);
                    *e += 1;
                    *e
                };
                let name = inst.name.clone().unwrap_or_else(|| {
                    self.tr_args(
                        "panel.assembly.instance",
                        &[("n", &(inst.proto_id + 1).to_string()), ("index", &occ.to_string())],
                    )
                });
                let proto_color = a
                    .protos
                    .iter()
                    .find(|p| p.proto_id == inst.proto_id)
                    .and_then(|p| p.color.clone());
                AssemblyInstanceRow {
                    id: inst.id.clone(),
                    name,
                    proto_label: self.tr_args(
                        "panel.assembly.part",
                        &[("n", &(inst.proto_id + 1).to_string())],
                    ),
                    // 實例自己的顏色優先，否則用原型顏色；都沒有就顯示「沿用零件」
                    color: inst.color.clone().or(proto_color),
                    pos: self.tr_args(
                        "panel.assembly.position",
                        &[
                            ("x", &self.unit().format_mm(inst.matrix[12])),
                            ("y", &self.unit().format_mm(inst.matrix[13])),
                            ("z", &self.unit().format_mm(inst.matrix[14])),
                            ("unit", self.unit().code()),
                        ],
                    ),
                    hidden: inst.hidden,
                    holes: inst.holes.len(),
                }
            })
            .collect();
        let assembly_id = a.id.clone();
        ui.indent(assembly_id.clone(), |ui| {
            ui.label(RichText::new(proto_header.as_str()).size(11.5).color(LIGHT_CAD.muted));
            for row in &proto_rows {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(row.label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                    match &row.linked_name {
                        Some(part_name) => {
                            let tag = self.tr_args(
                                "panel.parts.in_library",
                                &[("name", part_name.as_str())],
                            );
                            ui.label(RichText::new(tag.as_str()).size(11.0).color(LIGHT_CAD.accent));
                        }
                        None => {
                            if ui
                                .small_button(add_to_library_label.as_str())
                                .on_hover_text(add_to_library_hover.as_str())
                                .clicked()
                            {
                                self.open_add_part_dialog(assembly_id.clone(), row.proto_id);
                            }
                        }
                    }
                });
            }
            for row in &rows {
                let selected = self.assembly.selected_instance.as_ref().is_some_and(|(aid, iid)| {
                    aid == &assembly_id && iid == &row.id
                });
                let text = if row.hidden {
                    self.tr_args(
                        "panel.tree.item_hidden",
                        &[("icon", "◆"), ("label", row.name.as_str())],
                    )
                } else {
                    format!("◆ {}", row.name)
                };
                ui.horizontal(|ui| {
                    let eye = if row.hidden { "◌" } else { "👁" };
                    if ui
                        .small_button(eye)
                        .on_hover_text(if row.hidden {
                            self.tr("panel.tree.show_item")
                        } else {
                            self.tr("panel.tree.hide_item")
                        })
                        .clicked()
                    {
                        self.exec(Command::SetInstanceHidden {
                            assembly_id: assembly_id.clone(),
                            instance_id: row.id.clone(),
                            hidden: !row.hidden,
                        });
                    }
                    if let Some(hex) = &row.color {
                        let rgb = geom::material::parse_hex_color(hex);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(3),
                            Color32::from_rgb(
                                (rgb[0] * 255.0) as u8,
                                (rgb[1] * 255.0) as u8,
                                (rgb[2] * 255.0) as u8,
                            ),
                            Stroke::new(1.0, LIGHT_CAD.panel_stroke),
                            egui::StrokeKind::Inside,
                        );
                        let _ = resp.on_hover_text(hex.as_str());
                    }
                    if ui.selectable_label(selected, text).clicked() {
                        if selected {
                            // 再點一次取消實例選取（組裝本身維持選取）
                            self.assembly.selected_instance = None;
                        } else {
                            self.select_assembly_instance(assembly_id.clone(), row.id.clone());
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    let mut detail = format!("{} · {}", row.proto_label, row.pos);
                    if row.holes > 0 {
                        detail.push_str(&self.tr_args(
                            "panel.holes.count",
                            &[("count", &row.holes.to_string())],
                        ));
                    }
                    if row.color.is_none() {
                        detail.push_str(" · ");
                        detail.push_str(self.tr("panel.assembly.inherit_color"));
                    }
                    ui.label(RichText::new(detail.as_str()).size(11.0).color(LIGHT_CAD.muted));
                });
            }
        });
    }

    // ---------- 爆炸圖（階段 3） ----------

    /// 目前顯示用的爆炸百分比：拖動中用預覽值，否則用文件值。
    pub(crate) fn explode_percent(&self) -> f64 {
        // 錄製或預覽動畫時不顯示爆炸（adapter 蒸餾 anim 旗標進 core）
        if self.core.anim_suppresses_explode {
            return 0.0;
        }
        self.assembly.explode_preview.unwrap_or(self.doc().explode_percent)
    }

    /// 目前選取中、可以當爆炸對象的一般物件（頂層實體、草圖、群組）。
    fn explode_free_selection(&self) -> Vec<String> {
        self.selection()
            .iter()
            .filter(|id| {
                matches!(
                    self.doc().get(id),
                    Some(SceneNode::Solid(_) | SceneNode::Sketch(_) | SceneNode::Group(_))
                )
            })
            .cloned()
            .collect()
    }

    /// 爆炸控制區（動畫分頁「爆炸圖轉動畫」區，0.33.5 起）：滑桿 0~300%（超過 100% 放大範圍）、歸位按鈕；選取了組裝實例／零件時
    /// 多方向與距離編輯欄位。爆炸對象有三種：組裝實例、零件，以及使用者選取的
    /// 兩個以上一般物件（實體、草圖都算一個）。三種都沒有時滑桿位置改顯示條件說明，
    /// 不整區隱藏讓使用者找不到。
    pub(crate) fn explode_controls_ui(&mut self, ui: &mut egui::Ui) {
        let free_sel = self.explode_free_selection();
        let stored = self.doc().explode_ids.len();
        if !self.doc().has_explodable() && stored == 0 && free_sel.len() < 2 {
            self.assembly.explode_preview = None;
            ui.weak(self.tr("panel.assembly.explode_none_hint"));
            return;
        }
        let mut percent = self.explode_percent();
        let label = self.tr("panel.assembly.explode").to_owned();
        let resp = ui.add(
            egui::Slider::new(&mut percent, 0.0..=300.0)
                .suffix("%")
                .text(label.as_str()),
        );
        // 還沒爆炸時，目前選取的兩個以上物件成為爆炸對象（已爆炸中不換，先歸位才能改選）
        if resp.changed() && self.doc().explode_percent <= 0.0 && free_sel.len() >= 2 {
            let mut a = free_sel.clone();
            let mut s = self.doc().explode_ids.clone();
            a.sort();
            s.sort();
            if a != s {
                self.exec(Command::SetExplodeObjects { ids: free_sel.clone(), percent: 0.0 });
            }
        }
        if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
            // 放開（或鍵盤／點按調整）才寫入：整段拖動一筆 Undo
            self.assembly.explode_preview = None;
            if (percent - self.doc().explode_percent).abs() > 1e-9 {
                self.exec(Command::SetExplode { percent });
            }
        } else if resp.changed() {
            self.assembly.explode_preview = Some(percent);
        }
        ui.horizontal(|ui| {
            let reset_label = self.tr("panel.assembly.explode_reset").to_owned();
            let reset_hover = self.tr("panel.assembly.explode_reset_hover").to_owned();
            if ui
                .add_enabled(percent > 0.0, egui::Button::new(reset_label.as_str()))
                .on_hover_text(reset_hover.as_str())
                .clicked()
            {
                self.assembly.explode_preview = None;
                self.exec(Command::SetExplode { percent: 0.0 });
            }
            ui.label(
                RichText::new(self.tr("panel.assembly.explode_hint"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        });
        // 說明目前會爆炸哪些物件
        let stored = self.doc().explode_ids.len();
        if self.doc().explode_percent <= 0.0 && free_sel.len() >= 2 {
            let n = free_sel.len().to_string();
            ui.label(
                RichText::new(self.tr_args("panel.assembly.explode_selected", &[("count", &n)]))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        } else if stored > 0 {
            let n = stored.to_string();
            ui.label(
                RichText::new(self.tr_args("panel.assembly.explode_targets", &[("count", &n)]))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
        }
        self.explode_edit_ui(ui);
    }

    /// 爆炸編輯的目標：選取的組裝實例優先，否則選取的零件節點。
    pub(crate) fn explode_edit_target(&self) -> Option<(Option<String>, String)> {
        if let Some((aid, iid)) = &self.assembly.selected_instance {
            return Some((Some(aid.clone()), iid.clone()));
        }
        match self.selection().as_slice() {
            [id] if matches!(self.doc().get(id), Some(SceneNode::Instance(_))) => {
                Some((None, id.clone()))
            }
            _ => None,
        }
    }

    /// 選取實例的爆炸方向（XYZ）與最大距離（mm）編輯：欄位先填生效值
    /// （含預設），按「套用」才 exec 覆寫、「恢復預設」清除覆寫。
    fn explode_edit_ui(&mut self, ui: &mut egui::Ui) {
        let Some((assembly_id, instance_id)) = self.explode_edit_target() else {
            self.assembly.explode_edit = None;
            return;
        };
        let stale = self.assembly.explode_edit.as_ref().is_none_or(|e| {
            e.assembly_id != assembly_id || e.instance_id != instance_id
        });
        if stale {
            let Some((dir, dist, _)) =
                self.doc().explode_effective(assembly_id.as_deref(), &instance_id)
            else {
                self.assembly.explode_edit = None;
                return;
            };
            self.assembly.explode_edit = Some(ExplodeEdit {
                assembly_id: assembly_id.clone(),
                instance_id: instance_id.clone(),
                dir,
                dist,
            });
        }
        let title = self.tr("panel.assembly.explode_edit_title").to_owned();
        let dir_label = self.tr("panel.assembly.explode_dir").to_owned();
        let dist_label = self.tr("panel.assembly.explode_dist").to_owned();
        let apply_label = self.tr("panel.assembly.explode_apply").to_owned();
        let default_label = self.tr("panel.assembly.explode_default").to_owned();
        let mut apply = false;
        let mut restore = false;
        let unit = self.unit();
        if let Some(edit) = &mut self.assembly.explode_edit {
            ui.label(RichText::new(title.as_str()).size(11.5).color(LIGHT_CAD.muted));
            ui.horizontal(|ui| {
                ui.label(RichText::new(dir_label.as_str()).size(11.5));
                for v in &mut edit.dir {
                    ui.add(egui::DragValue::new(v).speed(0.01).range(-1.0..=1.0));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(dist_label.as_str()).size(11.5));
                // edit.dist 永遠是 mm；DragValue 顯示目前單位值，拖曳速度依單位縮放
                let mut shown = unit.from_mm(edit.dist);
                let resp = ui.add(
                    egui::DragValue::new(&mut shown)
                        .speed(0.5 / unit.mm_per_unit())
                        .range(0.0..=(10000.0 / unit.mm_per_unit()))
                        .max_decimals(unit.decimals()),
                );
                if resp.changed() {
                    edit.dist = unit.to_mm(shown);
                }
                ui.label(RichText::new(unit.code()).size(11.5).color(LIGHT_CAD.muted));
            });
            ui.horizontal(|ui| {
                apply = ui.small_button(apply_label.as_str()).clicked();
                restore = ui.small_button(default_label.as_str()).clicked();
            });
        }
        if apply && let Some(edit) = &self.assembly.explode_edit {
            let (aid, iid, dir, dist) =
                (edit.assembly_id.clone(), edit.instance_id.clone(), edit.dir, edit.dist);
            self.exec(Command::SetExplodeOverride {
                assembly_id: aid,
                instance_id: iid,
                dir: Some(dir),
                dist: Some(dist),
            });
            // 欄位重填正規化後的生效值
            self.assembly.explode_edit = None;
        } else if restore {
            self.exec(Command::SetExplodeOverride {
                assembly_id,
                instance_id,
                dir: None,
                dist: None,
            });
            self.assembly.explode_edit = None;
        }
    }

    // ---------- 實例選取 ----------

    /// 選取某個實例：記下 `(assembly_id, instance_id)`，selection 設為組裝 top_id。
    pub(crate) fn select_assembly_instance(&mut self, assembly_id: String, instance_id: String) {
        self.expand_assembly(&assembly_id);
        self.exits.push(PartsExit::SelectOne(assembly_id.clone()));
        self.assembly.selected_instance = Some((assembly_id, instance_id));
        self.exits.push(PartsExit::ClearSubSel);
        self.exits.push(PartsExit::ClearGizmoPrompt);
        self.exits.push(PartsExit::ClearMatPreview);
    }

    pub(crate) fn clear_selected_instance(&mut self) {
        self.assembly.selected_instance = None;
    }

    /// 實例選取失效時清除：組裝不在 selection 裡（選了別的物件／取消選取）、
    /// 組裝或實例已不存在（刪除／重新匯入換了結構）。每幀呼叫，涵蓋所有選取路徑。
    pub(crate) fn validate_selected_instance(&mut self) {
        let stale = self.assembly.selected_instance.as_ref().is_some_and(|(aid, iid)| {
            !self.selection().iter().any(|s| s == aid)
                || self.doc()
                    .assembly(aid)
                    .is_none_or(|a| !a.instances.iter().any(|i| &i.id == iid))
        });
        if stale {
            self.assembly.selected_instance = None;
        }
    }

    /// 3D picking 命中還原實例 id：組裝實例的 `flat.id`（即 PickHit.solid_id）
    /// 就是 instance id、top_id 是組裝 id，所以不必改 viewport 的 PickHit 結構，
    /// 在 app 層查 doc 即可確認。回傳 instance id（一般實體為 `None`）。
    pub(crate) fn assembly_instance_for_pick(&self, top_id: &str, solid_id: &str) -> Option<String> {
        self.doc()
            .assembly(top_id)
            .filter(|a| a.instances.iter().any(|i| i.id == solid_id))
            .map(|_| solid_id.to_owned())
    }

    /// 實例的顯示名稱（3D 點選後的狀態訊息用）；找不到回傳 `None`。
    pub(crate) fn assembly_instance_label(&self, assembly_id: &str, instance_id: &str) -> Option<String> {
        assembly_instance_label(self.doc(), self.i18n(), assembly_id, instance_id)
    }
}

/// 實例顯示名稱的純函式版（只讀文件與語系）：library_panel 等
/// 不碰 App 的模組共用，命名規則只有一份。
pub(crate) fn assembly_instance_label(
    doc: &Doc,
    i18n: &I18n,
    assembly_id: &str,
    instance_id: &str,
) -> Option<String> {
    let a = doc.assembly(assembly_id)?;
    let proto_id = a.instances.iter().find(|i| i.id == instance_id)?.proto_id;
    let mut occ = 0usize;
    for inst in &a.instances {
        if inst.proto_id == proto_id {
            occ += 1;
        }
        if inst.id == instance_id {
            return Some(inst.name.clone().unwrap_or_else(|| {
                i18n.t_args(
                    "panel.assembly.instance",
                    &[("n", &(inst.proto_id + 1).to_string()), ("index", &occ.to_string())],
                )
            }));
        }
    }
    None
}

/// 組裝樹 proto 列的顯示資料（先算好，UI 只處理點擊）。
struct AssemblyProtoRow {
    proto_id: u32,
    label: String,
    /// 已納入零件庫時的零件名稱；`None` 表示尚未納入。
    linked_name: Option<String>,
}

/// 組裝樹 instance 列的顯示資料（先算好，UI 只處理點擊）。
struct AssemblyInstanceRow {
    id: String,
    name: String,
    proto_label: String,
    color: Option<String>,
    pos: String,
    hidden: bool,
    holes: usize,
}

/// WASM 選檔：新匯入與重新匯入共用同一個 WebAction，`target` 帶目標組裝 id。
#[cfg(target_arch = "wasm32")]
fn web_pick_assembly(ctx: Context, filter: String, target: Option<String>) {
    crate::web::pick_file(ctx, filter, vec!["step", "stp"], move |name, bytes| {
        crate::web::WebAction::ImportStepAssembly { name, bytes, target }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_extension_check_is_case_insensitive() {
        assert!(is_step_file("a.step"));
        assert!(is_step_file("a.STP"));
        assert!(is_step_file("a.Step"));
        assert!(!is_step_file("a.stl"));
        assert!(!is_step_file("a.step.txt"));
        assert!(!is_step_file("step"));
    }
}
