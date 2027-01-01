//! 螺紋孔 UI（V0.21：HoleSpec 改螺紋專用，宿主局部孔＋命名規格）。
//!
//! 入口在上方工具列「物件樹」下拉的「螺紋孔」，與零件庫、共用孔、
//! 爆炸圖四個功能各自獨立視窗。
//!
//! 流程：先設定螺紋規格命名存起來（內建規格與實體螺紋共用
//! 同一份預設表：M3–M20 粗牙、Tr 梯形牙、UNC／UNF，自動帶攻牙
//! 底孔徑與螺距，或客製孔徑／螺距／名稱；深度選貫穿或盲孔）→
//! 按命名孔（規格清單的「打這個螺孔」或控制區的命名按鈕）進入
//! 待鑽狀態，待鑽區可再選這顆孔的貫穿／盲孔深度（預設帶規格值，
//! 每顆孔存自己的深度覆寫）→ 在 3D 視圖點實體或零件的面
//! （一般實體不必先變零件；方向沿面法線）→ session 指令
//! `AddHole` 立即布林切削顯示。打孔工具保持啟用可連打多顆，
//! 按「停止打孔」或 Esc 結束。
//! 切削切真螺旋牙型（底孔為小徑、牙溝切到公稱徑；圈數上限
//! 預設自動＝建議圈數（需要牙長÷螺距：貫穿用估計宿主厚度、
//! 盲孔用深度），規格可自訂上限，實際切削 = min(需要, 上限)，
//! 自訂超過建議值時對話框提示效能影響；螺距未知或參數不合
//! 退回底孔並提示）。孔只影響被點的那個
//! 宿主；改規格內容、批次換規格才一次影響多顆（核心層語義）。
//! 規格視窗內每條規格可展開已打螺孔管理樹（宿主＋位置＋深度），
//! 點一列選取宿主並定位，每列可刪除；零件模板孔分開標示。

use crate::library_panel::{dock_scroll, DefBadge, DefButton, DefEvent, DefRow, DefTexts, DefUse, DefView};
use doc::Doc;
use i18n::I18n;
use doc::{
    suggested_thread_turns, HoleCountersink, HoleDepth, HoleSpec, HoleTarget, PartLibraryEntry,
    SceneNode, ThreadProfile, THREAD_PRESETS,
};
use eframe::egui::{self, Context, Key, RichText};
use glam::{DMat4, DVec3};
use session::{Command, HoleSpecScope};
use std::collections::HashMap;
use ui_kit::{drag_value_length, LIGHT_CAD};

mod spec_dialog;
mod panel;

/// App 內的挖孔 UI 狀態（掛在 `App::holes`，作法比照 `PartsLibraryState`）。
pub(crate) struct HoleState {
    /// 孔規格管理面板（浮動視窗）是否開著。
    pub(crate) open: bool,
    /// 目前選定的命名螺孔規格（打孔用）。
    selected_spec_id: Option<String>,
    /// 打孔工具是否啟用（啟用時點實體或零件的面就打孔）。
    pub(crate) armed: bool,
    /// 待鑽深度選擇：貫穿或盲孔（比照共用孔每次挖時選）。選規格時
    /// 預設帶規格深度，之後使用者可改；每顆打下的孔存自己的覆寫。
    drill_through: bool,
    drill_depth: f64,
    /// 待鑽深度上次同步的（規格 id, 規格深度）：換規格或改規格深度
    /// 時重新帶入規格值，使用者手動改的深度不會被每幀洗掉。
    drill_sync: Option<(String, Option<f64>)>,
    /// 新增／編輯螺紋孔規格對話框。
    dialog: Option<HoleSpecDialog>,
    /// 單一宿主批次換規格的來源／目標規格。
    batch_from: Option<String>,
    batch_to: Option<String>,
    /// 規格管理面板每列「全部改為」的目標規格（key 是來源 spec_id）。
    replace_targets: HashMap<String, String>,
    /// 螺紋孔規格視窗的搜尋字（只是介面狀態，不存檔）。
    search: String,
}

impl HoleState {
    pub(crate) fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }
}

impl Default for HoleState {
    fn default() -> Self {
        Self {
            open: false,
            selected_spec_id: None,
            armed: false,
            drill_through: true,
            drill_depth: 10.0,
            drill_sync: None,
            dialog: None,
            batch_from: None,
            batch_to: None,
            replace_targets: HashMap::new(),
            search: String::new(),
        }
    }
}

