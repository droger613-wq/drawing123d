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

use crate::App;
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
}

impl Default for SharedHoleState {
    fn default() -> Self {
        Self { open: false, selected_id: None, armed: false, through: true, depth: 10.0, dialog: None }
    }
}

enum SharedDialog {
    Capture { node_id: String, name: String },
    Rename { shared_id: String, name: String },
}

/// 共用孔視窗定義管理區一列的顯示資料（先算好 owned，UI 只收集點擊）。
pub(crate) struct SharedRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    /// 管理樹展開標題（場景已挖洞數，不含零件模板）。
    pub(crate) uses_header: String,
    /// 管理樹：全部已挖洞（場景宿主在前、零件模板在後）。
    pub(crate) uses: Vec<SharedUseRow>,
}

/// 管理樹一列的顯示資料。
pub(crate) struct SharedUseRow {
    pub(crate) reference: SharedHoleUseRef,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) selected: bool,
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

pub(crate) enum SharedPanelAction {
    Capture,
    Use(String),
    EditSketch(String),
    Rename(String),
    Delete(String),
    /// 管理樹點選一個已挖洞：選取宿主並定位（label 是宿主顯示名）。
    SelectUse(SharedHoleUseRef, String),
    /// 管理樹刪除一個已挖洞。
    DeleteUse { target: SharedHoleTarget, hole_id: String },
}

enum ControlAction {
    Capture,
    Use(String),
    EditSketch(String),
    DeleteUse { target: SharedHoleTarget, hole_id: String },
}

impl App {
    /// 是否有共用孔對話框開著（main 用來停用快捷鍵）。
    pub(crate) fn shared_dialog_open(&self) -> bool {
        self.shared.dialog.is_some()
    }

