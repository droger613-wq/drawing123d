//! 共用孔 UI（V0.21：草圖外型，零件庫定義＋連結重挖）。
//!
//! 流程（使用者定）：零件庫不預先有孔數據——先在實體上以草圖擠出
//! 差集挖好孔（圓／矩形／異形皆可），選該實體（或挖孔用的草圖）按
//! 「共用孔」擷取外型進零件庫，原孔改記為連結的已挖洞。之後在物件
//! 共用孔視窗選共用孔進入待挖狀態，點別的實體／零件的面就用
//! 草圖外型挖洞：草圖原點對到點擊點、法向沿面法向、面內基準取
//! 世界 X 軸投影到打孔面（退化時取 Y 軸）；深度每次挖時選貫穿或
//! 盲孔。可連打，Esc 結束。在共用孔視窗按「編輯草圖」打開獨立草圖
//! 編輯場景（沿用草圖編輯器），存回後全部已挖洞一起重挖。
//!
//! 呈現：獨立共用孔視窗（`shared_holes_window_ui`，入口在上方工具列
//! 「物件樹」下拉），與零件庫、螺紋孔、爆炸圖四個功能各自開關。
//! 視窗內上半是待挖控制區（擷取／待挖／深度／選取宿主的已挖洞），
//! 下半是定義管理區（改名／刪除定義＋每顆共用孔展開已挖洞管理樹：
//! 點選選取宿主並定位、每列可刪除，見 `collect_shared_hole_uses`）。

use crate::library_panel::{dock_scroll, DefBadge, DefButton, DefEvent, DefRow, DefTexts, DefUse, DefView};
use crate::holes::{HolesAfter, HolesCtx, HolesExit};
use doc::{PartLibraryEntry, SceneNode, SharedHoleTarget};
use eframe::egui::{self, Context, Key, Rect, RichText};
use glam::{DMat4, DVec3};
use session::Command;
use ui_kit::LIGHT_CAD;

/// App 內的共用孔 UI 狀態（掛在 `App::shared`，作法比照 `HoleState`）。
pub(crate) struct SharedHoleState {
    /// 共用孔獨立視窗是否開著（工具列「物件樹」下拉開關）。
    pub(crate) open: bool,
    /// 目前選定的共用孔（待挖用）。
    selected_id: Option<String>,
    /// 待挖工具是否啟用（啟用時點實體／零件的面就挖）。
    pub(crate) armed: bool,
    /// 深度模式：true 貫穿、false 盲孔（每次挖時選，不存進定義）。
    through: bool,
    /// 盲孔深度（mm）。
    depth: f64,
    /// 擷取／改名對話框。
    dialog: Option<SharedDialog>,
    /// 共用孔視窗的搜尋字（只是介面狀態，不存檔）。
    search: String,
}

impl SharedHoleState {
    pub(crate) fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }
}

impl Default for SharedHoleState {
    fn default() -> Self {
        Self { open: false, selected_id: None, armed: false, through: true, depth: 10.0, dialog: None, search: String::new() }
    }
}

pub(crate) enum SharedDialog {
    Capture { node_id: String, name: String },
    Rename { shared_id: String, name: String },
}

/// 一個共用孔已挖洞的引用。場景宿主（一般實體／零件節點／組裝實例）
/// 有 `target`（刪除用）、`top_id`（選取用，群組內選頂層、比照物件樹）
/// 與 `focus_id`（flatten 的 FlatSolid::id，定位框選用），`position`
/// 是世界座標。零件模板（`template_part` 有值）是變零件當下存進零件
/// 定義的已挖洞藍圖，新增零件時複製繼承——它本身不在場景中、不是
/// 一個已挖的洞，所以不計入已挖洞數、不可點選定位、也沒有刪除
/// 指令（刪場景零件上的繼承洞不會改模板）；呈現時分開標示，
/// 避免與繼承它的零件上的洞重複計數。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SharedHoleUseRef {
    pub(crate) host_name: String,
    pub(crate) top_id: Option<String>,
    pub(crate) focus_id: Option<String>,
    pub(crate) assembly_id: Option<String>,
    pub(crate) target: Option<SharedHoleTarget>,
    pub(crate) hole_id: String,
    /// 場景宿主為世界座標；模板為原型局部座標（無場景位置）。
    pub(crate) position: [f64; 3],
    /// `None` 貫穿、`Some(mm)` 盲孔深。
    pub(crate) depth: Option<f64>,
    pub(crate) template_part: Option<String>,
}