/// 新增／編輯螺紋孔規格對話框的欄位（`spec_id=None` 是新增）。
/// `preset` 是 `THREAD_PRESETS` 的索引，`None` 是客製規格；
/// 選內建規格自動帶底孔徑／螺距／標示，之後仍可改孔徑與螺距。
#[derive(Clone)]
pub(crate) struct HoleSpecDialog {
    spec_id: Option<String>,
    preset: Option<usize>,
    name: String,
    /// 名稱還是自動產生的（換規格時跟著換）；使用者改過就不再覆寫。
    name_auto: bool,
    /// 攻牙底孔徑（切削徑）。
    diameter: f64,
    /// 螺紋標示（例如 `M6 × 1.0`）。
    thread: String,
    /// 標示還是自動產生的（改螺距時跟著換）；使用者改過就不再覆寫。
    thread_auto: bool,
    pitch_enabled: bool,
    pitch: f64,
    /// 牙型（與實體螺紋對齊：60° 三角／梯形）；選內建規格自動帶入。
    profile: ThreadProfile,
    /// 左旋（與實體螺紋對齊）；上下導角不適用螺孔（入口倒角走沉孔／埋頭）。
    left_hand: bool,
    through: bool,
    depth: f64,
    /// 牙型圈數上限：未勾選＝自動（建議圈數），勾選＝自訂 `max_turns`。
    max_turns_enabled: bool,
    max_turns: f64,
    countersink_enabled: bool,
    countersink_diameter: f64,
    countersink_depth: f64,
    countersink_conical: bool,
}

/// 一顆已打螺孔的引用。場景宿主（一般實體／零件節點／組裝實例）
/// 有 `target`（刪除用）、`top_id`（選取狀態判斷，群組內以頂層
/// 比照物件樹）與 `focus_id`（flatten 的 FlatSolid::id，定位框選
/// 用），`position` 是世界座標。零件模板（`template_part` 有值）
/// 是變零件當下存進零件定義的螺孔藍圖，新增零件時複製繼承——它
/// 本身不在場景中、不是一顆已打的孔，所以不計入已打數、不可
/// 點選定位、也沒有刪除指令（刪場景零件上的繼承孔不會改模板）；
/// 呈現時分開標示，避免與繼承它的零件上的孔重複計數。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HoleUseRef {
    pub(crate) host_name: String,
    pub(crate) top_id: Option<String>,
    pub(crate) focus_id: Option<String>,
    pub(crate) assembly_id: Option<String>,
    pub(crate) target: Option<HoleTarget>,
    pub(crate) hole_id: String,
    /// 場景宿主為世界座標；模板為原型局部座標（無場景位置）。
    pub(crate) position: [f64; 3],
    /// 生效深度（這顆孔的覆寫優先，沒有覆寫用規格深度）：
    /// `None` 貫穿、`Some(mm)` 盲孔深。
    pub(crate) depth: Option<f64>,
    pub(crate) template_part: Option<String>,
}

