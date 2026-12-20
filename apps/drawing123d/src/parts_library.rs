//! V0.19 階段 2：零件庫 UI（零件／零件庫）。
//!
//! 入口是上方工具列「物件樹」下拉的「零件庫」，與共用孔、螺紋孔、
//! 爆炸圖四個功能各自獨立視窗；零件庫視窗只留零件定義清單，每顆定義可展開
//! 管理樹列出場景中所有零件（點選選取並定位，見
//! `collect_part_instances`）。共用孔已移出本視窗、獨立成窗
//! （`shared_holes::shared_holes_window_ui`）。
//!
//! 流程：組裝樹 proto 列「納入零件庫」→ 確認對話框（名稱可改）→
//! `exec(Command::AddPartToLibrary)`；一般實體選取後在下方情境工具列
//! 按「變零件」（0.20.5 起，原物件樹實體列按鈕已移除）
//! → 同一個確認對話框 → 背景 worker 把幾何匯出 STEP 並解析驗證
//! （`WorkerTask::SolidPartStep`）→ `exec(Command::AddSolidToLibrary)`
//! 把原節點轉成零件。轉換期間文件被改過（doc_rev 變了）就放棄，
//! 不把舊幾何套到新狀態上。零件庫面板列表每零件可
//! 「加入零件」（原點）、「編輯」（改名／預設顏色／重新匯入幾何／
//! 刪除）、「刪除」。編輯走 session Command，全部連結的零件
//! 一起變（核心層語義），UI 不做額外同步。
//!
//! 「編輯幾何」把零件打開成獨立編輯場景（session 的 BeginPartEdit）：
//! 原文件收起來，場景只剩一顆一般實體，智慧縮放／布林／特徵等工具
//! 照常可用；上方橫幅「完成編輯」把世界擺放烘進幾何、背景匯出 STEP
//! 驗證後存回條目（SavePartEdit，全部零件一起更新、單筆 Undo），
//! 「取消」丟掉編輯場景、原文件原樣還原。編輯期間零件庫面板不顯示，
//! 存檔／開檔／匯出由 chrome 與 project_files 擋下。共用孔／螺紋孔
//! 視窗編輯期間照常可用（0.23.1）：場景種入原文件規格／定義與零件
//! 模板孔，打的孔完成編輯時同步回零件定義與全部連結零件。
//!
//! 重新匯入幾何的選檔與背景解析沿用組裝匯入的 pending 機制：
//! `AssemblyImportMode::ReimportPart(part_id)`（WASM 的 target 以
//! `part:<id>` 編碼，見 `assembly_ctrl::apply_assembly_step_bytes`），
//! 解析完由 `assembly_import_done` 分流到 `part_reimport_parsed`，
//! 開 proto 選擇對話框，確認才 `exec(Command::ReimportPart)`。

use crate::library_panel::{dock_scroll, DefBadge, DefButton, DefEvent, DefRow, DefTexts, DefUse, DefView};
use doc::SceneNode;
use drawing123d_engine::direct::WorkerTask;
use eframe::egui::{self, Color32, Context, Key, Rect, RichText};
use geom::{StepAssembly, Transform};
use glam::{DMat4, DVec3};
use session::Command;
use ui_kit::material_ui::palette_swatches;
use ui_kit::LIGHT_CAD;

/// App 內的零件庫 UI 狀態（掛在 `App::parts`，作法比照 `AssemblyState`）。
#[derive(Default)]
pub(crate) struct PartsLibraryState {
    /// 零件庫面板（浮動視窗）是否開著。
    pub(crate) open: bool,
    /// 「納入零件庫」確認對話框。
    add_dialog: Option<AddPartDialog>,
    /// 零件編輯對話框。
    edit_dialog: Option<EditPartDialog>,
    /// 重新匯入零件：解析完成後的 proto 選擇／錯誤對話框。
    reimport_dialog: Option<ReimportPartDialog>,
    /// 一般實體納入零件庫：STEP 匯出解析中（worker 回來才 exec）。
    pending_solid: Option<PendingSolidPart>,
    /// 零件編輯存回：STEP 匯出解析中（worker 回來才 exec SavePartEdit）。
    pending_edit_save: Option<PendingPartEditSave>,
    /// 零件庫視窗的搜尋字（只是介面狀態，不存檔）。
    search: String,
}

impl PartsLibraryState {
    pub(crate) fn dialog_open(&self) -> bool {
        self.add_dialog.is_some() || self.edit_dialog.is_some() || self.reimport_dialog.is_some()
    }
}

/// 零件編輯存回的背景作業：記下送出當下的 doc_rev，
/// 回來時編輯場景已被改過就放棄存回、留在編輯中重新完成。
struct PendingPartEditSave {
    request_id: u64,
    doc_rev: u64,
}

/// 一般實體轉零件庫的背景作業：記下送出當下的 doc_rev，
/// 回來時文件已變就放棄，避免把舊幾何套到改過的實體上。
struct PendingSolidPart {
    request_id: u64,
    solid_id: String,
    name: String,
    doc_rev: u64,
}

/// 納入確認對話框：名稱可編輯，來源說明唯讀顯示。
pub(crate) struct AddPartDialog {
    kind: AddPartKind,
    name: String,
}

enum AddPartKind {
    /// 組裝原型：來源 STEP 檔名與會連結的實例數。
    Assembly { assembly_id: String, proto_id: u32, source_name: String, link_count: usize },
    /// 自己畫的一般實體：確認後轉成零件，參數化定義不保留。
    Solid { solid_id: String, solid_name: String },
}

/// 編輯對話框的編輯欄位（開啟時由零件庫條目填入）。
pub(crate) struct EditPartDialog {
    part_id: String,
    name: String,
    hex: String,
}

/// 重新匯入對話框裡的解析結果（比照 assembly_ctrl 的 payload 分法）。
enum ReimportPayload {
    Parsed(StepAssembly),
    /// 背景解析失敗，值為 worker 回傳的原始錯誤訊息。
    ParseFailed(String),
    /// 解析成功但沒有任何實例（或原型數為 0）。
    NoInstances,
}

struct ReimportPartDialog {
    part_id: String,
    /// 含副檔名的來源檔名（顯示與 `ReimportPart.name` 用）。
    file: String,
    path: Option<String>,
    text: String,
    hash: String,
    payload: ReimportPayload,
    /// 選定的原型編號，預選零件目前的 proto_id（超出新檔範圍時退回 0）。
    selected_proto: u32,
}