/// 彙整某共用孔的全部已挖洞：場景節點（一般實體／零件節點／組裝
/// 實例，遞迴群組）在前，零件定義模板在後。純函式，順序與場景樹一致。
pub(crate) fn collect_shared_hole_uses(
    nodes: &[SceneNode],
    templates: &[PartLibraryEntry],
    shared_id: &str,
) -> Vec<SharedHoleUseRef> {
    fn walk(
        nodes: &[SceneNode],
        shared_id: &str,
        top_id: Option<&str>,
        parent: DMat4,
        out: &mut Vec<SharedHoleUseRef>,
    ) {
        for node in nodes {
            let top = top_id.unwrap_or_else(|| node.id());
            let world = parent * doc::t_to_mat(node.transform());
            // 一般實體與零件節點：宿主就是節點本身
            let own: Option<(&str, &str, &[doc::SharedHoleFeature], SharedHoleTarget)> = match node {
                SceneNode::Solid(s) => Some((
                    s.id.as_str(),
                    s.name.as_str(),
                    &s.shared_holes,
                    SharedHoleTarget::Solid(s.id.clone()),
                )),
                SceneNode::Instance(i) => Some((
                    i.id.as_str(),
                    i.name.as_str(),
                    &i.shared_holes,
                    SharedHoleTarget::Instance { assembly_id: None, instance_id: i.id.clone() },
                )),
                _ => None,
            };
            if let Some((host_id, host_name, holes, target)) = own {
                for hole in holes.iter().filter(|h| h.shared_id == shared_id) {
                    out.push(SharedHoleUseRef {
                        host_name: host_name.to_owned(),
                        top_id: Some(top.to_owned()),
                        focus_id: Some(host_id.to_owned()),
                        assembly_id: None,
                        target: Some(target.clone()),
                        hole_id: hole.id.clone(),
                        position: world
                            .transform_point3(DVec3::from_array(hole.position))
                            .to_array(),
                        depth: hole.depth,
                        template_part: None,
                    });
                }
            }
            match node {
                SceneNode::Assembly(a) => {
                    for inst in &a.instances {
                        let inst_world = world * DMat4::from_cols_array(&inst.matrix);
                        for hole in inst.shared_holes.iter().filter(|h| h.shared_id == shared_id) {
                            out.push(SharedHoleUseRef {
                                host_name: inst.name.clone().unwrap_or_else(|| a.name.clone()),
                                top_id: Some(top.to_owned()),
                                focus_id: Some(inst.id.clone()),
                                assembly_id: Some(a.id.clone()),
                                target: Some(SharedHoleTarget::Instance {
                                    assembly_id: Some(a.id.clone()),
                                    instance_id: inst.id.clone(),
                                }),
                                hole_id: hole.id.clone(),
                                position: inst_world
                                    .transform_point3(DVec3::from_array(hole.position))
                                    .to_array(),
                                depth: hole.depth,
                                template_part: None,
                            });
                        }
                    }
                }
                SceneNode::Group(g) => walk(&g.children, shared_id, Some(top), world, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, shared_id, None, DMat4::IDENTITY, &mut out);
    for part in templates {
        for hole in part.shared_holes.iter().filter(|h| h.shared_id == shared_id) {
            out.push(SharedHoleUseRef {
                host_name: part.name.clone(),
                top_id: None,
                focus_id: None,
                assembly_id: None,
                target: None,
                hole_id: hole.id.clone(),
                position: hole.position,
                depth: hole.depth,
                template_part: Some(part.name.clone()),
            });
        }
    }
    out
}

// 共用孔與螺紋孔共用 HolesCtx（定義在 holes.rs）：待挖／待鑽
// 互斥與編輯草圖的跨狀態收尾直接在 context 內完成，文件指令
// 與選取同步走出口佇列。
impl<'a> HolesCtx<'a> {

    /// 選定共用孔失效時（刪除、復原、開新檔）修回有效值；
    /// 沒有定義時待挖工具自動解除。每幀呼叫，涵蓋所有路徑。
    pub(crate) fn validate_shared_hole_state(&mut self) {
        let defs = &self.doc().part_library.shared_holes;
        if !self
            .shared
            .selected_id
            .as_deref()
            .is_some_and(|id| defs.iter().any(|h| h.id == id))
        {
            self.shared.selected_id = defs.first().map(|h| h.id.clone());
        }
        if self.shared.selected_id.is_none() {
            self.shared.armed = false;
        }
    }

    /// Esc 取消待挖工具；有取消回 `true`（input::escape 用）。
    pub(crate) fn cancel_shared_hole_tool(&mut self) -> bool {
        if self.shared.armed {
            self.shared.armed = false;
            self.set_ok(self.tr("msg.shared.cancelled").to_owned());
            true
        } else {
            false
        }
    }

    /// 共用孔定義清單：每條定義一列（使用／編輯草圖／改名／刪除），
    /// 展開已挖洞管理樹（場景宿主在前、零件模板在後；模板只標示、
    /// 不計入已挖洞數，見 SharedHoleUseRef）。第二個回傳是每列的引用，
    /// 點擊時對應回去。
    fn shared_rows(&self) -> (Vec<DefRow>, Vec<Vec<SharedHoleUseRef>>) {
        let use_label = self.tr("panel.shared.use").to_owned();
        let edit_label = self.tr("panel.shared.edit_sketch").to_owned();
        let rename_label = self.tr("panel.shared.rename").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let tag = self.tr("panel.shared.tag").to_owned();
        let mut refs = Vec::new();
        let rows = self.doc()
            .part_library
            .shared_holes
            .iter()
            .map(|h| {
                let uses = collect_shared_hole_uses(
                    &self.doc().nodes,
                    &self.doc().part_library.parts,
                    &h.id,
                );
                let items: Vec<DefUse> = uses
                    .iter()
                    .map(|r| DefUse {
                        label: self.hole_use_label(
                            r.template_part.as_deref(),
                            r.assembly_id.as_deref(),
                            r.focus_id.as_deref(),
                            &r.host_name,
                        ),
                        detail: self.hole_use_detail(r.position, r.depth),
                        selected: match (&r.assembly_id, &r.focus_id) {
                            (Some(aid), Some(iid)) => self
                                .core
                                .selected_instance
                                .as_ref()
                                .is_some_and(|(a, i)| a == aid && i == iid),
                            _ => r
                                .top_id
                                .as_deref()
                                .is_some_and(|top| self.selection().iter().any(|s| s == top)),
                        },
                        pickable: r.template_part.is_none(),
                        deletable: r.target.is_some(),
                    })
                    .collect();
                let scene_count = uses.iter().filter(|u| u.template_part.is_none()).count();
                refs.push(uses);
                let is_armed = self.shared.armed && self.shared.selected_id.as_deref() == Some(h.id.as_str());
                DefRow {
                    id: h.id.clone(),
                    name: h.name.clone(),
                    badge: DefBadge::Tag(tag.clone()),
                    buttons: vec![
                        DefButton::new(use_label.as_str()).toggle(is_armed),
                        DefButton::new(edit_label.as_str()),
                        DefButton::new(rename_label.as_str()),
                        DefButton::new(delete_label.as_str()),
                    ],
                    detail: self.tr_args(
                        "panel.shared.row_detail",
                        &[
                            ("entities", &h.entities.len().to_string()),
                            ("refs", &self.doc().shared_hole_ref_count(&h.id).to_string()),
                        ],
                    ),
                    uses_header: self
                        .tr_args("panel.shared.uses_header", &[("count", &scene_count.to_string())]),
                    uses: items,
                }
            })
            .collect();
        (rows, refs)
    }

    /// 擷取入口：選取單一實體（已挖孔）或草圖時開命名對話框。
    fn open_capture_dialog(&mut self) {
        // 編輯零件期間可擷取（0.23.1）：新定義完成編輯時合併回原文件
        if self.shared_hole_editing().is_some() {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        let node_id = match self.selection() {
            [id] if matches!(
                self.doc().find(id),
                Some(SceneNode::Solid(_) | SceneNode::Sketch(_))
            ) =>
            {
                id.clone()
            }
            _ => {
                self.set_err(self.tr("err.shared.need_capture_target").to_owned());
                return;
            }
        };
        let n = self.doc().part_library.shared_holes.len() + 1;
        let name = self.tr_args("panel.shared.default_name", &[("n", &n.to_string())]);
        self.shared.dialog = Some(SharedDialog::Capture { node_id, name });
    }

    /// 擷取／改名對話框（main 每幀呼叫）。
    pub(crate) fn shared_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.shared.dialog.take() else {
            return;
        };
        let (title, body) = match &d {
            SharedDialog::Capture { .. } => (
                self.tr("dialog.shared.capture_title").to_owned(),
                self.tr("dialog.shared.capture_body").to_owned(),
            ),
            SharedDialog::Rename { .. } => (
                self.tr("dialog.shared.rename_title").to_owned(),
                String::new(),
            ),
        };
        let name_label = self.tr("dialog.shared.name_label").to_owned();
        let ok_label = self.tr("dialog.confirm.ok").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();
        let mut action = 0u8; // 1=確認 2=取消
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = 2;
        }
        egui::Modal::new(egui::Id::unique("shared_hole_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            if !body.is_empty() {
                ui.label(RichText::new(body.as_str()).size(12.0));
            }
            ui.add_space(4.0);
            let name = match &mut d {
                SharedDialog::Capture { name, .. } | SharedDialog::Rename { name, .. } => name,
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add_sized([240.0, 24.0], egui::TextEdit::singleline(name));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(ok_label.as_str()).clicked() {
                    action = 1;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = 2;
                }
            });
        });
        match action {
            1 => {
                let rev = self.core.doc_rev;
                let cmd = match &d {
                    SharedDialog::Capture { node_id, name } => Command::CaptureSharedHole {
                        node_id: node_id.clone(),
                        name: name.clone(),
                    },
                    SharedDialog::Rename { shared_id, name } => Command::RenameSharedHole {
                        shared_id: shared_id.clone(),
                        name: name.clone(),
                    },
                };
                self.exec_then(cmd, HolesAfter::SharedDialogDone(d, rev));
            }
            2 => self.set_ok(self.tr("msg.shared.dialog_cancelled").to_owned()),
            _ => self.shared.dialog = Some(d),
        }
    }

    /// 擷取／改名收尾（adapter exec 後回呼）：失敗保留對話框；
    /// 擷取成功打開視窗並直接進入待挖（使用者擷取完通常就是要
    /// 接著挖下一個，不必再去按「使用」）。
    pub(crate) fn shared_dialog_done(
        &mut self,
        d: SharedDialog,
        rev_before: u64,
        rev_after: u64,
    ) {
        if rev_before == rev_after {
            self.shared.dialog = Some(d);
            return;
        }
        self.shared.open = true;
        if matches!(d, SharedDialog::Capture { .. }) {
            if let Some(def) = self.doc().part_library.shared_holes.last() {
                let (id, name) = (def.id.clone(), def.name.clone());
                self.shared.selected_id = Some(id);
                self.shared.armed = true;
                self.holes.armed = false;
                let msg = self.tr_args("msg.shared.captured_armed", &[("name", name.as_str())]);
                self.set_ok(msg);
            }
        }
    }

    /// 按共用孔進入待挖（再按一次同一條就停止）。
    fn arm_shared_hole(&mut self, shared_id: String) {
        if self.shared.armed && self.shared.selected_id.as_deref() == Some(shared_id.as_str()) {
            self.shared.armed = false;
            self.set_ok(self.tr("msg.shared.cancelled").to_owned());
        } else {
            self.shared.selected_id = Some(shared_id);
            self.shared.armed = true;
            self.holes.armed = false;
            self.set_ok(self.tr("msg.shared.armed").to_owned());
        }
    }

    // ---------- 共用孔獨立視窗 ----------

    /// 共用孔浮動視窗（入口在工具列「物件樹」下拉），定義管理面板版型：
    /// 上方「擷取」、定義清單（含已挖洞管理樹）、下方待挖深度與選取
    /// 宿主的已挖洞清單，同一捲動區。
    /// 預設位置與物件樹（左上）、零件庫（其右）、螺紋孔規格窗
    /// （holes.rs 預設 636,10）錯開：寬畫面放右側偏下，窄畫面縮寬
    /// 並改放左上偏下，constrain_to 保證收進畫面內。
    pub(crate) fn shared_holes_window_ui(&mut self, ui: &mut egui::Ui, view: DefView) {
        // 編輯零件期間照常可用（0.23.1，見 holes.rs 同名註解）
        if !self.shared.open {
            return;
        }
        if self.shared_hole_editing().is_some() {
            ui.weak(self.tr("panel.dock.editing_busy"));
            return;
        }
        self.validate_shared_hole_state();
        let ctx = ui.ctx().clone();
        let capture_label = self.tr("panel.shared.capture").to_owned();
        let texts = DefTexts {
            heading: Some(self.tr("panel.shared.defs_title").to_owned()),
            empty: self.tr("panel.shared.empty").to_owned(),
            empty_hint: self.tr("panel.shared.empty_hint").to_owned(),
            delete_use: self.tr("panel.holes.delete_hole").to_owned(),
            use_prefix: Some(self.tr("panel.dock.shared_prefix").to_owned()),
            uses_empty: self.tr("panel.dock.shared_none").to_owned(),
        };
        let (rows, refs) = self.shared_rows();
        let now_sec = ctx.input(|i| i.time);
        let mut search = std::mem::take(&mut self.shared.search);
        let mut capture = false;
        let mut event = None;
        let mut delete_use = None;
        if view == DefView::Defs {
            dock_scroll(ui, "shared_holes_window_scroll", |ui| {
                if ui.button(capture_label.as_str()).clicked() {
                    capture = true;
                }
                event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |_, _| {});
                if !rows.is_empty() {
                    delete_use = self.shared_hole_controls_ui(ui);
                }
            });
        } else {
            event = self.def_list_ui(ui, &texts, &rows, &mut search, view, |_, _| {});
        }
        self.shared.search = search;
        if capture {
            self.open_capture_dialog();
        }
        if let Some((target, hole_id)) = delete_use {
            self.exec(Command::DeleteSharedHoleUse { target, hole_id });
        }
        let Some(event) = event else { return };
        match event {
            DefEvent::Button { row, button } => {
                let shared_id = rows[row].id.clone();
                match button {
                    0 => self.arm_shared_hole(shared_id),
                    1 => self.begin_shared_hole_edit(shared_id, now_sec),
                    2 => {
                        if let Some(def) = self.doc().shared_hole(&shared_id) {
                            let name = def.name.clone();
                            self.shared.dialog = Some(SharedDialog::Rename { shared_id, name });
                        }
                    }
                    _ => self.exec(Command::DeleteSharedHole { shared_id }),
                }
            }
            DefEvent::PickUse { row, item } => {
                let r = &refs[row][item];
                let label = rows[row].uses[item].label.clone();
                self.pick_def_use(
                    r.assembly_id.as_deref(),
                    r.focus_id.as_deref(),
                    r.top_id.as_deref(),
                    r.focus_id.as_deref(),
                    &label,
                    "msg.shared.located",
                    now_sec,
                );
            }
            DefEvent::DeleteUse { row, item } => {
                let r = &refs[row][item];
                if let Some(target) = r.target.clone() {
                    self.exec(Command::DeleteSharedHoleUse { target, hole_id: r.hole_id.clone() });
                }
            }
        }
    }

    /// 共用孔視窗下方的選取項動作區：待挖深度模式與提示、選取宿主的
    /// 已挖洞清單（每顆可刪除）。回傳要刪的已挖洞給呼叫端處理。
    fn shared_hole_controls_ui(&mut self, ui: &mut egui::Ui) -> Option<(SharedHoleTarget, String)> {
        let mut delete = None;
        let through_label = self.tr("panel.shared.through").to_owned();
        let blind_label = self.tr("panel.shared.blind").to_owned();
        let depth_label = self.tr("panel.shared.depth").to_owned();
        let unit = self.unit();
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.shared.through, true, through_label.as_str());
            ui.radio_value(&mut self.shared.through, false, blind_label.as_str());
            if !self.shared.through {
                ui.label(RichText::new(depth_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                ui_kit::drag_value_length(ui, &mut self.shared.depth, 0.5, 0.1..=10000.0, unit, true);
            }
        });
        let hint = self
            .tr(if self.shared.armed {
                "panel.shared.drilling_hint"
            } else {
                "panel.shared.drill_hint"
            })
            .to_owned();
        ui.label(RichText::new(hint.as_str()).size(11.5).color(LIGHT_CAD.muted));

        // 選取宿主的已挖洞清單（一般實體優先，否則零件目標）
        let Some(target) = self.shared_hole_host_target() else { return None };
        let holes = self.doc().shared_holes_for(&target).unwrap_or_default();
        if holes.is_empty() {
            return None;
        }
        let list_title =
            self.tr_args("panel.shared.hole_list", &[("count", &holes.len().to_string())]);
        ui.label(RichText::new(list_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
        let delete_label = self.tr("panel.holes.delete_hole").to_owned();
        let missing_label = self.tr("panel.shared.missing").to_owned();
        let through_word = self.tr("panel.shared.through").to_owned();
        for (idx, hole) in holes.iter().enumerate() {
            let name = self.doc()
                .shared_hole(&hole.shared_id)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| missing_label.clone());
            let depth_text = match hole.depth {
                None => through_word.clone(),
                Some(d) => format!("{} {}", self.unit().format_mm(d), self.unit().code()),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{} · {} · {}", idx + 1, name, depth_text)).size(11.5));
                if ui.small_button(delete_label.as_str()).clicked() {
                    delete = Some((target.clone(), hole.id.clone()));
                }
            });
        }
        delete
    }

    /// 目前選取的共用孔宿主：單選一般實體，或零件目標
    /// （與爆炸／螺孔同一套判斷）。
    fn shared_hole_host_target(&self) -> Option<SharedHoleTarget> {
        if let [id] = self.selection()
            && matches!(self.doc().find(id), Some(SceneNode::Solid(_)))
        {
            return Some(SharedHoleTarget::Solid(id.clone()));
        }
        self.explode_edit_target().map(|(assembly_id, instance_id)| {
            SharedHoleTarget::Instance { assembly_id, instance_id }
        })
    }

    // ---------- 3D 點面挖洞 ----------

    /// 待挖工具啟用時點到實體面：草圖原點對到點擊點、法向沿面法向、
    /// 面內基準取世界 X 軸投影（退化取 Y 軸），換算回宿主局部座標後
    /// exec `ApplySharedHole`。一般實體與零件都能挖；工具保持
    /// 啟用可連打，Esc 結束。
    pub(crate) fn shared_hole_click(&mut self, hit: viewport::PickHit) {
        if !self.shared.armed {
            return;
        }
        let Some(shared_id) = self.shared.selected_id.clone() else {
            self.set_err(self.tr("err.shared.need_select").to_owned());
            return;
        };
        let (target, select_id) =
            if let Some(iid) = self.assembly_instance_for_pick(&hit.top_id, &hit.solid_id) {
                (
                    SharedHoleTarget::Instance {
                        assembly_id: Some(hit.top_id.clone()),
                        instance_id: iid.clone(),
                    },
                    iid,
                )
            } else if matches!(self.doc().find(&hit.solid_id), Some(SceneNode::Instance(_))) {
                (
                    SharedHoleTarget::Instance {
                        assembly_id: None,
                        instance_id: hit.solid_id.clone(),
                    },
                    hit.solid_id.clone(),
                )
            } else if matches!(self.doc().find(&hit.solid_id), Some(SceneNode::Solid(_))) {
                (SharedHoleTarget::Solid(hit.solid_id.clone()), hit.solid_id.clone())
            } else {
                self.set_err(self.tr("err.shared.need_face").to_owned());
                return;
            };
        // 顯示世界矩陣（含爆炸位移）求逆，命中點／法線換回局部座標
        let Some(world) = crate::anim_ctrl::display_solids(self.doc(), self.core.anim, self.core.explode_percent)
            .into_iter()
            .find(|f| f.id == hit.solid_id && f.top_id == hit.top_id)
            .map(|f| f.world)
        else {
            self.set_err(self.tr("err.shared.need_face").to_owned());
            return;
        };
        let normal_world = DVec3::new(hit.normal.x as f64, hit.normal.y as f64, hit.normal.z as f64);
        if !normal_world.is_finite() || normal_world.length_squared() <= 1e-18 {
            self.set_err(self.tr("err.shared.need_face").to_owned());
            return;
        }
        let normal_world = normal_world.normalize();
        // 面內基準：世界 X 軸投影到打孔面；接近平行時改用 Y 軸
        let mut x_world = (DVec3::X - normal_world * normal_world.x).normalize_or_zero();
        if x_world.length_squared() <= 1e-12 {
            x_world = (DVec3::Y - normal_world * normal_world.y).normalize_or_zero();
        }
        let inv = world.inverse();
        let local_point = inv.transform_point3(DVec3::new(
            hit.point.x as f64,
            hit.point.y as f64,
            hit.point.z as f64,
        ));
        let local_dir = inv.transform_vector3(normal_world);
        let local_x = inv.transform_vector3(x_world);
        if !local_point.is_finite()
            || !local_dir.is_finite()
            || local_dir.length_squared() <= 1e-18
            || !local_x.is_finite()
        {
            self.set_err(self.tr("err.shared.need_face").to_owned());
            return;
        }
        // 選取同步到被挖的宿主，已挖洞清單立刻顯示新洞
        match &target {
            SharedHoleTarget::Instance { assembly_id: Some(aid), .. } => {
                self.select_assembly_instance(aid.clone(), select_id);
            }
            _ => self.select_host(select_id),
        }
        let depth = if self.shared.through { None } else { Some(self.shared.depth) };
        let shared_name = self.doc()
            .shared_hole(&shared_id)
            .map(|h| h.name.clone())
            .unwrap_or_default();
        self.exec_then(
            Command::ApplySharedHole {
                target,
                shared_id,
                position: local_point.to_array(),
                direction: local_dir.normalize().to_array(),
                x_dir: local_x.to_array(),
                depth,
            },
            HolesAfter::SharedDrilled(shared_name),
        );
    }

    /// 挖洞收尾：工具保持待挖，同一個面可連續挖多個，Esc 才結束。
    pub(crate) fn shared_drilled(&mut self, shared_name: String) {
        if !self.core.status_err {
            let msg = self.tr_args("msg.shared.drilled_again", &[("name", shared_name.as_str())]);
            self.set_ok(msg);
        }
    }

    // ---------- 編輯共用孔草圖 ----------

    /// 共用孔視窗「編輯草圖」入口：切到獨立草圖編輯場景並進入草圖編輯器。
    /// 編輯零件期間也可進（0.23.1 巢狀編輯）：存回的是編輯場景裡的
    /// 定義複本，完成零件編輯時才合併回原文件；取消零件編輯整批還原。
    fn begin_shared_hole_edit(&mut self, shared_id: String, now_sec: f64) {
        if self.shared_hole_editing().is_some()
            || self.core.sketch_active
            || self.core.feature_active
        {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::BeginSharedHoleEdit { shared_id },
            HolesAfter::BeginSharedEdit(rev, now_sec),
        );
    }

    pub(crate) fn begin_shared_edit_done(
        &mut self,
        rev_before: u64,
        rev_after: u64,
        now_sec: f64,
    ) {
        if rev_before != rev_after {
            self.shared.armed = false;
            self.holes.armed = false;
            self.exits.push(HolesExit::CloseParts);
            self.holes.open = false;
            self.shared.open = false;
            self.exits.push(HolesExit::ShowExploded);
            if let Some(sketch_id) = self.selection().first().cloned() {
                self.exits.push(HolesExit::EnterSketch(sketch_id, now_sec));
            }
        }
    }

    /// 編輯中橫幅：正在編輯哪個共用孔＋完成／取消（比照零件編輯橫幅）。
    pub(crate) fn shared_hole_edit_banner_ui(&mut self, ctx: &Context, stage: Rect) {
        let Some((_, shared_name)) = self.shared_hole_editing() else {
            return;
        };
        let shared_name = shared_name.to_owned();
        let title = self.tr_args("panel.shared.editing_title", &[("name", shared_name.as_str())]);
        let hint = self.tr("panel.shared.editing_hint").to_owned();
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
                    if ui.button(finish_label.as_str()).clicked() {
                        action = 1;
                    }
                    if ui.button(cancel_label.as_str()).clicked() {
                        action = 2;
                    }
                });
            });
        match action {
            1 => self.finish_shared_hole_edit(ctx.input(|i| i.time)),
            2 => self.cancel_shared_hole_edit(),
            _ => {}
        }
    }

    fn finish_shared_hole_edit(&mut self, now_sec: f64) {
        if self.shared_hole_editing().is_none() {
            return;
        }
        // 先離開草圖編輯器（圖元已在文件裡），再存回定義重挖全部已挖洞
        self.exits.push(HolesExit::ClearSketchSession);
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::SaveSharedHoleEdit,
            HolesAfter::FinishSharedEdit(rev, now_sec),
        );
    }

    pub(crate) fn finish_shared_edit_done(
        &mut self,
        rev_before: u64,
        rev_after: u64,
        now_sec: f64,
    ) {
        if rev_before != rev_after {
            self.clear_sub_sel();
            self.clear_selected_instance();
            self.exits.push(HolesExit::InspectorResync);
            self.shared.open = true;
        } else {
            // 存回失敗（外型不正確）：留在編輯場景，重新進入草圖編輯器
            if let Some(sketch_id) = self.selection().first().cloned() {
                self.exits.push(HolesExit::EnterSketch(sketch_id, now_sec));
            }
        }
    }

    fn cancel_shared_hole_edit(&mut self) {
        if self.shared_hole_editing().is_none() {
            return;
        }
        self.exits.push(HolesExit::ClearSketchSession);
        let rev = self.core.doc_rev;
        self.exec_then(
            Command::CancelSharedHoleEdit,
            HolesAfter::CancelSharedEdit(rev),
        );
    }

    pub(crate) fn cancel_shared_edit_done(&mut self, rev_before: u64, rev_after: u64) {
        if rev_before != rev_after {
            self.clear_sub_sel();
            self.clear_selected_instance();
            self.exits.push(HolesExit::InspectorResync);
            self.shared.open = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc::{AssemblyInstance, AssemblyNode, InstanceNode, SharedHoleFeature, SolidNode};
    use geom::{Geom, PrimKind, Transform};

    fn at(p: [f64; 3]) -> Transform {
        Transform { p, ..Transform::default() }
    }

    fn hole(id: &str, shared_id: &str, position: [f64; 3], depth: Option<f64>) -> SharedHoleFeature {
        SharedHoleFeature {
            id: id.into(),
            shared_id: shared_id.into(),
            position,
            direction: [0.0, 0.0, 1.0],
            x_dir: [1.0, 0.0, 0.0],
            depth,
        }
    }

    #[test]
    fn collect_shared_hole_uses_separates_scene_hosts_from_template() {
        let nodes = vec![
            SceneNode::Solid(SolidNode {
                build: None,
                mark: Default::default(),
                id: "s1".into(),
                name: "底座".into(),
                auto: None,
                t: at([10.0, 0.0, 0.0]),
                geom: Geom::Prim { kind: PrimKind::Box, params: Default::default() },
                color: "#8aa4c2".into(),
                mat: None,
                paints: Vec::new(),
                hidden: false,
                holes: vec![],
                shared_holes: vec![
                    hole("h1", "sh1", [1.0, 0.0, 0.0], None),
                    hole("h2", "other", [2.0, 0.0, 0.0], None),
                ],
                skin: None,
                props: Vec::new(),
            }),
            SceneNode::Instance(InstanceNode {
                mark: Default::default(),
                id: "i1".into(),
                name: "零件甲".into(),
                auto: None,
                t: at([0.0, 5.0, 0.0]),
                part_id: "p1".into(),
                color: None,
                hidden: false,
                holes: vec![],
                shared_holes: vec![hole("h3", "sh1", [0.0, 0.0, 2.0], Some(3.0))],
                explode_dir: None,
                explode_dist: None,
                props: Vec::new(),
            }),
            SceneNode::Assembly(AssemblyNode {
                mark: Default::default(),
                id: "a1".into(),
                name: "組裝".into(),
                auto: None,
                t: at([0.0, 0.0, 100.0]),
                source_name: "x.step".into(),
                source_hash: "h".into(),
                source_path: None,
                data: String::new(),
                protos: vec![],
                instances: vec![AssemblyInstance {
                    id: "inst1".into(),
                    proto_id: 0,
                    matrix: [
                        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 7.0, 0.0,
                        0.0, 1.0,
                    ],
                    name: None,
                    parent: None,
                    color: None,
                    hidden: false,
                    part_id: None,
                    holes: vec![],
                    shared_holes: vec![hole("h4", "sh1", [0.0, 1.0, 0.0], None)],
                    explode_dir: None,
                    explode_dist: None,
                }],
                hidden: false,
                props: Vec::new(),
            }),
        ];
        let templates = vec![PartLibraryEntry {
            part_id: "p1".into(),
            name: "零件定義".into(),
            source_name: "x.step".into(),
            source_step_hash: "h".into(),
            source_step_path: None,
            proto_id: 0,
            data: String::new(),
            color: None,
            holes: vec![],
            shared_holes: vec![hole("ht", "sh1", [9.0, 9.0, 9.0], Some(1.0))],
        }];
        let got = collect_shared_hole_uses(&nodes, &templates, "sh1");
        // 場景 3 個已挖洞（實體/零件/組裝實例）＋模板 1 個分開列
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got.iter().filter(|u| u.template_part.is_none()).count(), 3);
        assert_eq!(got[0].host_name, "底座");
        assert_eq!(got[0].position, [11.0, 0.0, 0.0]);
        assert_eq!(got[0].depth, None);
        assert_eq!(got[0].target, Some(SharedHoleTarget::Solid("s1".into())));
        assert_eq!(got[1].position, [0.0, 5.0, 2.0]);
        assert_eq!(got[1].depth, Some(3.0));
        assert_eq!(got[2].assembly_id.as_deref(), Some("a1"));
        assert_eq!(got[2].position, [7.0, 1.0, 100.0]);
        // 模板最後：無場景宿主、不可刪除、位置是原型局部座標
        let template = &got[3];
        assert_eq!(template.template_part.as_deref(), Some("零件定義"));
        assert_eq!(template.target, None);
        assert_eq!(template.focus_id, None);
        assert_eq!(template.position, [9.0, 9.0, 9.0]);
        assert!(collect_shared_hole_uses(&nodes, &templates, "missing").is_empty());
    }
}