/// 彙整某規格的全部已打螺孔：場景節點（一般實體／零件節點／組裝
/// 實例，遞迴群組）在前，零件定義模板在後。純函式，順序與場景
/// 樹一致。
pub(crate) fn collect_hole_uses(
    nodes: &[SceneNode],
    templates: &[PartLibraryEntry],
    spec: &HoleSpec,
) -> Vec<HoleUseRef> {
    fn walk(
        nodes: &[SceneNode],
        spec: &HoleSpec,
        top_id: Option<&str>,
        parent: DMat4,
        out: &mut Vec<HoleUseRef>,
    ) {
        for node in nodes {
            let top = top_id.unwrap_or_else(|| node.id());
            let world = parent * doc::t_to_mat(node.transform());
            // 一般實體與零件節點：宿主就是節點本身
            let own: Option<(&str, &str, &[doc::HoleFeature], HoleTarget)> = match node {
                SceneNode::Solid(s) => Some((
                    s.id.as_str(),
                    s.name.as_str(),
                    &s.holes,
                    HoleTarget::Solid(s.id.clone()),
                )),
                SceneNode::Instance(i) => Some((
                    i.id.as_str(),
                    i.name.as_str(),
                    &i.holes,
                    HoleTarget::Instance { assembly_id: None, instance_id: i.id.clone() },
                )),
                _ => None,
            };
            if let Some((host_id, host_name, holes, target)) = own {
                for hole in holes.iter().filter(|h| h.spec_id == spec.id) {
                    out.push(HoleUseRef {
                        host_name: host_name.to_owned(),
                        top_id: Some(top.to_owned()),
                        focus_id: Some(host_id.to_owned()),
                        assembly_id: None,
                        target: Some(target.clone()),
                        hole_id: hole.id.clone(),
                        position: world
                            .transform_point3(DVec3::from_array(hole.position))
                            .to_array(),
                        depth: hole.effective_depth(spec),
                        template_part: None,
                    });
                }
            }
            match node {
                SceneNode::Assembly(a) => {
                    for inst in &a.instances {
                        let inst_world = world * DMat4::from_cols_array(&inst.matrix);
                        for hole in inst.holes.iter().filter(|h| h.spec_id == spec.id) {
                            out.push(HoleUseRef {
                                host_name: inst.name.clone().unwrap_or_else(|| a.name.clone()),
                                top_id: Some(top.to_owned()),
                                focus_id: Some(inst.id.clone()),
                                assembly_id: Some(a.id.clone()),
                                target: Some(HoleTarget::Instance {
                                    assembly_id: Some(a.id.clone()),
                                    instance_id: inst.id.clone(),
                                }),
                                hole_id: hole.id.clone(),
                                position: inst_world
                                    .transform_point3(DVec3::from_array(hole.position))
                                    .to_array(),
                                depth: hole.effective_depth(spec),
                                template_part: None,
                            });
                        }
                    }
                }
                SceneNode::Group(g) => walk(&g.children, spec, Some(top), world, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, spec, None, DMat4::IDENTITY, &mut out);
    for part in templates {
        for hole in part.holes.iter().filter(|h| h.spec_id == spec.id) {
            out.push(HoleUseRef {
                host_name: part.name.clone(),
                top_id: None,
                focus_id: None,
                assembly_id: None,
                target: None,
                hole_id: hole.id.clone(),
                position: hole.position,
                depth: hole.effective_depth(spec),
                template_part: Some(part.name.clone()),
            });
        }
    }
    out
}

enum ControlAction {
    UseSpec(String),
    ToggleDrill,
    SetHoleSpec { hole_id: String, spec_id: String },
    DeleteHole { hole_id: String },
    BatchHost { from: String, to: String },
}

enum DialogAction {
    None,
    Save,
    Cancel,
}

/// 數字顯示：去掉尾隨的 0（6.0 → "6"、6.5 → "6.5"）。
pub(crate) fn trim_num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// 孔規格下拉選單（打孔選規格、單顆改規格、批次換規格共用）。
fn spec_combo(
    ui: &mut egui::Ui,
    id_salt: &str,
    specs: &[(String, String)],
    selected: &mut Option<String>,
    width: f32,
) {
    let text = selected
        .as_deref()
        .and_then(|id| specs.iter().find(|(sid, _)| sid == id))
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(text)
        .width(width)
        .show_ui(ui, |ui| {
            for (id, name) in specs {
                if ui
                    .selectable_label(selected.as_deref() == Some(id.as_str()), name.as_str())
                    .clicked()
                {
                    *selected = Some(id.clone());
                }
            }
        });
}

/// 孔領域（螺紋孔／共用孔／點選孔）唯讀 core：文件、選取、語系、
/// 單位，加上 adapter 先蒸餾好的編輯中旗標、選取實例、爆炸目標／
/// 百分比、選取宿主厚度估計。anim／camera 只讀借用（顯示世界矩陣
/// 與孔圈投影用），領域不碰 App 其他欄位。
// 為什麼三檔共用一個 context：螺紋孔與共用孔待鑽互斥、擷取後
// 直接待挖、編輯草圖同時解除兩邊待鑽，跨狀態動作本來就綁在一起；
// 分三個 context 只會把這些動作變成出口繞一圈。
pub(crate) struct HolesCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a I18n,
    pub(crate) unit: geom::LengthUnit,
    pub(crate) doc_rev: u64,
    pub(crate) status_err: bool,
    pub(crate) shared_editing: Option<(String, String)>,
    pub(crate) sketch_active: bool,
    pub(crate) feature_active: bool,
    pub(crate) sub_sel_present: bool,
    pub(crate) selected_instance: Option<(String, String)>,
    pub(crate) explode_target: Option<(Option<String>, String)>,
    pub(crate) explode_percent: f64,
    pub(crate) anim: &'a crate::anim_ctrl::AnimState,
    pub(crate) camera: &'a viewport::Camera,
    pub(crate) selected_thickness: Option<f64>,
}

/// 指令執行後要接著做的收尾：adapter exec 後以新 core 回呼
/// `holes_after`，成功／失敗判斷（doc_rev 是否變化、狀態是否錯誤）
/// 與解耦前同一時序，單筆 Undo 不變。
pub(crate) enum HolesAfter {
    HoleSpecSaved(HoleSpecDialog, u64),
    SharedDialogDone(crate::shared_holes::SharedDialog, u64),
    BeginSharedEdit(u64, f64),
    FinishSharedEdit(u64, f64),
    CancelSharedEdit(u64),
    SharedDrilled(String),
}

/// 孔領域出口：狀態列、文件指令、選取同步、開關其他視窗等由
/// adapter 依佇列順序執行，順序與解耦前一致。
pub(crate) enum HolesExit {
    SetOk(String),
    SetErr(String),
    Exec(Command),
    ExecThen(Command, HolesAfter),
    SelectAssemblyInstance(String, String),
    SelectHost(String),
    ToggleSelect(String),
    ClearSelectedInstance,
    ClearSubSel,
    PickDefUse {
        assembly_id: Option<String>,
        instance_id: Option<String>,
        select_id: Option<String>,
        focus_id: Option<String>,
        label: String,
        msg_key: &'static str,
        now_sec: f64,
    },
    EnterSketch(String, f64),
    ClearSketchSession,
    InspectorResync,
    CloseParts,
    ShowExploded,
}

/// 螺紋孔／共用孔／點選孔共用 context：三份自己狀態（互斥待鑽、
/// 擷取後待挖等跨狀態動作直接在這裡完成）＋唯讀 core＋出口佇列。
pub(crate) struct HolesCtx<'a> {
    pub(crate) holes: &'a mut HoleState,
    pub(crate) shared: &'a mut crate::shared_holes::SharedHoleState,
    pub(crate) picked: &'a mut Option<crate::hole_pick::PickedHole>,
    pub(crate) core: HolesCore<'a>,
    pub(crate) exits: &'a mut Vec<HolesExit>,
}

impl<'a> HolesCtx<'a> {
    pub(crate) fn doc(&self) -> &'a Doc {
        self.core.doc
    }
    pub(crate) fn selection(&self) -> &'a [String] {
        self.core.selection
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
        self.exits.push(HolesExit::SetOk(msg.into()));
    }
    pub(crate) fn set_err(&mut self, msg: impl Into<String>) {
        self.exits.push(HolesExit::SetErr(msg.into()));
    }
    pub(crate) fn exec(&mut self, cmd: Command) {
        self.exits.push(HolesExit::Exec(cmd));
    }
    pub(crate) fn exec_then(&mut self, cmd: Command, after: HolesAfter) {
        self.exits.push(HolesExit::ExecThen(cmd, after));
    }
    pub(crate) fn shared_hole_editing(&self) -> Option<(&str, &str)> {
        self.core
            .shared_editing
            .as_ref()
            .map(|(id, name)| (id.as_str(), name.as_str()))
    }
    pub(crate) fn explode_edit_target(&self) -> Option<(Option<String>, String)> {
        self.core.explode_target.clone()
    }
    pub(crate) fn assembly_instance_for_pick(
        &self,
        top_id: &str,
        solid_id: &str,
    ) -> Option<String> {
        self.doc()
            .assembly(top_id)
            .filter(|a| a.instances.iter().any(|i| i.id == solid_id))
            .map(|_| solid_id.to_owned())
    }
    pub(crate) fn hole_use_label(
        &self,
        template_part: Option<&str>,
        assembly_id: Option<&str>,
        focus_id: Option<&str>,
        host_name: &str,
    ) -> String {
        crate::library_panel::hole_use_label(
            self.core.doc,
            self.core.i18n,
            template_part,
            assembly_id,
            focus_id,
            host_name,
        )
    }
    pub(crate) fn hole_use_detail(&self, position: [f64; 3], depth: Option<f64>) -> String {
        crate::library_panel::hole_use_detail(self.core.i18n, position, depth)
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
        self.exits.push(HolesExit::PickDefUse {
            assembly_id: assembly_id.map(str::to_owned),
            instance_id: instance_id.map(str::to_owned),
            select_id: select_id.map(str::to_owned),
            focus_id: focus_id.map(str::to_owned),
            label: label.to_owned(),
            msg_key,
            now_sec,
        });
    }
    pub(crate) fn select_assembly_instance(&mut self, assembly_id: String, instance_id: String) {
        self.exits
            .push(HolesExit::SelectAssemblyInstance(assembly_id, instance_id));
    }
    pub(crate) fn clear_selected_instance(&mut self) {
        self.exits.push(HolesExit::ClearSelectedInstance);
    }
    pub(crate) fn clear_sub_sel(&mut self) {
        self.exits.push(HolesExit::ClearSubSel);
    }
    pub(crate) fn select_host(&mut self, id: String) {
        self.exits.push(HolesExit::SelectHost(id));
    }

    /// `ExecThen` 收尾分派：adapter exec 後以新 core 呼叫，
    /// `rev_after` 是執行後的 doc_rev。
    // 為什麼不用「出口全排隊、最後才 exec」：存檔失敗要保留對話框、
    // 擷取成功要接著待挖，收尾必須看到 exec 結果；ExecThen 讓
    // adapter 先 exec 再以新 core 回呼，時序與單筆 Undo 不變。
    pub(crate) fn holes_after(&mut self, after: HolesAfter, rev_after: u64) {
        match after {
            HolesAfter::HoleSpecSaved(d, rev_before) => {
                self.hole_spec_saved(d, rev_before, rev_after)
            }
            HolesAfter::SharedDialogDone(d, rev_before) => {
                self.shared_dialog_done(d, rev_before, rev_after)
            }
            HolesAfter::BeginSharedEdit(rev_before, now_sec) => {
                self.begin_shared_edit_done(rev_before, rev_after, now_sec)
            }
            HolesAfter::FinishSharedEdit(rev_before, now_sec) => {
                self.finish_shared_edit_done(rev_before, rev_after, now_sec)
            }
            HolesAfter::CancelSharedEdit(rev_before) => {
                self.cancel_shared_edit_done(rev_before, rev_after)
            }
            HolesAfter::SharedDrilled(name) => self.shared_drilled(name),
        }
    }
}