/// 場景中一顆零件（Instance）的引用：零件節點，或組裝內連結到同一
/// 零件定義的實例。`node_id` 是 flatten 的 `FlatSolid::id`
/// （定位框選用）；`top_id` 是選取用的頂層節點 id（比照物件樹：
/// 群組內的節點選取其頂層群組）；`assembly_id` 有值表示組裝實例，
/// 選取走 `select_assembly_instance`。`name` 是節點原始名稱，
/// 自動名稱／組裝實例的顯示文字由 UI 層依語系再算。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PartInstanceRef {
    pub(crate) top_id: String,
    pub(crate) node_id: String,
    pub(crate) assembly_id: Option<String>,
    pub(crate) name: String,
    /// 世界座標位置（mm，含群組／組裝祖先變換；不含爆炸顯示位移）。
    pub(crate) position: [f64; 3],
    pub(crate) hidden: bool,
}

/// 彙整使用某零件定義的全部零件：零件節點（遞迴群組）＋組裝內
/// `part_id` 連結到此定義的實例。純函式（不讀 App 狀態），
/// 順序與場景樹一致；未連結的組裝實例（只用組裝原型）不列。
pub(crate) fn collect_part_instances(nodes: &[SceneNode], part_id: &str) -> Vec<PartInstanceRef> {
    fn walk(
        nodes: &[SceneNode],
        part_id: &str,
        top_id: Option<&str>,
        parent: DMat4,
        out: &mut Vec<PartInstanceRef>,
    ) {
        for node in nodes {
            let top = top_id.unwrap_or_else(|| node.id());
            let world = parent * doc::t_to_mat(node.transform());
            match node {
                SceneNode::Instance(i) if i.part_id == part_id => {
                    out.push(PartInstanceRef {
                        top_id: top.to_owned(),
                        node_id: i.id.clone(),
                        assembly_id: None,
                        name: i.name.clone(),
                        position: world.transform_point3(DVec3::ZERO).to_array(),
                        hidden: i.hidden,
                    });
                }
                SceneNode::Assembly(a) => {
                    for inst in &a.instances {
                        if inst.part_id.as_deref() == Some(part_id) {
                            let inst_world = world * DMat4::from_cols_array(&inst.matrix);
                            out.push(PartInstanceRef {
                                top_id: top.to_owned(),
                                node_id: inst.id.clone(),
                                assembly_id: Some(a.id.clone()),
                                name: inst.name.clone().unwrap_or_default(),
                                position: inst_world.transform_point3(DVec3::ZERO).to_array(),
                                hidden: a.hidden || inst.hidden,
                            });
                        }
                    }
                }
                SceneNode::Group(g) => walk(&g.children, part_id, Some(top), world, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, part_id, None, DMat4::IDENTITY, &mut out);
    out
}

enum AddAction {
    None,
    Confirm,
    Cancel,
}

enum EditAction {
    None,
    Close,
    Rename,
    SetColor(String),
    ClearColor,
    Reimport,
    Delete,
}

enum ReimportAction {
    None,
    Confirm,
    Cancel,
    Reselect,
}

/// 零件庫／組裝共用 core：唯讀文件快照與蒸餾旗標。
/// 為什麼共用一個 context：重新匯入零件走組裝匯入的 pending 分流、
/// 零件管理樹選取要同步組裝實例、編輯零件忙碌檢查要看組裝對話框，
/// 分兩個 context 只會把這些動作變成出口繞一圈（比照 holes 組）。
// 解耦邊界（root 領域組 4）：parts_library 與 assembly_ctrl 共用同一個
// PartsCtx，因為兩邊流程互相穿插（重新匯入零件走組裝匯入 pending、
// 零件樹選取同步組裝實例、零件編輯 busy 檢查讀組裝對話框），拆成兩個
// context 只會把互相呼叫變成 exit 往返。context 只碰自己的
// PartsLibraryState／AssemblyState 加唯讀 PartsCore（doc／selection／
// i18n 等蒸餾值）；改文件一律排 PartsExit::Exec／ExecThen 回 App 執行，
// 維持單筆 Undo 與 exec 的動畫守衛、doc_rev 更新時序。
// ExecThen 的收尾（PartsAfter）以 exec 前後 doc_rev 是否改變判斷成功，
// 與轉換前「exec 後比對 doc_rev」的判斷方式相同：失敗保留對話框、
// 成功才關窗／清暫態，順序不變。worker／next_req_id 是背景工作介面，
// 明確借入而非走 exit——exit 載荷帶幾何只會更繞。
pub(crate) struct PartsCore<'a> {
    pub(crate) doc: &'a doc::Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a i18n::I18n,
    pub(crate) unit: geom::LengthUnit,
    pub(crate) doc_rev: u64,
    pub(crate) part_editing: Option<(String, String)>,
    pub(crate) shared_editing: Option<(String, String)>,
    pub(crate) pending_bools: bool,
    pub(crate) pending_verify: bool,
    pub(crate) step_parsing: bool,
    pub(crate) holes_dialog_open: bool,
    pub(crate) sketch_active: bool,
    pub(crate) feature_active: bool,
    pub(crate) arrange_active: bool,
    pub(crate) anim_suppresses_explode: bool,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_ctx: Option<Context>,
}

/// 指令執行後收尾：adapter exec 後以新 core 回呼 `parts_after`，
/// 成功／失敗以 doc_rev 是否變化判斷，時序與單筆 Undo 不變。
pub(crate) enum PartsAfter {
    AddPartDone(AddPartDialog, u64),
    EditSaveDone(u64),
    SolidDone(u64),
    AddInstanceDone(u64),
    DeletePartDone(String, Option<EditPartDialog>, u64),
    RestoreEdit(EditPartDialog),
    EditColorDone(EditPartDialog, Option<String>, u64),
    BeginEditDone(u64),
    CancelEditDone(u64),
    ImportDone(u64),
    ReimportDone(u64),
}

/// 零件庫／組裝出口：狀態列、文件指令、選取與暫態清理等由
/// adapter 依佇列順序執行，順序與解耦前一致。
pub(crate) enum PartsExit {
    SetOk(String),
    SetErr(String),
    Exec(Command),
    ExecThen(Command, PartsAfter),
    PickDefUse {
        assembly_id: Option<String>,
        instance_id: Option<String>,
        select_id: Option<String>,
        focus_id: Option<String>,
        label: String,
        msg_key: &'static str,
        now_sec: f64,
    },
    SelectOne(String),
    ClearSubSel,
    ClearGizmoPrompt,
    ClearMatPreview,
    ClearTransients,
    ShowExploded,
    PendingFit,
}

/// 零件庫／組裝共用 context：兩份自己狀態＋唯讀 core＋出口佇列；
/// worker 與 request id 是明示借入的背景作業介面，不碰 App 其他欄位。
pub(crate) struct PartsCtx<'a> {
    pub(crate) parts: &'a mut PartsLibraryState,
    pub(crate) assembly: &'a mut crate::assembly_ctrl::AssemblyState,
    pub(crate) core: PartsCore<'a>,
    pub(crate) exits: &'a mut Vec<PartsExit>,
    pub(crate) worker: &'a mut drawing123d_engine::direct::KernelWorker,
    pub(crate) next_req_id: &'a mut u64,
}

impl<'a> PartsCtx<'a> {
    pub(crate) fn doc(&self) -> &'a doc::Doc {
        self.core.doc
    }
    pub(crate) fn selection(&self) -> &'a [String] {
        self.core.selection
    }
    pub(crate) fn i18n(&self) -> &'a i18n::I18n {
        self.core.i18n
    }
    pub(crate) fn tr(&self, key: &'a str) -> &'a str {
        self.core.i18n.t(key)
    }
    pub(crate) fn tr_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.core.i18n.t_args(key, args)
    }
    pub(crate) fn unit(&self) -> geom::LengthUnit {
        self.core.unit
    }
    pub(crate) fn set_ok(&mut self, msg: impl Into<String>) {
        self.exits.push(PartsExit::SetOk(msg.into()));
    }
    pub(crate) fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(PartsExit::SetErr(msg.into()));
    }
    pub(crate) fn exec(&mut self, cmd: Command) {
        self.exits.push(PartsExit::Exec(cmd));
    }
    pub(crate) fn exec_then(&mut self, cmd: Command, after: PartsAfter) {
        self.exits.push(PartsExit::ExecThen(cmd, after));
    }
    pub(crate) fn part_editing(&self) -> Option<(&str, &str)> {
        self.core
            .part_editing
            .as_ref()
            .map(|(id, name)| (id.as_str(), name.as_str()))
    }
    pub(crate) fn shared_hole_editing(&self) -> Option<(&str, &str)> {
        self.core
            .shared_editing
            .as_ref()
            .map(|(id, name)| (id.as_str(), name.as_str()))
    }
    pub(crate) fn def_list_ui(
        &self,
        ui: &mut egui::Ui,
        texts: &DefTexts,
        rows: &[DefRow],
        search: &mut String,
        view: DefView,
        row_extra: impl FnMut(&mut egui::Ui, usize),
    ) -> Option<DefEvent> {
        crate::library_panel::def_list_ui(self.core.i18n, ui, texts, rows, search, view, row_extra)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pick_def_use(
        &mut self,
        assembly_id: Option<&str>,
        instance_id: Option<&str>,
        select_id: Option<&str>,
        focus_id: Option<&str>,
        label: &str,
        msg_key: &'static str,
        now_sec: f64,
    ) {
        self.exits.push(PartsExit::PickDefUse {
            assembly_id: assembly_id.map(str::to_owned),
            instance_id: instance_id.map(str::to_owned),
            select_id: select_id.map(str::to_owned),
            focus_id: focus_id.map(str::to_owned),
            label: label.to_owned(),
            msg_key,
            now_sec,
        });
    }

    /// `ExecThen` 收尾分派：adapter exec 後以新 core 呼叫，
    /// `rev_after` 是執行後的 doc_rev；成功判斷與解耦前同一時序。
    pub(crate) fn parts_after(&mut self, after: PartsAfter, rev_after: u64) {
        match after {
            PartsAfter::AddPartDone(d, rev_before) => {
                if rev_before != rev_after {
                    self.parts.open = true;
                } else {
                    self.parts.add_dialog = Some(d);
                }
            }
            PartsAfter::EditSaveDone(rev_before) => {
                if rev_before != rev_after {
                    self.clear_part_edit_transients();
                    self.parts.open = true;
                }
            }
            PartsAfter::SolidDone(rev_before) => {
                if rev_before != rev_after {
                    self.parts.open = true;
                    self.exits.push(PartsExit::ClearSubSel);
                    self.clear_selected_instance();
                }
            }
            PartsAfter::AddInstanceDone(rev_before) => {
                if rev_before != rev_after {
                    self.clear_selected_instance();
                }
            }
            PartsAfter::DeletePartDone(part_id, dialog, rev_before) => {
                let done = rev_before != rev_after;
                if done
                    && self
                        .parts
                        .edit_dialog
                        .as_ref()
                        .is_some_and(|d| d.part_id == part_id)
                {
                    self.parts.edit_dialog = None;
                }
                // 編輯對話框按刪除：刪不掉（被引用）保留對話框
                if !done {
                    if let Some(d) = dialog {
                        self.parts.edit_dialog = Some(d);
                    }
                }
            }
            PartsAfter::RestoreEdit(d) => self.parts.edit_dialog = Some(d),
            PartsAfter::EditColorDone(mut d, hex, rev_before) => {
                if rev_before != rev_after {
                    match hex {
                        Some(hex) => d.hex = hex,
                        None => d.hex.clear(),
                    }
                }
                self.parts.edit_dialog = Some(d);
            }
            PartsAfter::BeginEditDone(rev_before) => {
                if rev_before != rev_after {
                    self.clear_part_edit_transients();
                    self.parts.open = false;
                    self.exits.push(PartsExit::ShowExploded);
                    self.exits.push(PartsExit::PendingFit);
                }
            }
            PartsAfter::CancelEditDone(rev_before) => {
                if rev_before != rev_after {
                    self.clear_part_edit_transients();
                    self.parts.open = true;
                }
            }
            PartsAfter::ImportDone(rev_before) => {
                if rev_before != rev_after {
                    self.exits.push(PartsExit::PendingFit);
                    self.exits.push(PartsExit::ShowExploded);
                    self.assembly.selected_instance = None;
                    if let Some(id) = self.selection().first().cloned() {
                        self.assembly.collapsed_remove(&id);
                    }
                }
            }
            PartsAfter::ReimportDone(rev_before) => {
                if rev_before != rev_after {
                    self.validate_selected_instance();
                }
            }
        }
    }
}

