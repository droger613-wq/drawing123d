//! 共用孔 UI（V0.21：草圖外型，零件庫定義＋連結重挖）。
//!
//! 流程（使用者定）：零件庫不預先有孔數據——先在實體上以草圖擠出
//! 差集挖好孔（圓／矩形／異形皆可），選該實體（或挖孔用的草圖）按
//! 「共用孔」擷取外型進零件庫，原孔改記為連結的已挖洞。之後在物件
//! 樹或零件庫選共用孔進入待挖狀態，點別的實體／Instance 的面就用
//! 草圖外型挖洞：草圖原點對到點擊點、法向沿面法向、面內基準取
//! 世界 X 軸投影到打孔面（退化時取 Y 軸）；深度每次挖時選貫穿或
//! 盲孔。可連打，Esc 結束。在零件庫按「編輯草圖」打開獨立草圖
//! 編輯場景（沿用草圖編輯器），存回後全部已挖洞一起重挖。
//!
//! 呈現：零件庫面板下方獨立區段（標籤「共用孔」與零件條目區分），
//! 物件樹頂部有待挖控制區（比照螺紋孔控制區）。

use crate::App;
use doc::{SceneNode, SharedHoleTarget};
use eframe::egui::{self, Context, Key, Rect, RichText};
use glam::DVec3;
use session::Command;
use ui_kit::LIGHT_CAD;

/// App 內的共用孔 UI 狀態（掛在 `App::shared`，作法比照 `HoleState`）。
pub(crate) struct SharedHoleState {
    /// 目前選定的共用孔（待挖用）。
    selected_id: Option<String>,
    /// 待挖工具是否啟用（啟用時點實體／Instance 的面就挖）。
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
        Self { selected_id: None, armed: false, through: true, depth: 10.0, dialog: None }
    }
}

enum SharedDialog {
    Capture { node_id: String, name: String },
    Rename { shared_id: String, name: String },
}

/// 零件庫共用孔區段一列的顯示資料（先算好 owned，UI closure 只收集點擊）。
pub(crate) struct SharedRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) detail: String,
}

pub(crate) enum SharedPanelAction {
    Capture,
    Use(String),
    EditSketch(String),
    Rename(String),
    Delete(String),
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
            .map(|h| SharedRow {
                id: h.id.clone(),
                name: crate::panels::name_label(&h.name, h.auto.as_ref(), &self.i18n),
                detail: self.tr_args(
                    "panel.shared.row_detail",
                    &[
                        ("entities", &h.entities.len().to_string()),
                        ("refs", &self.session.doc.shared_hole_ref_count(&h.id).to_string()),
                    ],
                ),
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
                    self.parts.open = true;
                    // 擷取成功直接進入待挖：使用者擷取完通常就是要接著在
                    // 同一個面（或別的面）挖下一個，不必再去按「使用」。
                    if matches!(d, SharedDialog::Capture { .. }) {
                        if let Some(def) = self.session.doc.part_library.shared_holes.last() {
                            let (id, name) = (def.id.clone(), crate::panels::name_label(&def.name, def.auto.as_ref(), &self.i18n));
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

    /// 零件庫面板內的共用孔區段（parts_panel_ui 呼叫）：標籤與零件
    /// 條目區分，每列可待挖／編輯草圖／改名／刪除，頂部有擷取按鈕
    /// 與深度模式。回傳點擊動作給呼叫端在視窗外處理。
    pub(crate) fn shared_section_ui(&mut self, ui: &mut egui::Ui) -> Option<SharedPanelAction> {
        self.validate_shared_hole_state();
        let rows = self.shared_rows();
        let title = self.tr("panel.shared.title").to_owned();
        let tag = self.tr("panel.shared.tag").to_owned();
        let empty = self.tr("panel.shared.empty").to_owned();
        let empty_hint = self.tr("panel.shared.empty_hint").to_owned();
        let capture_label = self.tr("panel.shared.capture").to_owned();
        let use_label = self.tr("panel.shared.use").to_owned();
        let edit_label = self.tr("panel.shared.edit_sketch").to_owned();
        let rename_label = self.tr("panel.shared.rename").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let through_label = self.tr("panel.shared.through").to_owned();
        let blind_label = self.tr("panel.shared.blind").to_owned();
        let depth_label = self.tr("panel.shared.depth").to_owned();
        let armed = self.shared.armed;
        let selected = self.shared.selected_id.clone();
        let mut action: Option<SharedPanelAction> = None;
        ui.separator();
        ui.label(RichText::new(title.as_str()).strong().size(12.5));
        if rows.is_empty() {
            ui.weak(empty.as_str());
            ui.label(RichText::new(empty_hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
        if ui.button(capture_label.as_str()).clicked() {
            action = Some(SharedPanelAction::Capture);
        }
        if !rows.is_empty() {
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
            ui.separator();
        }
        action
    }

    /// 處理零件庫共用孔區段的點擊（parts_panel_ui 在視窗外呼叫）。
    pub(crate) fn apply_shared_panel_action(&mut self, action: SharedPanelAction, now_sec: f64) {
        match action {
            SharedPanelAction::Capture => self.open_capture_dialog(),
            SharedPanelAction::Use(shared_id) => self.arm_shared_hole(shared_id),
            SharedPanelAction::EditSketch(shared_id) => {
                self.begin_shared_hole_edit(shared_id, now_sec)
            }
            SharedPanelAction::Rename(shared_id) => {
                if let Some(def) = self.session.doc.shared_hole(&shared_id) {
                    let name = crate::panels::name_label(&def.name, def.auto.as_ref(), &self.i18n);
                    self.shared.dialog = Some(SharedDialog::Rename { shared_id, name });
                }
            }
            SharedPanelAction::Delete(shared_id) => {
                self.exec(Command::DeleteSharedHole { shared_id });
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

    // ---------- 物件樹控制區 ----------

    /// 共用孔控制區（物件樹頂部，比照螺紋孔控制區）：擷取按鈕、
    /// 共用孔按鈕列（按下去待挖，旁邊直接放「編輯草圖」——原本只有
    /// 零件庫面板有入口，物件樹這區找不到）、深度模式、已挖洞清單。
    pub(crate) fn shared_hole_controls_ui(&mut self, ui: &mut egui::Ui, now_sec: f64) {
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            return;
        }
        self.validate_shared_hole_state();
        ui.separator();
        let title = self.tr("panel.shared.title").to_owned();
        ui.label(RichText::new(title.as_str()).strong().size(12.5));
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
        // 共用孔按鈕列：按名字直接待挖，點實體／Instance 的面就挖；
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

        // 選取宿主的已挖洞清單（一般實體優先，否則 Instance 目標）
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
                        .map(|d| crate::panels::name_label(&d.name, d.auto.as_ref(), &self.i18n))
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

    /// 目前選取的共用孔宿主：單選一般實體，或 Instance 目標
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
    /// exec `ApplySharedHole`。一般實體與 Instance 都能挖；工具保持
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
            .map(|h| crate::panels::name_label(&h.name, h.auto.as_ref(), &self.i18n))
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

    /// 零件庫「編輯草圖」入口：切到獨立草圖編輯場景並進入草圖編輯器。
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
            self.show_tree = true;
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
        let shared_name = crate::panels::name_label(
            shared_name,
            self.session.shared_hole_editing_auto(),
            &self.i18n,
        );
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
            self.parts.open = true;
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
            self.parts.open = true;
        }
    }
}