impl<'a> HolesCtx<'a> {

    /// 客製螺紋標示顯示組字：檔案存語言中立 token（`custom × 螺距`／
    /// `custom Ø底孔徑`，舊檔中文標示亦同），顯示時依語系換字；
    /// 使用者自填標示原樣顯示。
    fn localized_thread_label(&self, thread: &str) -> String {
        let rest = thread
            .strip_prefix("custom ")
            .or_else(|| thread.strip_prefix("客製螺紋 "));
        if let Some(rest) = rest {
            if let Some(value) = rest.strip_prefix('×') {
                return self.tr_args(
                    "panel.holes.custom_thread_pitch",
                    &[("value", value.trim())],
                );
            }
            if let Some(value) = rest.strip_prefix('Ø') {
                return self.tr_args(
                    "panel.holes.custom_thread_diameter",
                    &[("value", value.trim())],
                );
            }
        }
        thread.to_owned()
    }

    /// 螺孔規格顯示明細：底孔徑、貫穿／盲孔深、螺紋標示、螺距、沉孔、引用數。
    fn hole_spec_detail(&self, spec: &HoleSpec) -> String {
        let mut detail = match spec.depth {
            None => self.tr_args(
                "panel.holes.detail_through",
                &[("diameter", &self.unit().format_mm(spec.diameter))],
            ),
            Some(depth) => self.tr_args(
                "panel.holes.detail_blind",
                &[
                    ("diameter", &self.unit().format_mm(spec.diameter)),
                    ("depth", &self.unit().format_mm(depth)),
                    ("unit", self.unit().code()),
                ],
            ),
        };
        if let Some(thread) = &spec.thread {
            detail.push_str(" · ");
            let label = self.localized_thread_label(thread);
            detail.push_str(&self.tr_args("panel.holes.detail_thread", &[("thread", label.as_str())]));
        }
        if let Some(pitch) = spec.pitch {
            detail.push_str(" · ");
            detail.push_str(&self.tr_args(
                "panel.holes.detail_pitch",
                &[("pitch", &self.unit().format_mm(pitch)), ("unit", self.unit().code())],
            ));
        }
        // 真牙型狀態：切到公稱徑，或退回僅底孔（原因打孔時提示）
        detail.push_str(" · ");
        match spec.thread_profile() {
            Some(cut) => detail.push_str(&self.tr_args(
                "panel.holes.detail_thread_modeled",
                &[("nominal", &self.unit().format_mm(cut.nominal_diameter))],
            )),
            None => detail.push_str(self.tr("panel.holes.detail_tap_only")),
        }
        // 牙型／旋向：梯形牙或左旋才標示（三角右旋是預設不贅述）
        if spec.effective_profile() == ThreadProfile::Trapezoid {
            detail.push_str(" · ");
            detail.push_str(self.tr("panel.thread.trapezoid"));
        }
        if spec.left_hand {
            detail.push_str(" · ");
            detail.push_str(self.tr("panel.thread.left"));
        }
        if let Some(turns) = spec.max_turns {
            detail.push_str(" · ");
            detail.push_str(&self.tr_args(
                "panel.holes.detail_max_turns",
                &[("turns", &trim_num(turns))],
            ));
        }
        if let Some(cs) = spec.countersink {
            detail.push_str(" · ");
            let key = if cs.conical {
                "panel.holes.detail_countersink"
            } else {
                "panel.holes.detail_counterbore"
            };
            detail.push_str(&self.tr_args(
                key,
                &[
                    ("diameter", &self.unit().format_mm(cs.diameter)),
                    ("depth", &self.unit().format_mm(cs.depth)),
                    ("unit", self.unit().code()),
                ],
            ));
        }
        detail.push_str(" · ");
        detail.push_str(&self.tr_args(
            "panel.holes.refs",
            &[("count", &self.doc().hole_spec_ref_count(&spec.id).to_string())],
        ));
        detail
    }