impl<'a> PartsCtx<'a> {
    /// 是否有零件庫對話框開著（main 用來停用快捷鍵，比照組裝對話框）。
    pub(crate) fn parts_dialog_open(&self) -> bool {
        self.parts.add_dialog.is_some()
            || self.parts.edit_dialog.is_some()
            || self.parts.reimport_dialog.is_some()
    }

    // ---------- 納入零件庫 ----------

    /// 組裝樹 proto 列「納入零件庫」入口：開確認對話框（還不 exec）。
    pub(crate) fn open_add_part_dialog(&mut self, assembly_id: String, proto_id: u32) {
        let Some(a) = self.doc().assembly(&assembly_id) else {
            return;
        };
        let proto_name = a
            .protos
            .iter()
            .find(|p| p.proto_id == proto_id)
            .and_then(|p| p.name.clone());
        // 名稱預設：proto 有名稱就用名稱，沒有用「零件 #n」（與組裝樹顯示一致）
        let name = proto_name.unwrap_or_else(|| {
            self.tr_args("panel.assembly.part", &[("n", &(proto_id + 1).to_string())])
        });
        let source_name = a.source_name.clone();
        let link_count = a.instances.iter().filter(|i| i.proto_id == proto_id).count();
        self.parts.add_dialog = Some(AddPartDialog {
            kind: AddPartKind::Assembly { assembly_id, proto_id, source_name, link_count },
            name,
        });
    }