    /// 選定共用孔失效時（刪除、復原、開新檔）修回有效值；
    /// 沒有定義時待挖工具自動解除。每幀呼叫，涵蓋所有路徑。
    pub(crate) fn validate_shared_hole_state(&mut self) {
        let defs = &self.session.doc.part_library.shared_holes;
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

    fn shared_rows(&self) -> Vec<SharedRow> {
        self.session
            .doc
            .part_library
            .shared_holes
            .iter()
            .map(|h| {
                // 管理樹：場景已挖洞＋零件模板（模板不計入已挖洞數）
                let uses: Vec<SharedUseRow> = collect_shared_hole_uses(
                    &self.session.doc.nodes,
                    &self.session.doc.part_library.parts,
                    &h.id,
                )
                .into_iter()
                .map(|reference| {
                    let label = match (&reference.template_part, &reference.assembly_id) {
                        (Some(part), _) => self.tr_args(
                            "panel.shared.template_row",
                            &[("part", part.as_str())],
                        ),
                        (None, Some(aid)) => reference
                            .focus_id
                            .as_deref()
                            .and_then(|iid| self.assembly_instance_label(aid, iid))
                            .unwrap_or_else(|| reference.host_name.clone()),
                        (None, None) => reference
                            .focus_id
                            .as_deref()
                            .and_then(|id| self.session.doc.find(id))
                            .map(|n| crate::panels::node_label(n, &self.i18n))
                            .unwrap_or_else(|| reference.host_name.clone()),
                    };
                    let depth_text = match reference.depth {
                        None => self.tr("panel.shared.through").to_owned(),
                        Some(d) => self.tr_args(
                            "panel.shared.blind_depth",
                            &[("depth", &format!("{d:.1}"))],
                        ),
                    };
                    let detail = self.tr_args(
                        "panel.shared.use_detail",
                        &[
                            ("x", &format!("{:.1}", reference.position[0])),
                            ("y", &format!("{:.1}", reference.position[1])),
                            ("z", &format!("{:.1}", reference.position[2])),
                            ("depth", depth_text.as_str()),
                        ],
                    );
                    let selected = match (&reference.assembly_id, &reference.focus_id) {
                        (Some(aid), Some(iid)) => self
                            .assembly
                            .selected_instance
                            .as_ref()
                            .is_some_and(|(a, i)| a == aid && i == iid),
                        _ => reference
                            .top_id
                            .as_deref()
                            .is_some_and(|top| self.session.selection.iter().any(|s| s == top)),
                    };
                    SharedUseRow { reference, label, detail, selected }
                })
                .collect();
                let scene_count = uses.iter().filter(|u| u.reference.template_part.is_none()).count();
                SharedRow {
                    id: h.id.clone(),
                    name: h.name.clone(),
                    detail: self.tr_args(
                        "panel.shared.row_detail",
                        &[
                            ("entities", &h.entities.len().to_string()),
                            ("refs", &self.session.doc.shared_hole_ref_count(&h.id).to_string()),
                        ],
                    ),
                    uses_header: self.tr_args(
                        "panel.shared.uses_header",
                        &[("count", &scene_count.to_string())],
                    ),
                    uses,
                }
            })
            .collect()
    }

    /// 擷取入口：選取單一實體（已挖孔）或草圖時開命名對話框。
    fn open_capture_dialog(&mut self) {
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        let node_id = match self.session.selection.as_slice() {
            [id] if matches!(
                self.session.doc.find(id),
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
        let n = self.session.doc.part_library.shared_holes.len() + 1;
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
                let rev = self.doc_rev;
                match &d {
                    SharedDialog::Capture { node_id, name } => {
                        self.exec(Command::CaptureSharedHole {
                            node_id: node_id.clone(),
                            name: name.clone(),
                        });
                    }
                    SharedDialog::Rename { shared_id, name } => {
                        self.exec(Command::RenameSharedHole {
                            shared_id: shared_id.clone(),
                            name: name.clone(),
                        });
                    }
                }
                if rev == self.doc_rev {
                    // 失敗（名稱空白、來源不是草圖擠出差集等）保留對話框
                    self.shared.dialog = Some(d);
                } else {
                    self.shared.open = true;
                    // 擷取成功直接進入待挖：使用者擷取完通常就是要接著在
                    // 同一個面（或別的面）挖下一個，不必再去按「使用」。
                    if matches!(d, SharedDialog::Capture { .. }) {
                        if let Some(def) = self.session.doc.part_library.shared_holes.last() {
                            let (id, name) = (def.id.clone(), def.name.clone());
                            self.shared.selected_id = Some(id);
                            self.shared.armed = true;
                            self.holes.armed = false;
                            let msg = self.tr_args("msg.shared.captured_armed", &[("name", name.as_str())]);
                            self.set_ok(msg);
                        }
                    }
                }
            }
            2 => self.set_ok(self.tr("msg.shared.dialog_cancelled").to_owned()),
            _ => self.shared.dialog = Some(d),
        }
    }

    /// 共用孔視窗下半的定義管理區（shared_holes_window_ui 呼叫）：
    /// 每列定義可待挖／編輯草圖／改名／刪除，並可展開已挖洞管理樹
    /// （宿主＋位置＋貫穿/盲孔，點選定位、每列刪除；零件模板分開
    /// 標示且不計入已挖洞數，見 SharedHoleUseRef）。擷取與深度模式
    /// 在視窗上半的控制區，這裡不重複。回傳點擊動作給呼叫端處理。
    pub(crate) fn shared_section_ui(&mut self, ui: &mut egui::Ui) -> Option<SharedPanelAction> {
        self.validate_shared_hole_state();
        let rows = self.shared_rows();
        let title = self.tr("panel.shared.defs_title").to_owned();
        let tag = self.tr("panel.shared.tag").to_owned();
        let empty = self.tr("panel.shared.empty").to_owned();
        let empty_hint = self.tr("panel.shared.empty_hint").to_owned();
        let use_label = self.tr("panel.shared.use").to_owned();
        let edit_label = self.tr("panel.shared.edit_sketch").to_owned();
        let rename_label = self.tr("panel.shared.rename").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let delete_use_label = self.tr("panel.holes.delete_hole").to_owned();
        let no_uses = self.tr("panel.shared.no_uses").to_owned();
        let armed = self.shared.armed;
        let selected = self.shared.selected_id.clone();
        let mut action: Option<SharedPanelAction> = None;
        ui.separator();
        ui.label(RichText::new(title.as_str()).strong().size(12.5));
        if rows.is_empty() {
            ui.weak(empty.as_str());
            ui.label(RichText::new(empty_hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
        for row in &rows {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tag.as_str())
                        .size(10.5)
                        .color(LIGHT_CAD.muted)
                        .background_color(LIGHT_CAD.panel_stroke),
                );
                let is_armed = armed && selected.as_deref() == Some(row.id.as_str());
                ui.label(RichText::new(row.name.as_str()).strong().size(12.5));
                if ui.selectable_label(is_armed, use_label.as_str()).clicked() {
                    action = Some(SharedPanelAction::Use(row.id.clone()));
                }
                if ui.small_button(edit_label.as_str()).clicked() {
                    action = Some(SharedPanelAction::EditSketch(row.id.clone()));
                }
                if ui.small_button(rename_label.as_str()).clicked() {
                    action = Some(SharedPanelAction::Rename(row.id.clone()));
                }
                if ui.small_button(delete_label.as_str()).clicked() {
                    action = Some(SharedPanelAction::Delete(row.id.clone()));
                }
            });
            ui.label(RichText::new(row.detail.as_str()).size(11.0).color(LIGHT_CAD.muted));
            // 管理樹：展開列出全部已挖洞，點一列選取宿主並定位
            ui.push_id(row.id.as_str(), |ui| {
                egui::CollapsingHeader::new(RichText::new(row.uses_header.as_str()).size(11.5))
                    .default_open(false)
                    .show(ui, |ui| {
                        if row.uses.is_empty() {
                            ui.label(
                                RichText::new(no_uses.as_str())
                                    .size(11.5)
                                    .color(LIGHT_CAD.muted),
                            );
                        }
                        for use_row in &row.uses {
                            ui.horizontal_wrapped(|ui| {
                                if use_row.reference.template_part.is_some() {
                                    // 模板不在場景中：只標示，不可點選/刪除
                                    ui.label(
                                        RichText::new(use_row.label.as_str())
                                            .size(11.5)
                                            .color(LIGHT_CAD.muted),
                                    );
                                } else {
                                    if ui
                                        .selectable_label(use_row.selected, use_row.label.as_str())
                                        .clicked()
                                    {
                                        action = Some(SharedPanelAction::SelectUse(
                                            use_row.reference.clone(),
                                            use_row.label.clone(),
                                        ));
                                    }
                                    if let Some(target) = &use_row.reference.target
                                        && ui.small_button(delete_use_label.as_str()).clicked()
                                    {
                                        action = Some(SharedPanelAction::DeleteUse {
                                            target: target.clone(),
                                            hole_id: use_row.reference.hole_id.clone(),
                                        });
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.label(
                                    RichText::new(use_row.detail.as_str())
                                        .size(11.0)
                                        .color(LIGHT_CAD.muted),
                                );
                            });
                        }
                    });
            });
            ui.separator();
        }
        action
    }

    /// 處理共用孔定義管理區的點擊（shared_holes_window_ui 在視窗外呼叫）。
    pub(crate) fn apply_shared_panel_action(&mut self, action: SharedPanelAction, now_sec: f64) {
        match action {
            SharedPanelAction::Capture => self.open_capture_dialog(),
            SharedPanelAction::Use(shared_id) => self.arm_shared_hole(shared_id),
            SharedPanelAction::EditSketch(shared_id) => {
                self.begin_shared_hole_edit(shared_id, now_sec)
            }
            SharedPanelAction::Rename(shared_id) => {
                if let Some(def) = self.session.doc.shared_hole(&shared_id) {
                    let name = def.name.clone();
                    self.shared.dialog = Some(SharedDialog::Rename { shared_id, name });
                }
            }
            SharedPanelAction::Delete(shared_id) => {
                self.exec(Command::DeleteSharedHole { shared_id });
            }
            SharedPanelAction::SelectUse(reference, label) => {
                match (&reference.assembly_id, &reference.focus_id) {
                    (Some(aid), Some(iid)) => {
                        self.select_assembly_instance(aid.clone(), iid.clone())
                    }
                    _ => {
                        if let Some(top) = &reference.top_id {
                            self.session.selection = vec![top.clone()];
                            self.clear_selected_instance();
                            self.sub_sel = None;
                        }
                    }
                }
                // 定位宿主（只框住宿主實體）；網格未就緒時維持選取、
                // 狀態列提示，不亂動視角
                if let Some(focus_id) = &reference.focus_id {
                    self.focus_on_flat(focus_id, now_sec);
                }
                let msg = self.tr_args("msg.shared.located", &[("name", label.as_str())]);
                self.set_ok(msg);
            }
            SharedPanelAction::DeleteUse { target, hole_id } => {
                self.exec(Command::DeleteSharedHoleUse { target, hole_id });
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

    /// 共用孔浮動視窗（入口在工具列「物件樹」下拉）：上半待挖
    /// 控制區、下半定義管理區（含已挖洞管理樹），同一捲動區。
    /// 預設位置與物件樹（左上）、零件庫（其右）、螺紋孔規格窗
    /// （holes.rs 預設 636,10）錯開：寬畫面放右側偏下，窄畫面縮寬
    /// 並改放左上偏下，constrain_to 保證收進畫面內。
    pub(crate) fn shared_holes_window_ui(&mut self, ctx: &Context, stage: Rect) {
        if !self.shared.open
            || self.session.part_editing().is_some()
            || self.session.shared_hole_editing().is_some()
        {
            return;
        }
        let width = 340.0_f32.min((stage.width() - 20.0).max(240.0));
        let default_pos = if stage.width() >= 1000.0 {
            stage.left_top() + egui::vec2(638.0, 64.0)
        } else {
            stage.left_top() + egui::vec2(10.0, 104.0)
        };
        let title = self.tr("panel.shared.title").to_owned();
        let now_sec = ctx.input(|i| i.time);
        let mut open = true;
        let mut shared_action: Option<SharedPanelAction> = None;
        egui::Window::new(title)
            .open(&mut open)
            .default_pos(default_pos)
            .default_width(width)
            .resizable(false)
            .constrain_to(stage)
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_salt("shared_holes_window_scroll")
                    .max_height((stage.height() - 90.0).max(160.0))
                    .show(ui, |ui| {
                        self.shared_hole_controls_ui(ui, now_sec);
                        shared_action = self.shared_section_ui(ui);
                    });
            });
        self.shared.open &= open;
        if let Some(shared_action) = shared_action {
            self.apply_shared_panel_action(shared_action, now_sec);
        }
    }

    /// 共用孔控制區（共用孔視窗上半）：擷取按鈕、共用孔按鈕列
    /// （按下去待挖，旁邊直接放「編輯草圖」）、深度模式、
    /// 選取宿主的已挖洞清單。
    pub(crate) fn shared_hole_controls_ui(&mut self, ui: &mut egui::Ui, now_sec: f64) {
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            return;
        }
        self.validate_shared_hole_state();
        let capture_label = self.tr("panel.shared.capture").to_owned();
        let mut action: Option<ControlAction> = None;
        if ui.button(capture_label.as_str()).clicked() {
            action = Some(ControlAction::Capture);
        }
        let rows = self.shared_rows();
        if rows.is_empty() {
            let hint = self.tr("panel.shared.empty_hint").to_owned();
            ui.label(RichText::new(hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
            self.apply_shared_control_action(action, now_sec);
            return;
        }
        // 共用孔按鈕列：按名字直接待挖，點實體／零件的面就挖；
        // 每列旁邊放「編輯草圖」，開獨立編輯場景、存回連結重挖
        // （與零件庫面板同一入口，使用者在物件樹這區也找得到）。
        let edit_label = self.tr("panel.shared.edit_sketch").to_owned();
        for row in &rows {
            ui.horizontal_wrapped(|ui| {
                let is_armed =
                    self.shared.armed && self.shared.selected_id.as_deref() == Some(row.id.as_str());
                if ui.selectable_label(is_armed, row.name.as_str()).clicked() {
                    action = Some(ControlAction::Use(row.id.clone()));
                }
                if ui.small_button(edit_label.as_str()).clicked() {
                    action = Some(ControlAction::EditSketch(row.id.clone()));
                }
            });
        }
        let through_label = self.tr("panel.shared.through").to_owned();
        let blind_label = self.tr("panel.shared.blind").to_owned();
        let depth_label = self.tr("panel.shared.depth").to_owned();
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.shared.through, true, through_label.as_str());
            ui.radio_value(&mut self.shared.through, false, blind_label.as_str());
            if !self.shared.through {
                ui.label(RichText::new(depth_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                ui.add(
                    egui::DragValue::new(&mut self.shared.depth)
                        .speed(0.5)
                        .range(0.1..=10000.0)
                        .suffix(" mm"),
                );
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
        let target = self.shared_hole_host_target();
        if let Some(target) = target {
            let holes = self.session.doc.shared_holes_for(&target).unwrap_or_default();
            if !holes.is_empty() {
                let list_title = self.tr_args(
                    "panel.shared.hole_list",
                    &[("count", &holes.len().to_string())],
                );
                ui.label(RichText::new(list_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
                let delete_label = self.tr("panel.holes.delete_hole").to_owned();
                let missing_label = self.tr("panel.shared.missing").to_owned();
                let through_word = self.tr("panel.shared.through").to_owned();
                for (idx, hole) in holes.iter().enumerate() {
                    let name = self
                        .session
                        .doc
                        .shared_hole(&hole.shared_id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| missing_label.clone());
                    let depth_text = match hole.depth {
                        None => through_word.clone(),
                        Some(d) => format!("{d:.1} mm"),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} · {} · {}", idx + 1, name, depth_text))
                                .size(11.5),
                        );
                        if ui.small_button(delete_label.as_str()).clicked() {
                            action = Some(ControlAction::DeleteUse {
                                target: target.clone(),
                                hole_id: hole.id.clone(),
                            });
                        }
                    });
                }
            }
        }
        self.apply_shared_control_action(action, now_sec);
    }

    fn apply_shared_control_action(&mut self, action: Option<ControlAction>, now_sec: f64) {
        match action {
            Some(ControlAction::Capture) => self.open_capture_dialog(),
            Some(ControlAction::Use(shared_id)) => self.arm_shared_hole(shared_id),
            Some(ControlAction::EditSketch(shared_id)) => {
                self.begin_shared_hole_edit(shared_id, now_sec)
            }
            Some(ControlAction::DeleteUse { target, hole_id }) => {
                self.exec(Command::DeleteSharedHoleUse { target, hole_id });
            }
            None => {}
        }
    }

    /// 目前選取的共用孔宿主：單選一般實體，或零件目標
    /// （與爆炸／螺孔同一套判斷）。
    fn shared_hole_host_target(&self) -> Option<SharedHoleTarget> {
        if let [id] = self.session.selection.as_slice()
            && matches!(self.session.doc.find(id), Some(SceneNode::Solid(_)))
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
            } else if matches!(self.session.doc.find(&hit.solid_id), Some(SceneNode::Instance(_))) {
                (
                    SharedHoleTarget::Instance {
                        assembly_id: None,
                        instance_id: hit.solid_id.clone(),
                    },
                    hit.solid_id.clone(),
                )
            } else if matches!(self.session.doc.find(&hit.solid_id), Some(SceneNode::Solid(_))) {
                (SharedHoleTarget::Solid(hit.solid_id.clone()), hit.solid_id.clone())
            } else {
                self.set_err(self.tr("err.shared.need_face").to_owned());
                return;
            };
        // 顯示世界矩陣（含爆炸位移）求逆，命中點／法線換回局部座標
        let Some(world) = self
            .session
            .doc
            .flatten_display_at(false, self.explode_percent())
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
            _ => {
                self.session.selection = vec![select_id];
                self.clear_selected_instance();
                self.sub_sel = None;
            }
        }
        let depth = if self.shared.through { None } else { Some(self.shared.depth) };
        let shared_name = self
            .session
            .doc
            .shared_hole(&shared_id)
            .map(|h| h.name.clone())
            .unwrap_or_default();
        self.exec(Command::ApplySharedHole {
            target,
            shared_id,
            position: local_point.to_array(),
            direction: local_dir.normalize().to_array(),
            x_dir: local_x.to_array(),
            depth,
        });
        // 工具保持待挖：同一個面可連續挖多個，Esc 才結束
        if !self.status_err {
            let msg = self.tr_args("msg.shared.drilled_again", &[("name", shared_name.as_str())]);
            self.set_ok(msg);
        }
    }

    // ---------- 編輯共用孔草圖 ----------

    /// 共用孔視窗「編輯草圖」入口：切到獨立草圖編輯場景並進入草圖編輯器。
    fn begin_shared_hole_edit(&mut self, shared_id: String, now_sec: f64) {
        if self.session.part_editing().is_some()
            || self.session.shared_hole_editing().is_some()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
        {
            self.set_err(self.tr("err.shared.edit_busy").to_owned());
            return;
        }
        let rev = self.doc_rev;
        self.exec(Command::BeginSharedHoleEdit { shared_id });
        if rev != self.doc_rev {
            self.shared.armed = false;
            self.holes.armed = false;
            self.parts.open = false;
            self.holes.open = false;
            self.shared.open = false;
            self.show_exploded = true;
            if let Some(sketch_id) = self.session.selection.first().cloned() {
                self.enter_sketch_by_id(&sketch_id, now_sec);
            }
        }
    }

    /// 編輯中橫幅：正在編輯哪個共用孔＋完成／取消（比照零件編輯橫幅）。
    pub(crate) fn shared_hole_edit_banner_ui(&mut self, ctx: &Context, stage: Rect) {
        let Some((_, shared_name)) = self.session.shared_hole_editing() else {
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
            1 => self.finish_shared_hole_edit(ctx),
            2 => self.cancel_shared_hole_edit(),
            _ => {}
        }
    }

    fn finish_shared_hole_edit(&mut self, ctx: &Context) {
        if self.session.shared_hole_editing().is_none() {
            return;
        }
        // 先離開草圖編輯器（圖元已在文件裡），再存回定義重挖全部已挖洞
        self.sketch_session = None;
        let rev = self.doc_rev;
        self.exec(Command::SaveSharedHoleEdit);
        if rev != self.doc_rev {
            self.sub_sel = None;
            self.clear_selected_instance();
            self.inspector.force_resync();
            self.shared.open = true;
        } else {
            // 存回失敗（外型不正確）：留在編輯場景，重新進入草圖編輯器
            let now_sec = ctx.input(|i| i.time);
            if let Some(sketch_id) = self.session.selection.first().cloned() {
                self.enter_sketch_by_id(&sketch_id, now_sec);
            }
        }
    }

    fn cancel_shared_hole_edit(&mut self) {
        if self.session.shared_hole_editing().is_none() {
            return;
        }
        self.sketch_session = None;
        let rev = self.doc_rev;
        self.exec(Command::CancelSharedHoleEdit);
        if rev != self.doc_rev {
            self.sub_sel = None;
            self.clear_selected_instance();
            self.inspector.force_resync();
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
                id: "s1".into(),
                name: "底座".into(),
                auto: None,
                t: at([10.0, 0.0, 0.0]),
                geom: Geom::Prim { kind: PrimKind::Box, params: Default::default() },
                color: "#8aa4c2".into(),
                mat: None,
                hidden: false,
                holes: vec![],
                shared_holes: vec![
                    hole("h1", "sh1", [1.0, 0.0, 0.0], None),
                    hole("h2", "other", [2.0, 0.0, 0.0], None),
                ],
            }),
            SceneNode::Instance(InstanceNode {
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
            }),
            SceneNode::Assembly(AssemblyNode {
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