    fn hole_spec_options(&self) -> Vec<(String, String)> {
        self.doc()
            .hole_specs
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect()
    }

    /// 選定規格／批次規格失效時（刪除、復原、開新檔）修回有效值；
    /// 沒有規格時打孔工具自動解除。每幀呼叫，涵蓋所有路徑。
    pub(crate) fn validate_hole_state(&mut self) {
        // 先收集規格 id：doc() 借整個 self，修 holes 狀態時不能還借著
        let spec_ids: Vec<String> =
            self.doc().hole_specs.iter().map(|s| s.id.clone()).collect();
        let valid = |id: &Option<String>| {
            id.as_deref().is_some_and(|id| spec_ids.iter().any(|s| s == id))
        };
        if !valid(&self.holes.selected_spec_id) {
            self.holes.selected_spec_id = spec_ids.first().cloned();
        }
        if !valid(&self.holes.batch_from) {
            self.holes.batch_from = spec_ids.first().cloned();
        }
        if !valid(&self.holes.batch_to) || self.holes.batch_to == self.holes.batch_from {
            self.holes.batch_to = spec_ids
                .iter()
                .find(|s| Some(*s) != self.holes.batch_from.as_ref())
                .cloned();
        }
        if self.holes.selected_spec_id.is_none() {
            self.holes.armed = false;
        }
        self.sync_hole_drill_depth();
    }