    /// 下方情境工具列「變零件」入口：開確認對話框（還不轉換）。
    /// 名稱預設用實體目前的顯示名稱。
    pub(crate) fn open_add_solid_part_dialog(&mut self, solid_id: String) {
        if self.part_editing().is_some() {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        let Some(node @ SceneNode::Solid(_)) = self.doc().find(&solid_id) else {
            return;
        };
        let solid_name = crate::panels::node_label(node, self.i18n());
        self.parts.add_dialog = Some(AddPartDialog {
            kind: AddPartKind::Solid { solid_id, solid_name: solid_name.clone() },
            name: solid_name,
        });
    }

    fn add_part_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.parts.add_dialog.take() else {
            return;
        };
        // 先算好顯示文字，對話框 closure 只用區域變數與 d 的欄位
        let title = self.tr("dialog.parts.add_title").to_owned();
        let body = match &d.kind {
            AddPartKind::Assembly { source_name, link_count, .. } => self.tr_args(
                "dialog.parts.add_body",
                &[
                    ("source", source_name.as_str()),
                    ("count", &link_count.to_string()),
                ],
            ),
            AddPartKind::Solid { solid_name, .. } => self.tr_args(
                "dialog.parts.add_solid_body",
                &[("name", solid_name.as_str())],
            ),
        };
        let name_label = self.tr("dialog.parts.name_label").to_owned();
        let ok_label = self.tr("dialog.confirm.ok").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();
        // 不用 Enter 確認：名稱欄打中文時 Enter 是選字，誤觸會直接納入
        let mut action = AddAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = AddAction::Cancel;
        }
        egui::Modal::new(egui::Id::unique("parts_add_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.label(RichText::new(body.as_str()).size(12.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([240.0, 24.0], egui::TextEdit::singleline(&mut d.name));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(ok_label.as_str()).clicked() {
                    action = AddAction::Confirm;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = AddAction::Cancel;
                }
            });
        });
        match action {
            AddAction::None => self.parts.add_dialog = Some(d),
            AddAction::Cancel => {
                // 取消不留殘留（不 exec、不建條目）
                self.set_ok(self.tr("msg.parts.add_cancelled").to_owned());
            }
            AddAction::Confirm => {
                // 先把 kind 裡要用的值複製出來，之後才能把 d 放回對話框
                let confirm = match &d.kind {
                    AddPartKind::Assembly { assembly_id, proto_id, .. } => {
                        (Some((assembly_id.clone(), *proto_id)), None)
                    }
                    AddPartKind::Solid { solid_id, .. } => (None, Some(solid_id.clone())),
                };
                match confirm {
                (Some((assembly_id, proto_id)), _) => {
                    // 成功就打開零件庫面板；失敗保留對話框（收尾見 parts_after）
                    let rev = self.core.doc_rev;
                    self.exec_then(
                        Command::AddPartToLibrary {
                            assembly_id,
                            proto_id,
                            name: d.name.clone(),
                        },
                        PartsAfter::AddPartDone(d, rev),
                    );
                }
                (_, Some(solid_id)) => {
                    if d.name.trim().is_empty() {
                        self.set_err(self.tr("err.parts.name_blank").to_owned());
                        self.parts.add_dialog = Some(d);
                    } else if self.parts.pending_solid.is_some() {
                        self.set_err(self.tr("err.parts.solid_busy").to_owned());
                        self.parts.add_dialog = Some(d);
                    } else {
                        // 幾何先送背景 worker 匯出 STEP＋解析驗證，
                        // 回來才 exec；失敗不留殘留、原實體不動
                        let geom = match self.doc().find(&solid_id) {
                            Some(SceneNode::Solid(s)) => s.geom.clone(),
                            _ => {
                                self.set_err(self.tr("err.parts.solid_missing").to_owned());
                                return;
                            }
                        };
                        let request_id = *self.next_req_id;
                        *self.next_req_id += 1;
                        self.parts.pending_solid = Some(PendingSolidPart {
                            request_id,
                            solid_id,
                            name: d.name.trim().to_owned(),
                            doc_rev: self.core.doc_rev,
                        });
                        self.worker.submit(WorkerTask::SolidPartStep {
                            request_id,
                            geom,
                            matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
                        });
                        self.set_ok(self.tr("msg.parts.solid_converting").to_owned());
                    }
                }
                (None, None) => {}
                }
            }
        }
    }

    /// 一般實體 STEP 匯出解析完成（main poll_worker 分流過來）：
    /// 文件沒被改過才 exec 轉換；失敗或文件已變都不留殘留。
    pub(crate) fn solid_part_step_done(
        &mut self,
        request_id: u64,
        result: Result<(String, String, StepAssembly), String>,
    ) {
        // 零件編輯存回的結果（與納入零件庫共用 worker 任務，以 request_id 分流）
        if let Some(pending) = self.parts.pending_edit_save.take_if(|p| p.request_id == request_id) {
            if pending.doc_rev != self.core.doc_rev {
                self.set_err(self.tr("err.parts.edit_changed").to_owned());
                return;
            }
            match result {
                Ok((data, hash, asm)) => {
                    // 存回成功清暫態並開面板；失敗留在編輯場景（收尾見 parts_after）
                    let rev = self.core.doc_rev;
                    self.exec_then(
                        Command::SavePartEdit { data, hash, asm },
                        PartsAfter::EditSaveDone(rev),
                    );
                }
                Err(e) => {
                    let detail = crate::core_msg::localize_all(self.i18n(), &e);
                    self.set_err(self.tr_args("err.parts.edit_failed", &[("e", detail.as_str())]));
                }
            }
            return;
        }
        let Some(pending) = self.parts.pending_solid.take_if(|p| p.request_id == request_id) else {
            return;
        };
        if pending.doc_rev != self.core.doc_rev {
            self.set_err(self.tr("err.parts.solid_changed").to_owned());
            return;
        }
        match result {
            Ok((data, hash, asm)) => {
                // 成功開面板並清失效面選取（收尾見 parts_after）
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::AddSolidToLibrary {
                        solid_id: pending.solid_id.clone(),
                        name: pending.name.clone(),
                        data,
                        hash,
                        source_name: format!("{}.step", pending.name),
                        asm,
                    },
                    PartsAfter::SolidDone(rev),
                );
            }
            Err(e) => {
                let detail = crate::core_msg::localize_all(self.i18n(), &e);
                self.set_err(self.tr_args("err.parts.solid_failed", &[("e", detail.as_str())]));
            }
        }
    }

    // ---------- 零件庫面板 ----------

    /// 零件庫浮動視窗（比照 panels.rs exploded_window_ui 的 egui::Window 寫法，
    /// 預設位置在爆炸圖視窗右側、與共用孔／螺紋孔視窗錯開；窄畫面縮寬並改放左上偏下，
    /// constrain_to 保證收進畫面內）。只留零件定義清單＋管理樹，
    /// 共用孔已移出本視窗、獨立成窗。
    pub(crate) fn parts_panel_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        // 編輯零件期間原零件庫收起來了，面板只顯示提示（上方橫幅負責完成／取消）
        if !self.parts.open {
            return;
        }
        if self.part_editing().is_some() || self.shared_hole_editing().is_some() {
            ui.weak(self.tr("panel.dock.editing_busy"));
            return;
        }
        let ctx = ui.ctx().clone();
        // 先算好每列的顯示資料（owned），closure 內只收集點擊，之後才 exec
        let add_label = self.tr("panel.parts.add_instance").to_owned();
        let add_hover = self.tr("panel.parts.add_instance_hover").to_owned();
        let edit_label = self.tr("panel.parts.edit").to_owned();
        let edit_geom_label = self.tr("panel.parts.edit_geometry").to_owned();
        let edit_geom_hover = self.tr("panel.parts.edit_geometry_hover").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let delete_hover = self.tr("panel.parts.delete_hover").to_owned();
        let no_color = self.tr("panel.parts.no_color").to_owned();
        let mut refs: Vec<Vec<PartInstanceRef>> = Vec::new();
        let rows: Vec<DefRow> = self.doc()
            .part_library
            .parts
            .iter()
            .map(|p| {
                // 管理樹：此定義的全部零件（零件節點＋連結的組裝實例）
                let instances = collect_part_instances(&self.doc().nodes, &p.part_id);
                let uses = instances.iter().map(|r| self.part_instance_use(r)).collect();
                let count = instances.len().to_string();
                refs.push(instances);
                DefRow {
                    id: p.part_id.clone(),
                    name: p.name.clone(),
                    badge: DefBadge::Swatch {
                        color: p.color.clone(),
                        hover: p.color.clone().unwrap_or_else(|| no_color.clone()),
                    },
                    buttons: vec![
                        DefButton::new(add_label.as_str()).hover(add_hover.as_str()),
                        DefButton::new(edit_geom_label.as_str()).hover(edit_geom_hover.as_str()),
                        DefButton::new(edit_label.as_str()),
                        DefButton::new(delete_label.as_str()).hover(delete_hover.as_str()),
                    ],
                    detail: self.tr_args(
                        "panel.parts.row_detail",
                        &[
                            ("source", p.source_name.as_str()),
                            ("proto", &(p.proto_id + 1).to_string()),
                            ("refs", count.as_str()),
                        ],
                    ),
                    uses_header: self.tr_args("panel.parts.instances_header", &[("count", count.as_str())]),
                    uses,
                }
            })
            .collect();
        let texts = DefTexts {
            heading: None,
            empty: self.tr("panel.parts.empty").to_owned(),
            empty_hint: self.tr("panel.parts.empty_hint").to_owned(),
            delete_use: String::new(),
            use_prefix: None,
            uses_empty: self.tr("panel.dock.parts_none").to_owned(),
        };
        let mut search = std::mem::take(&mut self.parts.search);
        let mut event = None;
        if view == DefView::Defs {
            dock_scroll(ui, "parts_library_scroll", |ui| {
                event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |_, _| {});
            });
        } else {
            event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |_, _| {});
        }
        self.parts.search = search;
        let Some(event) = event else { return };
        match event {
            DefEvent::Button { row, button } => {
                let part_id = rows[row].id.clone();
                match button {
                    0 => {
                        // 新零件在原點；成功清實例選取（收尾見 parts_after）
                        let rev = self.core.doc_rev;
                        self.exec_then(
                            Command::AddInstance { part_id, t: Transform::default() },
                            PartsAfter::AddInstanceDone(rev),
                        );
                    }
                    1 => self.begin_part_edit(part_id),
                    2 => self.open_edit_part_dialog(part_id),
                    _ => self.delete_part(part_id, None),
                }
            }
            DefEvent::PickUse { row, item } => {
                let reference = &refs[row][item];
                let label = rows[row].uses[item].label.clone();
                // 定位：只框住這一顆（組裝實例亦然）
                let now_sec = ctx.input(|i| i.time);
                self.pick_def_use(
                    reference.assembly_id.as_deref(),
                    Some(reference.node_id.as_str()),
                    Some(reference.top_id.as_str()),
                    Some(reference.node_id.as_str()),
                    &label,
                    "msg.parts.located",
                    now_sec,
                );
            }
            DefEvent::DeleteUse { .. } => {}
        }
    }

    /// 管理樹一列：零件的顯示名（隱藏的加標記）、位置與是否選取中。
    fn part_instance_use(&self, reference: &PartInstanceRef) -> DefUse {
        let label = match &reference.assembly_id {
            Some(aid) => self
                .assembly_instance_label(aid, &reference.node_id)
                .unwrap_or_else(|| reference.name.clone()),
            None => self.doc()
                .find(&reference.node_id)
                .map(|n| crate::panels::node_label(n, self.i18n()))
                .unwrap_or_else(|| reference.name.clone()),
        };
        let label = if reference.hidden {
            self.tr_args("panel.tree.item_hidden", &[("icon", "◇"), ("label", label.as_str())])
        } else {
            label
        };
        let detail = self.tr_args(
            "panel.assembly.position",
            &[
                ("x", &format!("{:.1}", reference.position[0])),
                ("y", &format!("{:.1}", reference.position[1])),
                ("z", &format!("{:.1}", reference.position[2])),
            ],
        );
        // 群組內的零件選取的是頂層群組（比照物件樹），
        // 同群組的零件列會一起呈選取色；組裝實例精確比對
        let selected = match &reference.assembly_id {
            Some(aid) => self
                .assembly
                .selected_instance
                .as_ref()
                .is_some_and(|(a, i)| a == aid && i == &reference.node_id),
            None => self.selection().iter().any(|s| s == &reference.top_id),
        };
        DefUse { label, detail, selected, pickable: true, deletable: false }
    }

    /// 刪除零件（面板與編輯對話框共用）：被引用時 session Err 訊息會顯示；
    /// 成功且編輯對話框正開著這個零件就一併關掉（收尾見 parts_after）。
    fn delete_part(&mut self, part_id: String, dialog: Option<EditPartDialog>) {
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::DeletePart { part_id: part_id.clone() },
            PartsAfter::DeletePartDone(part_id, dialog, rev),
        );
    }

    // ---------- 編輯零件 ----------

    fn open_edit_part_dialog(&mut self, part_id: String) {
        let Some(part) = self.doc().part(&part_id) else {
            return;
        };
        self.parts.edit_dialog = Some(EditPartDialog {
            part_id,
            name: part.name.clone(),
            hex: part.color.clone().unwrap_or_default(),
        });
    }

    fn edit_part_dialog_ui(&mut self, ctx: &Context) {
        // 零件已不存在（刪除／復原）就關掉對話框，不留失效狀態
        let stale = self
            .parts
            .edit_dialog
            .as_ref()
            .is_some_and(|d| self.doc().part(&d.part_id).is_none());
        if stale {
            self.parts.edit_dialog = None;
            return;
        }
        let Some(mut d) = self.parts.edit_dialog.take() else {
            return;
        };
        let part_name = self.doc()
            .part(&d.part_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let title = self.tr_args("dialog.parts.edit_title", &[("name", part_name.as_str())]);
        let name_label = self.tr("dialog.parts.name_label").to_owned();
        let rename_label = self.tr("dialog.parts.rename_apply").to_owned();
        let color_label = self.tr("dialog.parts.default_color").to_owned();
        let hex_label = self.tr("panel.inspector.hex").to_owned();
        let color_apply_label = self.tr("dialog.parts.color_apply").to_owned();
        let color_clear_label = self.tr("dialog.parts.color_clear").to_owned();
        let reimport_label = self.tr("dialog.parts.reimport_geometry").to_owned();
        let reimport_hover = self.tr("dialog.parts.reimport_hover").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let delete_hover = self.tr("panel.parts.delete_hover").to_owned();
        let close_label = self.tr("dialog.confirm.cancel").to_owned();
        let no_color = self.tr("panel.parts.no_color").to_owned();
        let current_color = self.doc()
            .part(&d.part_id)
            .and_then(|p| p.color.clone());

        let mut action = EditAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = EditAction::Close;
        }
        egui::Modal::new(egui::Id::unique("parts_edit_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([220.0, 24.0], egui::TextEdit::singleline(&mut d.name));
                if ui.button(rename_label.as_str()).clicked() {
                    action = EditAction::Rename;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                crate::library_panel::color_swatch(
                    ui,
                    current_color.as_deref(),
                    current_color.as_deref().unwrap_or(no_color.as_str()),
                );
                ui.label(RichText::new(color_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
            });
            // 既有色票元件（inspector 同款）：點色票直接套用為預設顏色
            if let Some(hex) = palette_swatches(ui, current_color.as_deref().unwrap_or("")) {
                action = EditAction::SetColor(hex);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(hex_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([90.0, 24.0], egui::TextEdit::singleline(&mut d.hex));
                if ui.button(color_apply_label.as_str()).clicked() {
                    action = EditAction::SetColor(d.hex.clone());
                }
                if ui.button(color_clear_label.as_str()).clicked() {
                    action = EditAction::ClearColor;
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(reimport_label.as_str())
                    .on_hover_text(reimport_hover.as_str())
                    .clicked()
                {
                    action = EditAction::Reimport;
                }
                if ui
                    .button(delete_label.as_str())
                    .on_hover_text(delete_hover.as_str())
                    .clicked()
                {
                    action = EditAction::Delete;
                }
                if ui.button(close_label.as_str()).clicked() {
                    action = EditAction::Close;
                }
            });
        });
        match action {
            EditAction::None => self.parts.edit_dialog = Some(d),
            EditAction::Close => {}
            EditAction::Rename => {
                self.exec_then(
                    Command::RenamePart {
                        part_id: d.part_id.clone(),
                        name: d.name.clone(),
                    },
                    PartsAfter::RestoreEdit(d),
                );
            }
            EditAction::SetColor(hex) => {
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::SetPartColor {
                        part_id: d.part_id.clone(),
                        color: Some(hex.clone()),
                    },
                    PartsAfter::EditColorDone(d, Some(hex), rev),
                );
            }
            EditAction::ClearColor => {
                let rev = self.core.doc_rev;
                self.exec_then(
                    Command::SetPartColor {
                        part_id: d.part_id.clone(),
                        color: None,
                    },
                    PartsAfter::EditColorDone(d, None, rev),
                );
            }
            EditAction::Reimport => {
                // 關掉編輯對話框再選檔，避免兩個對話框疊在一起；
                // 選檔取消時從零件庫面板再按「編輯」即可
                self.pick_part_reimport_file(d.part_id.clone());
            }
            EditAction::Delete => {
                // 刪不掉（被引用）時保留編輯對話框（收尾見 parts_after）
                let part_id = d.part_id.clone();
                self.delete_part(part_id, Some(d));
            }
        }
    }

    // ---------- 重新匯入零件幾何 ----------

    /// 選 STEP 檔重新匯入零件：沿用組裝匯入的選檔流程（桌面 rfd、
    /// WASM web::pick_file），target 以 `part:<id>` 編碼分流。
    fn pick_part_reimport_file(&mut self, part_id: String) {
        self.pick_assembly_file(Some(format!("part:{part_id}")));
    }

    /// 背景解析完成（由 assembly_import_done 分流過來）：開 proto 選擇
    /// 對話框，確認才 exec；解析失敗開錯誤對話框，舊零件不動。
    pub(crate) fn part_reimport_parsed(
        &mut self,
        part_id: String,
        file: String,
        path: Option<String>,
        text: String,
        hash: String,
        result: Result<StepAssembly, String>,
    ) {
        let current_proto = self.doc()
            .part(&part_id)
            .map(|p| p.proto_id)
            .unwrap_or(0);
        let (payload, selected_proto) = match result {
            Ok(asm) if asm.instances.is_empty() || asm.proto_count == 0 => {
                (ReimportPayload::NoInstances, 0)
            }
            Ok(asm) => {
                let selected = if current_proto < asm.proto_count { current_proto } else { 0 };
                (ReimportPayload::Parsed(asm), selected)
            }
            Err(e) => (ReimportPayload::ParseFailed(e), 0),
        };
        self.parts.open = true;
        self.parts.reimport_dialog = Some(ReimportPartDialog {
            part_id,
            file,
            path,
            text,
            hash,
            payload,
            selected_proto,
        });
    }

    fn reimport_part_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.parts.reimport_dialog.take() else {
            return;
        };
        let part_name = self.doc()
            .part(&d.part_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let title = self.tr_args("dialog.parts.reimport_title", &[("name", part_name.as_str())]);
        let body = self.tr_args("dialog.parts.reimport_body", &[("file", d.file.as_str())]);
        // proto 列（標籤＋實例數）先算好 owned，closure 只處理 radio 選擇
        let proto_rows: Vec<(u32, String)> = match &d.payload {
            ReimportPayload::Parsed(asm) => (0..asm.proto_count)
                .map(|proto_id| {
                    let count = asm.instances.iter().filter(|i| i.proto_id == proto_id).count();
                    let label = self.tr_args(
                        "dialog.assembly_import.proto_line",
                        &[("n", &(proto_id + 1).to_string()), ("count", &count.to_string())],
                    );
                    (proto_id, label)
                })
                .collect(),
            _ => Vec::new(),
        };
        let error: Option<String> = match &d.payload {
            ReimportPayload::Parsed(_) => None,
            ReimportPayload::ParseFailed(e) => {
                let detail = crate::core_msg::localize_all(self.i18n(), e);
                Some(format!("{}\n{detail}", self.tr("err.assembly.parse_failed")))
            }
            ReimportPayload::NoInstances => Some(self.tr("err.parts.no_instances").to_owned()),
        };
        let can_confirm = error.is_none();
        let ok_label = self.tr("dialog.confirm.ok").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();
        let reselect_label = self.tr("dialog.assembly_import.reselect").to_owned();

        let mut action = ReimportAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = ReimportAction::Cancel;
        } else if can_confirm && ctx.input(|i| i.key_pressed(Key::Enter)) {
            action = ReimportAction::Confirm;
        }
        egui::Modal::new(egui::Id::unique("parts_reimport_dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.label(RichText::new(body.as_str()).size(12.0));
            if let Some(err) = &error {
                ui.label(
                    RichText::new(err.as_str())
                        .size(12.5)
                        .color(Color32::from_rgb(190, 40, 40)),
                );
            }
            if !proto_rows.is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("parts_reimport_proto_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (proto_id, label) in &proto_rows {
                            ui.radio_value(&mut d.selected_proto, *proto_id, label.as_str());
                        }
                    });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_confirm, egui::Button::new(ok_label.as_str()))
                    .clicked()
                {
                    action = ReimportAction::Confirm;
                }
                if error.is_some() && ui.button(reselect_label.as_str()).clicked() {
                    action = ReimportAction::Reselect;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = ReimportAction::Cancel;
                }
            });
        });
        match action {
            ReimportAction::None => self.parts.reimport_dialog = Some(d),
            ReimportAction::Cancel => {
                self.set_ok(self.tr("msg.parts.reimport_cancelled").to_owned());
            }
            ReimportAction::Reselect => {
                self.pick_part_reimport_file(d.part_id.clone());
            }
            ReimportAction::Confirm => {
                if let ReimportPayload::Parsed(asm) = d.payload {
                    // exec 失敗（例如零件已被刪）時錯誤訊息由 exec 顯示；
                    // asm 已被消耗不還原對話框，使用者可重新選檔再試
                    self.exec(Command::ReimportPart {
                        part_id: d.part_id.clone(),
                        data: d.text.clone(),
                        hash: d.hash.clone(),
                        name: d.file.clone(),
                        path: d.path.clone(),
                        proto_id: d.selected_proto,
                        asm,
                    });
                }
            }
        }
    }

    // ---------- 編輯零件幾何 ----------

    /// 進入／離開編輯場景時清掉綁在舊文件上的暫態工具狀態，
    /// 避免選取／草圖／特徵預覽指向不存在的節點。
    fn clear_part_edit_transients(&mut self) {
        // 跨領域暫態（草圖／特徵／排列／面選取／gizmo／孔工具／inspector）
        // 走出口由 adapter 清；實例選取是自己狀態，直接清。
        self.clear_selected_instance();
        self.exits.push(PartsExit::ClearTransients);
    }

    /// 是否有非同步作業或工具狀態會和編輯場景切換打架。
    fn part_edit_busy(&self) -> bool {
        self.core.pending_bools
            || self.core.pending_verify
            || self.core.step_parsing
            || self.assembly.pending.is_some()
            || self.assembly.dialog.is_some()
            || self.parts.pending_solid.is_some()
            || self.parts.pending_edit_save.is_some()
            || self.parts_dialog_open()
            || self.core.holes_dialog_open
            || self.core.sketch_active
            || self.core.feature_active
            || self.core.arrange_active
    }

    /// 零件庫面板「編輯幾何」入口：切到獨立編輯場景（原文件收起來）。
    fn begin_part_edit(&mut self, part_id: String) {
        if self.part_editing().is_some() || self.part_edit_busy() {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        // 成功收尾（清暫態、關零件庫、開爆炸圖、自動取景）見 parts_after；
        // 共用孔／螺紋孔視窗不關（0.23.1，編輯場景已種入規格／定義）
        let rev = self.core.doc_rev;
        self.exec_then(Command::BeginPartEdit { part_id }, PartsAfter::BeginEditDone(rev));
    }

    /// 編輯中橫幅：顯示正在編輯哪個零件＋完成／取消（手機也好點的大按鈕）。
    pub(crate) fn part_edit_banner_ui(&mut self, ctx: &Context, stage: Rect) {
        // 巢狀編輯共用孔草圖時先讓草圖橫幅顯示，完成／取消零件
        // 編輯等草圖編輯結束（session 也擋下）
        if self.shared_hole_editing().is_some() {
            return;
        }
        let Some((_, part_name)) = self.part_editing() else {
            return;
        };
        let part_name = part_name.to_owned();
        let saving = self.parts.pending_edit_save.is_some();
        let title = self.tr_args("panel.parts.editing_title", &[("name", part_name.as_str())]);
        let hint = self.tr(if saving {
            "panel.parts.editing_saving"
        } else {
            "panel.parts.editing_hint"
        })
        .to_owned();
        let finish_label = self.tr("panel.parts.edit_finish").to_owned();
        let cancel_label = self.tr("panel.parts.edit_cancel").to_owned();
        let mut action = 0u8; // 1=完成 2=取消
        egui::Window::new(title)
            .default_pos(egui::pos2(stage.center().x - 170.0, stage.top() + 10.0))
            .default_width(340.0)
            .resizable(false)
            .collapsible(false)
            .constrain_to(stage)
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(RichText::new(hint.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!saving, egui::Button::new(finish_label.as_str()))
                        .clicked()
                    {
                        action = 1;
                    }
                    if ui
                        .add_enabled(!saving, egui::Button::new(cancel_label.as_str()))
                        .clicked()
                    {
                        action = 2;
                    }
                });
            });
        match action {
            1 => self.finish_part_edit(),
            2 => self.cancel_part_edit(),
            _ => {}
        }
    }

    /// 完成編輯：編輯場景必須恰好一顆實體（草圖不算），世界擺放烘進
    /// 幾何送背景 worker 匯出 STEP 驗證，回來才 exec 存回。
    fn finish_part_edit(&mut self) {
        if self.part_editing().is_none()
            || self.shared_hole_editing().is_some()
            || self.parts.pending_edit_save.is_some()
        {
            return;
        }
        if self.core.pending_bools || self.core.pending_verify {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        // 收集編輯場景的實體；組裝／零件幾何存回時會遺失，直接擋下
        fn collect(nodes: &[SceneNode], solids: &mut Vec<String>, has_assembly: &mut bool) {
            for n in nodes {
                match n {
                    SceneNode::Solid(s) => solids.push(s.id.clone()),
                    SceneNode::Group(g) => collect(&g.children, solids, has_assembly),
                    SceneNode::Assembly(_) | SceneNode::Instance(_) => *has_assembly = true,
                    SceneNode::Sketch(_) => {}
                }
            }
        }
        let mut solids = Vec::new();
        let mut has_assembly = false;
        collect(&self.doc().nodes, &mut solids, &mut has_assembly);
        if has_assembly {
            self.set_err(self.tr("err.parts.edit_has_assembly").to_owned());
            return;
        }
        let [solid_id] = solids.as_slice() else {
            let key = if solids.is_empty() {
                "err.parts.edit_no_solid"
            } else {
                "err.parts.edit_multi_solid"
            };
            self.set_err(self.tr(key).to_owned());
            return;
        };
        let solid_id = solid_id.clone();
        let Some(SceneNode::Solid(sol)) = self.doc().find(&solid_id) else {
            self.set_err(self.tr("err.parts.edit_no_solid").to_owned());
            return;
        };
        let geom = sol.geom.clone();
        let matrix = self.doc()
            .world_of(&solid_id)
            .map(|m| m.to_cols_array())
            .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let request_id = *self.next_req_id;
        *self.next_req_id += 1;
        self.parts.pending_edit_save = Some(PendingPartEditSave {
            request_id,
            doc_rev: self.core.doc_rev,
        });
        self.worker.submit(WorkerTask::SolidPartStep { request_id, geom, matrix });
        self.set_ok(self.tr("msg.parts.edit_saving").to_owned());
    }

    /// 取消編輯：丟掉編輯場景，原文件原樣還原。
    fn cancel_part_edit(&mut self) {
        if self.part_editing().is_none()
            || self.shared_hole_editing().is_some()
            || self.parts.pending_edit_save.is_some()
        {
            return;
        }
        if self.core.pending_bools || self.core.pending_verify {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        let rev = self.core.doc_rev;
        self.exec_then(Command::CancelPartEdit, PartsAfter::CancelEditDone(rev));
    }

    /// 三個零件庫對話框（main 每幀呼叫，位置比照 assembly_dialog_ui）。
    pub(crate) fn parts_dialogs_ui(&mut self, ctx: &Context) {
        self.add_part_dialog_ui(ctx);
        self.edit_part_dialog_ui(ctx);
        self.reimport_part_dialog_ui(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc::{AssemblyInstance, AssemblyNode, GroupNode, InstanceNode};

    fn at(p: [f64; 3]) -> Transform {
        Transform { p, ..Transform::default() }
    }

    fn instance_node(id: &str, part_id: &str, p: [f64; 3]) -> SceneNode {
        SceneNode::Instance(InstanceNode {
            id: id.into(),
            name: id.into(),
            auto: None,
            t: at(p),
            part_id: part_id.into(),
            color: None,
            hidden: false,
            holes: vec![],
            shared_holes: vec![],
            explode_dir: None,
            explode_dist: None,
        })
    }

    fn assembly_instance(id: &str, part_id: Option<&str>, p: [f64; 3]) -> AssemblyInstance {
        let mut matrix = [0.0; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[15] = 1.0;
        matrix[12] = p[0];
        matrix[13] = p[1];
        matrix[14] = p[2];
        AssemblyInstance {
            id: id.into(),
            proto_id: 0,
            matrix,
            name: None,
            parent: None,
            color: None,
            hidden: false,
            part_id: part_id.map(str::to_owned),
            holes: vec![],
            shared_holes: vec![],
            explode_dir: None,
            explode_dist: None,
        }
    }

    #[test]
    fn collect_part_instances_covers_nodes_groups_and_linked_assembly() {
        let nodes = vec![
            SceneNode::Group(GroupNode {
                id: "g1".into(),
                name: "群組".into(),
                auto: None,
                t: at([10.0, 0.0, 0.0]),
                children: vec![instance_node("i1", "p1", [1.0, 2.0, 3.0])],
                hidden: false,
            }),
            SceneNode::Assembly(AssemblyNode {
                id: "a1".into(),
                name: "組裝".into(),
                auto: None,
                t: at([0.0, 20.0, 0.0]),
                source_name: "x.step".into(),
                source_hash: "h".into(),
                source_path: None,
                data: String::new(),
                protos: vec![],
                instances: vec![
                    assembly_instance("inst1", Some("p1"), [5.0, 0.0, 0.0]),
                    // 未連結零件庫的組裝實例不列
                    assembly_instance("inst2", None, [6.0, 0.0, 0.0]),
                    assembly_instance("inst3", Some("other"), [7.0, 0.0, 0.0]),
                ],
                hidden: false,
            }),
            instance_node("i2", "other", [0.0, 0.0, 0.0]),
        ];
        let got = collect_part_instances(&nodes, "p1");
        assert_eq!(got.len(), 2, "{got:?}");
        // 群組內的零件：世界位置含群組變換，選取用頂層群組 id
        assert_eq!(got[0].node_id, "i1");
        assert_eq!(got[0].top_id, "g1");
        assert_eq!(got[0].assembly_id, None);
        assert_eq!(got[0].position, [11.0, 2.0, 3.0]);
        // 連結同零件的組裝實例也列，位置含組裝變換
        assert_eq!(got[1].node_id, "inst1");
        assert_eq!(got[1].assembly_id.as_deref(), Some("a1"));
        assert_eq!(got[1].position, [5.0, 20.0, 0.0]);
        assert!(collect_part_instances(&nodes, "missing").is_empty());
    }
}