    /// 待鑽深度預設帶規格值：換規格或改規格深度時重新帶入，
    /// 使用者手動改過的貫穿／盲孔深度在同一規格下保留（連打多顆
    /// 不必重選）。每幀由 `validate_hole_state` 呼叫。
    fn sync_hole_drill_depth(&mut self) {
        // 先抽規格 id/深度再改 holes 狀態（doc() 借整個 self）
        let spec = self
            .holes
            .selected_spec_id
            .clone()
            .and_then(|id| self.doc().hole_spec(&id).map(|s| (s.id.clone(), s.depth)));
        let Some((spec_id, spec_depth)) = spec else {
            self.holes.drill_sync = None;
            return;
        };
        let key = (spec_id, spec_depth);
        if self.holes.drill_sync.as_ref() != Some(&key) {
            self.holes.drill_through = spec_depth.is_none();
            if let Some(depth) = spec_depth {
                self.holes.drill_depth = depth;
            }
            self.holes.drill_sync = Some(key);
        }
    }

    /// 待鑽深度選擇換成這顆孔的覆寫（打孔當下存入孔本身）。
    fn hole_drill_depth_override(&self) -> Option<HoleDepth> {
        Some(if self.holes.drill_through {
            HoleDepth::Through
        } else {
            HoleDepth::Blind(self.holes.drill_depth)
        })
    }

    /// 目前選取的螺孔宿主：單選一般實體，或 Instance 目標
    /// （與爆炸／共用孔同一套判斷）。
    fn hole_host_target(&self) -> Option<HoleTarget> {
        if let [id] = self.selection()
            && matches!(self.doc().find(id), Some(SceneNode::Solid(_)))
        {
            return Some(HoleTarget::Solid(id.clone()));
        }
        self.explode_edit_target().map(|(assembly_id, instance_id)| {
            HoleTarget::Instance { assembly_id, instance_id }
        })
    }

    /// Esc 取消打孔工具；有取消回 `true`（input::escape 用）。
    pub(crate) fn cancel_hole_tool(&mut self) -> bool {
        if self.holes.armed {
            self.holes.armed = false;
            self.set_ok(self.tr("msg.holes.cancelled").to_owned());
            true
        } else {
            false
        }
    }

    // ---------- 新增／編輯孔規格 ----------

    /// 選取實體的厚度估計（mm）：世界外框最薄方向。貫穿建議
    /// 圈數的依據（點選實體先算建議值）；實際切削依點選面的
    /// 方向與位置估厚度（doc `through_thread_depth`），這裡只是
    /// 打孔前的建議顯示。沒選取／網格未就緒回 `None`。
    fn selected_host_thickness(&self) -> Option<f64> {
        // adapter 先以 bbox_for_ids 蒸餾進 core（需要 meshes／anim）
        self.core.selected_thickness
    }

    /// 建議圈數與依據長度：盲孔用深度、貫穿用選取實體厚度
    /// 估計；螺距未知或貫穿沒選實體回 `None`（自動上限仍會在
    /// 切削時依實際宿主厚度計算）。
    fn thread_turn_suggestion(&self, through: bool, depth: f64, pitch: Option<f64>) -> Option<(f64, f64)> {
        let pitch = pitch?;
        let length = if through { self.selected_host_thickness()? } else { depth };
        suggested_thread_turns(length, pitch).map(|turns| (turns, length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc::{AssemblyInstance, AssemblyNode, GroupNode, HoleFeature, InstanceNode, SolidNode};
    use geom::{Geom, PrimKind, Transform};

    fn hole(id: &str, spec_id: &str, depth_override: Option<HoleDepth>) -> HoleFeature {
        HoleFeature {
            id: id.into(),
            position: [1.0, 2.0, 10.0],
            direction: [0.0, 0.0, 1.0],
            spec_id: spec_id.into(),
            depth_override,
        }
    }

    fn solid(id: &str, x: f64, holes: Vec<HoleFeature>) -> SceneNode {
        SceneNode::Solid(SolidNode {
            build: None,
            mark: Default::default(),
            id: id.into(),
            name: format!("實體 {id}"),
            auto: None,
            t: Transform { p: [x, 0.0, 0.0], ..Default::default() },
            geom: Geom::Prim { kind: PrimKind::Box, params: [("w".into(), 10.0)].into() },
            color: doc::DEFAULT_COLOR.into(),
            mat: None,
            paints: Vec::new(),
            hidden: false,
            holes,
            shared_holes: Vec::new(),
            skin: None,
            props: Vec::new(),
        })
    }

    #[test]
    fn collect_hole_uses_scene_hosts_then_template() {
        let spec = HoleSpec {
            id: "spec_1".into(),
            name: "M6 螺孔".into(),
            diameter: 5.0,
            thread: Some("M6 × 1.0".into()),
            pitch: Some(1.0),
            depth: Some(8.0),
            countersink: None,
            max_turns: None,
            profile: None,
            left_hand: false,
        };
        // 組裝實例：matrix 平移 x=50
        let mut matrix = [0.0; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[12] = 50.0;
        matrix[15] = 1.0;
        let nodes = vec![
            // 一般實體（貫穿覆寫）＋一顆別的規格的孔（不列）
            solid(
                "s_1",
                100.0,
                vec![
                    hole("hole_1", "spec_1", Some(HoleDepth::Through)),
                    hole("hole_x", "spec_other", None),
                ],
            ),
            // 群組內的實體（無覆寫，用規格深 8）；top_id 是群組
            SceneNode::Group(GroupNode {
                opening: None,
                mark: Default::default(),
                id: "g_1".into(),
                name: "群組".into(),
                auto: None,
                t: Transform { p: [0.0, 20.0, 0.0], ..Default::default() },
                children: vec![solid("s_2", 0.0, vec![hole("hole_2", "spec_1", None)])],
                hidden: false,
                rig: None,
                props: Vec::new(),
            }),
            // Instance 節點（盲孔覆寫 4）
            SceneNode::Instance(InstanceNode {
                mark: Default::default(),
                id: "i_1".into(),
                name: "零件 1".into(),
                auto: None,
                t: Transform::default(),
                part_id: "part_1".into(),
                color: None,
                hidden: false,
                holes: vec![hole("hole_3", "spec_1", Some(HoleDepth::Blind(4.0)))],
                shared_holes: Vec::new(),
                explode_dir: None,
                explode_dist: None,
                props: Vec::new(),
            }),
            // 組裝實例（盲孔覆寫 3）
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
                    matrix,
                    name: None,
                    parent: None,
                    color: None,
                    hidden: false,
                    part_id: None,
                    holes: vec![hole("hole_4", "spec_1", Some(HoleDepth::Blind(3.0)))],
                    shared_holes: Vec::new(),
                    explode_dir: None,
                    explode_dist: None,
                }],
                hidden: false,
                props: Vec::new(),
            }),
        ];
        let templates = vec![PartLibraryEntry {
            part_id: "part_1".into(),
            name: "底座".into(),
            source_name: "a.step".into(),
            source_step_hash: "h".into(),
            source_step_path: None,
            proto_id: 0,
            data: String::new(),
            color: None,
            holes: vec![hole("hole_t", "spec_1", Some(HoleDepth::Blind(6.0)))],
            shared_holes: Vec::new(),
        }];

        let uses = collect_hole_uses(&nodes, &templates, &spec);
        let ids: Vec<&str> = uses.iter().map(|u| u.hole_id.as_str()).collect();
        assert_eq!(ids, vec!["hole_1", "hole_2", "hole_3", "hole_4", "hole_t"]);
        // 世界座標：實體平移、群組平移、組裝實例矩陣
        assert_eq!(uses[0].position, [101.0, 2.0, 10.0]);
        assert_eq!(uses[1].position, [1.0, 22.0, 10.0]);
        assert_eq!(uses[3].position, [51.0, 2.0, 10.0]);
        // 生效深度：覆寫優先，無覆寫用規格深
        assert_eq!(uses[0].depth, None, "貫穿覆寫");
        assert_eq!(uses[1].depth, Some(8.0), "無覆寫用規格深");
        assert_eq!(uses[2].depth, Some(4.0));
        assert_eq!(uses[3].depth, Some(3.0));
        // 宿主引用：刪除 target、定位 focus、群組 top
        assert_eq!(uses[0].target, Some(HoleTarget::Solid("s_1".into())));
        assert_eq!(uses[1].top_id.as_deref(), Some("g_1"));
        assert_eq!(uses[1].focus_id.as_deref(), Some("s_2"));
        assert_eq!(
            uses[3].target,
            Some(HoleTarget::Instance {
                assembly_id: Some("asm_1".into()),
                instance_id: "ai_1".into(),
            })
        );
        // 模板列在最後：不在場景中，不可定位/刪除，位置是原型局部
        let template = &uses[4];
        assert_eq!(template.template_part.as_deref(), Some("底座"));
        assert!(template.target.is_none() && template.focus_id.is_none());
        assert_eq!(template.position, [1.0, 2.0, 10.0]);
        assert_eq!(template.depth, Some(6.0));
    }
}
