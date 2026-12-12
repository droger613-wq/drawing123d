//! 螺紋孔 UI（V0.21：HoleSpec 改螺紋專用，instance-local 孔＋命名規格）。
//!
//! 入口在物件樹視窗頂部（「螺紋孔」按鈕＋打孔控制區），與組裝樹、
//! 零件庫、爆炸滑桿放在一起，手機上也是同一區大按鈕好點。
//!
//! 流程：先設定螺紋規格命名存起來（內建 M3–M12 粗牙自動帶攻牙
//! 底孔徑與螺距，或客製孔徑／螺距／名稱；深度選貫穿或盲孔）→
//! 按命名孔（規格清單的「打這個螺孔」或控制區的命名按鈕）進入
//! 待鑽狀態 → 在 3D 視圖點組裝實例／零件庫 Instance 的面
//! （方向沿面法線）→ session 指令 `AddHole` 立即布林切削顯示。
//! 打孔工具保持啟用可連打多顆，按「停止打孔」或 Esc 結束。
//! 螺紋只是標示，切削用底孔徑、不切牙型。孔只影響被點的那個
//! Instance；改規格內容、批次換規格才一次影響多顆（核心層語義）。

use crate::App;
use doc::{HoleCountersink, HoleSpec, SceneNode, THREAD_PRESETS};
use eframe::egui::{self, Context, Key, Rect, RichText};
use glam::DVec3;
use session::{Command, HoleSpecScope};
use std::collections::HashMap;
use ui_kit::LIGHT_CAD;

/// App 內的挖孔 UI 狀態（掛在 `App::holes`，作法比照 `PartsLibraryState`）。
#[derive(Default)]
pub(crate) struct HoleState {
    /// 孔規格管理面板（浮動視窗）是否開著。
    pub(crate) open: bool,
    /// 目前選定的命名螺孔規格（打孔用）。
    selected_spec_id: Option<String>,
    /// 打孔工具是否啟用（啟用時點 Instance 的面就打孔）。
    pub(crate) armed: bool,
    /// 新增／編輯螺紋孔規格對話框。
    dialog: Option<HoleSpecDialog>,
    /// 單一 Instance 批次換規格的來源／目標規格。
    batch_from: Option<String>,
    batch_to: Option<String>,
    /// 規格管理面板每列「全部改為」的目標規格（key 是來源 spec_id）。
    replace_targets: HashMap<String, String>,
}

/// 新增／編輯螺紋孔規格對話框的欄位（`spec_id=None` 是新增）。
/// `preset` 是 `THREAD_PRESETS` 的索引，`None` 是客製規格；
/// 選內建規格自動帶底孔徑／螺距／標示，之後仍可改孔徑與螺距。
struct HoleSpecDialog {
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
    through: bool,
    depth: f64,
    countersink_enabled: bool,
    countersink_diameter: f64,
    countersink_depth: f64,
    countersink_conical: bool,
}

/// 孔規格一列的顯示資料（先算好 owned，UI closure 只收集點擊）。
struct SpecRow {
    id: String,
    name: String,
    detail: String,
}

enum PanelAction {
    Add,
    Use(String),
    Edit(String),
    Delete(String),
    ReplaceAll { from: String, to: String },
}

enum ControlAction {
    AddSpec,
    UseSpec(String),
    TogglePanel,
    ToggleDrill,
    SetHoleSpec { hole_id: String, spec_id: String },
    DeleteHole { hole_id: String },
    BatchInstance { from: String, to: String },
}

enum DialogAction {
    None,
    Save,
    Cancel,
}

/// 數字顯示：去掉尾隨的 0（6.0 → "6"、6.5 → "6.5"）。
fn trim_num(v: f64) -> String {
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

impl App {
    /// 是否有孔規格對話框開著（main 用來停用快捷鍵，比照零件庫對話框）。
    pub(crate) fn holes_dialog_open(&self) -> bool {
        self.holes.dialog.is_some()
    }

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
                &[("diameter", &trim_num(spec.diameter))],
            ),
            Some(depth) => self.tr_args(
                "panel.holes.detail_blind",
                &[
                    ("diameter", &trim_num(spec.diameter)),
                    ("depth", &trim_num(depth)),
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
                &[("pitch", &trim_num(pitch))],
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
                    ("diameter", &trim_num(cs.diameter)),
                    ("depth", &trim_num(cs.depth)),
                ],
            ));
        }
        detail.push_str(" · ");
        detail.push_str(&self.tr_args(
            "panel.holes.refs",
            &[("count", &self.session.doc.hole_spec_ref_count(&spec.id).to_string())],
        ));
        detail
    }

    fn hole_spec_options(&self) -> Vec<(String, String)> {
        self.session
            .doc
            .hole_specs
            .iter()
            .map(|s| (s.id.clone(), crate::panels::name_label(&s.name, s.auto.as_ref(), &self.i18n)))
            .collect()
    }

    /// 選定規格／批次規格失效時（刪除、復原、開新檔）修回有效值；
    /// 沒有規格時打孔工具自動解除。每幀呼叫，涵蓋所有路徑。
    pub(crate) fn validate_hole_state(&mut self) {
        let specs = &self.session.doc.hole_specs;
        let valid = |id: &Option<String>| {
            id.as_deref().is_some_and(|id| specs.iter().any(|s| s.id == id))
        };
        if !valid(&self.holes.selected_spec_id) {
            self.holes.selected_spec_id = specs.first().map(|s| s.id.clone());
        }
        if !valid(&self.holes.batch_from) {
            self.holes.batch_from = specs.first().map(|s| s.id.clone());
        }
        if !valid(&self.holes.batch_to) || self.holes.batch_to == self.holes.batch_from {
            self.holes.batch_to = specs
                .iter()
                .find(|s| Some(&s.id) != self.holes.batch_from.as_ref())
                .map(|s| s.id.clone());
        }
        if self.holes.selected_spec_id.is_none() {
            self.holes.armed = false;
        }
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

    fn open_add_hole_spec_dialog(&mut self) {
        // 預設先選最常用的 M6：底孔徑／螺距／標示／名稱自動帶好，
        // 使用者改名稱或換規格即可存成命名螺孔
        let preset = THREAD_PRESETS.iter().position(|p| p.designation == "M6");
        let m6 = preset.map(|i| THREAD_PRESETS[i]);
        let default_name = m6
            .map(|p| {
                self.tr_args(
                    "panel.holes.default_thread_name",
                    &[("designation", p.designation)],
                )
            })
            .unwrap_or_default();
        self.holes.dialog = Some(HoleSpecDialog {
            spec_id: None,
            preset,
            name: default_name,
            name_auto: true,
            diameter: m6.map(|p| p.tap_drill_diameter).unwrap_or(5.0),
            thread: m6.map(|p| p.label()).unwrap_or_default(),
            thread_auto: true,
            pitch_enabled: true,
            pitch: m6.map(|p| p.pitch).unwrap_or(1.0),
            through: true,
            depth: 10.0,
            countersink_enabled: false,
            countersink_diameter: 11.0,
            countersink_depth: 4.0,
            countersink_conical: false,
        });
    }

    fn open_edit_hole_spec_dialog(&mut self, spec_id: String) {
        let Some(spec) = self.session.doc.hole_spec(&spec_id).cloned() else {
            return;
        };
        // 標示以內建代號開頭（例如 M6 × 0.75）就認回該內建規格，
        // 底孔徑／螺距維持規格存的值（可能已被使用者改過）
        let preset = spec.thread.as_deref().and_then(|thread| {
            THREAD_PRESETS.iter().position(|p| {
                thread == p.designation
                    || thread
                        .strip_prefix(p.designation)
                        .is_some_and(|rest| rest.trim_start().starts_with('×'))
            })
        });
        self.holes.dialog = Some(HoleSpecDialog {
            spec_id: Some(spec.id),
            preset,
            name: crate::panels::name_label(&spec.name, spec.auto.as_ref(), &self.i18n),
            name_auto: false,
            diameter: spec.diameter,
            // 客製標示 token 不塞回編輯欄位（存檔時自動補回），
            // 避免把顯示語言的文字存進檔案
            thread: match spec.thread.as_deref() {
                Some(t) if t.starts_with("custom ") || t.starts_with("客製螺紋 ") => String::new(),
                Some(t) => t.to_owned(),
                None => String::new(),
            },
            thread_auto: preset.is_some(),
            pitch_enabled: spec.pitch.is_some(),
            pitch: spec.pitch.unwrap_or(1.0),
            through: spec.depth.is_none(),
            depth: spec.depth.unwrap_or(10.0),
            countersink_enabled: spec.countersink.is_some(),
            countersink_diameter: spec.countersink.map(|c| c.diameter).unwrap_or(11.0),
            countersink_depth: spec.countersink.map(|c| c.depth).unwrap_or(4.0),
            countersink_conical: spec.countersink.is_some_and(|c| c.conical),
        });
    }

    pub(crate) fn hole_spec_dialog_ui(&mut self, ctx: &Context) {
        // 編輯中的規格已不存在（刪除／復原）就關掉對話框
        let stale = self.holes.dialog.as_ref().is_some_and(|d| {
            d.spec_id
                .as_deref()
                .is_some_and(|id| self.session.doc.hole_spec(id).is_none())
        });
        if stale {
            self.holes.dialog = None;
            return;
        }
        let Some(mut d) = self.holes.dialog.take() else {
            return;
        };
        let title = self
            .tr(if d.spec_id.is_some() {
                "dialog.holes.edit_title"
            } else {
                "dialog.holes.add_title"
            })
            .to_owned();
        let preset_label = self.tr("dialog.holes.preset").to_owned();
        let custom_label = self.tr("dialog.holes.custom").to_owned();
        let preset_options: Vec<String> = THREAD_PRESETS
            .iter()
            .map(|p| {
                self.tr_args(
                    "dialog.holes.preset_option",
                    &[
                        ("label", &p.label()),
                        ("diameter", &trim_num(p.tap_drill_diameter)),
                    ],
                )
            })
            .collect();
        let preset_names: Vec<String> = THREAD_PRESETS
            .iter()
            .map(|p| {
                self.tr_args(
                    "panel.holes.default_thread_name",
                    &[("designation", p.designation)],
                )
            })
            .collect();
        let name_label = self.tr("dialog.holes.name").to_owned();
        let diameter_label = self.tr("dialog.holes.diameter").to_owned();
        let thread_label = self.tr("dialog.holes.thread").to_owned();
        let pitch_label = self.tr("dialog.holes.pitch").to_owned();
        let through_label = self.tr("dialog.holes.through").to_owned();
        let depth_label = self.tr("dialog.holes.depth").to_owned();
        let cs_label = self.tr("dialog.holes.countersink_enabled").to_owned();
        let cs_diameter_label = self.tr("dialog.holes.countersink_diameter").to_owned();
        let cs_depth_label = self.tr("dialog.holes.countersink_depth").to_owned();
        let cs_conical_label = self.tr("dialog.holes.countersink_conical").to_owned();
        let save_label = self.tr("dialog.holes.save").to_owned();
        let cancel_label = self.tr("dialog.confirm.cancel").to_owned();

        let mut action = DialogAction::None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = DialogAction::Cancel;
        }
        egui::Modal::new(egui::Id::unique("hole_spec_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(title.as_str()).strong().size(15.0));
            ui.add_space(4.0);
            // 內建規格下拉：選了自動帶底孔徑／螺距／標示（名稱未改過也跟著換），
            // 之後仍可改孔徑；選「客製」則孔徑／螺距／標示全部自填
            ui.horizontal(|ui| {
                ui.label(RichText::new(preset_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                let selected_text = d
                    .preset
                    .and_then(|i| preset_options.get(i).cloned())
                    .unwrap_or_else(|| custom_label.clone());
                egui::ComboBox::from_id_salt("hole_thread_preset")
                    .selected_text(selected_text)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(d.preset.is_none(), custom_label.as_str()).clicked() {
                            d.preset = None;
                        }
                        for (i, option) in preset_options.iter().enumerate() {
                            if ui.selectable_label(d.preset == Some(i), option.as_str()).clicked()
                                && d.preset != Some(i)
                            {
                                d.preset = Some(i);
                                let preset = THREAD_PRESETS[i];
                                d.diameter = preset.tap_drill_diameter;
                                d.pitch = preset.pitch;
                                d.pitch_enabled = true;
                                d.thread = preset.label();
                                d.thread_auto = true;
                                if d.name_auto {
                                    d.name = preset_names[i].clone();
                                }
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(name_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                if ui
                    .add_sized([260.0, 24.0], egui::TextEdit::singleline(&mut d.name))
                    .changed()
                {
                    d.name_auto = false;
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(thread_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                if ui
                    .add(egui::TextEdit::singleline(&mut d.thread).desired_width(160.0))
                    .changed()
                {
                    d.thread_auto = false;
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(diameter_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                ui.add(egui::DragValue::new(&mut d.diameter).speed(0.1).range(0.01..=1000.0));
                ui.label(RichText::new("mm").size(11.5).color(LIGHT_CAD.muted));
                ui.checkbox(&mut d.pitch_enabled, pitch_label.as_str());
                if ui
                    .add_enabled(
                        d.pitch_enabled,
                        egui::DragValue::new(&mut d.pitch).speed(0.05).range(0.01..=100.0),
                    )
                    .changed()
                    && d.thread_auto
                    && let Some(preset) = d.preset.map(|i| THREAD_PRESETS[i])
                {
                    // 改螺距時自動標示跟著改（M6 × 1.0 → M6 × 0.75）
                    d.thread = preset.label_with_pitch(d.pitch);
                }
                ui.label(RichText::new("mm").size(11.5).color(LIGHT_CAD.muted));
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.through, through_label.as_str());
                if !d.through {
                    ui.label(RichText::new(depth_label.as_str()).size(12.0).color(LIGHT_CAD.muted));
                    ui.add(egui::DragValue::new(&mut d.depth).speed(0.5).range(0.01..=10000.0));
                    ui.label(RichText::new("mm").size(11.5).color(LIGHT_CAD.muted));
                }
            });
            ui.checkbox(&mut d.countersink_enabled, cs_label.as_str());
            if d.countersink_enabled {
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(
                        RichText::new(cs_diameter_label.as_str())
                            .size(12.0)
                            .color(LIGHT_CAD.muted),
                    );
                    ui.add(
                        egui::DragValue::new(&mut d.countersink_diameter)
                            .speed(0.1)
                            .range(0.01..=1000.0),
                    );
                    ui.label(
                        RichText::new(cs_depth_label.as_str())
                            .size(12.0)
                            .color(LIGHT_CAD.muted),
                    );
                    ui.add(
                        egui::DragValue::new(&mut d.countersink_depth)
                            .speed(0.1)
                            .range(0.01..=10000.0),
                    );
                    ui.label(RichText::new("mm").size(11.5).color(LIGHT_CAD.muted));
                });
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.checkbox(&mut d.countersink_conical, cs_conical_label.as_str());
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(save_label.as_str()).clicked() {
                    action = DialogAction::Save;
                }
                if ui.button(cancel_label.as_str()).clicked() {
                    action = DialogAction::Cancel;
                }
            });
        });
        match action {
            DialogAction::None => self.holes.dialog = Some(d),
            DialogAction::Cancel => {}
            DialogAction::Save => {
                // 標示留空時 doc 補客製標示；螺距未勾選（舊檔遷移）存 None
                let thread = Some(d.thread.trim().to_owned()).filter(|t| !t.is_empty());
                let pitch = d.pitch_enabled.then_some(d.pitch);
                let depth = (!d.through).then_some(d.depth);
                let countersink = d.countersink_enabled.then_some(HoleCountersink {
                    diameter: d.countersink_diameter,
                    depth: d.countersink_depth,
                    conical: d.countersink_conical,
                });
                let rev = self.doc_rev;
                match &d.spec_id {
                    Some(spec_id) => self.exec(Command::UpdateHoleSpec {
                        spec_id: spec_id.clone(),
                        name: d.name.clone(),
                        diameter: d.diameter,
                        thread,
                        pitch,
                        depth,
                        countersink,
                    }),
                    None => self.exec(Command::AddHoleSpec {
                        name: d.name.clone(),
                        diameter: d.diameter,
                        thread,
                        pitch,
                        depth,
                        countersink,
                    }),
                }
                if rev != self.doc_rev {
                    // 成功：選定這個規格並打開管理面板，讓使用者看到結果
                    self.holes.selected_spec_id = d
                        .spec_id
                        .clone()
                        .or_else(|| self.session.doc.hole_specs.last().map(|s| s.id.clone()));
                    self.holes.open = true;
                } else {
                    // 失敗（例如沉孔直徑太小）保留對話框，錯誤訊息已由 exec 顯示
                    self.holes.dialog = Some(d);
                }
            }
        }
    }

    // ---------- 孔規格管理面板 ----------

    /// 螺紋孔規格浮動視窗：命名規格列表（明細＋引用數）、
    /// 「打這個螺孔」直接進入待鑽狀態、新增／編輯／刪除、
    /// 每列可把全部引用該規格的孔批次改指到另一規格。
    pub(crate) fn holes_panel_ui(&mut self, ctx: &Context, stage: Rect) {
        // 零件編輯中孔規格庫收起來了（孔是 instance-local，不屬於零件幾何）
        if !self.holes.open || self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            return;
        }
        self.validate_hole_state();
        let rows: Vec<SpecRow> = self
            .session
            .doc
            .hole_specs
            .iter()
            .map(|s| SpecRow {
                id: s.id.clone(),
                name: crate::panels::name_label(&s.name, s.auto.as_ref(), &self.i18n),
                detail: self.hole_spec_detail(s),
            })
            .collect();
        let options = self.hole_spec_options();
        let title = self.tr("panel.holes.title").to_owned();
        let empty = self.tr("panel.holes.empty").to_owned();
        let empty_hint = self.tr("panel.holes.empty_hint").to_owned();
        let add_label = self.tr("panel.holes.add_spec").to_owned();
        let use_label = self.tr("panel.holes.use_spec").to_owned();
        let edit_label = self.tr("panel.parts.edit").to_owned();
        let delete_label = self.tr("panel.parts.delete").to_owned();
        let replace_label = self.tr("panel.holes.replace_to").to_owned();
        let batch_label = self.tr("panel.holes.batch_apply").to_owned();

        let mut open = true;
        let mut action: Option<PanelAction> = None;
        egui::Window::new(title)
            .open(&mut open)
            .default_pos(stage.left_top() + egui::vec2(636.0, 10.0))
            .default_width(360.0)
            .resizable(false)
            .constrain_to(stage)
            .show(ctx, |ui| {
                ui.set_width(360.0);
                if rows.is_empty() {
                    ui.weak(empty.as_str());
                    ui.label(RichText::new(empty_hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
                }
                if ui.button(add_label.as_str()).clicked() {
                    action = Some(PanelAction::Add);
                }
                egui::ScrollArea::vertical()
                    .id_salt("hole_specs_scroll")
                    .max_height((stage.height() - 130.0).max(160.0))
                    .show(ui, |ui| {
                        for row in &rows {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(row.name.as_str()).strong().size(12.5));
                                if ui.small_button(use_label.as_str()).clicked() {
                                    action = Some(PanelAction::Use(row.id.clone()));
                                }
                                if ui.small_button(edit_label.as_str()).clicked() {
                                    action = Some(PanelAction::Edit(row.id.clone()));
                                }
                                if ui.small_button(delete_label.as_str()).clicked() {
                                    action = Some(PanelAction::Delete(row.id.clone()));
                                }
                            });
                            ui.label(
                                RichText::new(row.detail.as_str())
                                    .size(11.0)
                                    .color(LIGHT_CAD.muted),
                            );
                            if options.len() >= 2 {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(replace_label.as_str())
                                            .size(11.5)
                                            .color(LIGHT_CAD.muted),
                                    );
                                    let fallback = options
                                        .iter()
                                        .find(|(id, _)| id != &row.id)
                                        .map(|(id, _)| id.clone());
                                    let target = self
                                        .holes
                                        .replace_targets
                                        .entry(row.id.clone())
                                        .or_insert_with(|| fallback.clone().unwrap_or_default());
                                    if target == &row.id
                                        || !options.iter().any(|(id, _)| id == target)
                                    {
                                        *target = fallback.unwrap_or_default();
                                    }
                                    let mut selected = Some(target.clone());
                                    spec_combo(
                                        ui,
                                        &format!("hole_replace_{}", row.id),
                                        &options,
                                        &mut selected,
                                        150.0,
                                    );
                                    if let Some(to) = selected {
                                        *target = to.clone();
                                        if ui.small_button(batch_label.as_str()).clicked() {
                                            action = Some(PanelAction::ReplaceAll {
                                                from: row.id.clone(),
                                                to,
                                            });
                                        }
                                    }
                                });
                            }
                            ui.separator();
                        }
                    });
            });
        self.holes.open &= open;
        match action {
            Some(PanelAction::Add) => self.open_add_hole_spec_dialog(),
            Some(PanelAction::Use(spec_id)) => {
                // 按命名孔直接待鑽：點 Instance 的面就照這條規格鑽，可連打
                self.holes.selected_spec_id = Some(spec_id);
                self.holes.armed = true;
                self.shared.armed = false;
                self.set_ok(self.tr("msg.holes.armed").to_owned());
            }
            Some(PanelAction::Edit(spec_id)) => self.open_edit_hole_spec_dialog(spec_id),
            Some(PanelAction::Delete(spec_id)) => {
                self.exec(Command::DeleteHoleSpec { spec_id });
            }
            Some(PanelAction::ReplaceAll { from, to }) => {
                self.exec(Command::ReplaceHoleSpec {
                    from_spec_id: from,
                    to_spec_id: to,
                    scope: HoleSpecScope::All,
                });
            }
            None => {}
        }
    }

    // ---------- 打孔控制區（物件樹視窗頂部） ----------

    /// 打孔控制區：選規格、打孔開關、選取 Instance 的孔清單
    /// （單顆改規格／刪除）、單一 Instance 內批次換規格。
    pub(crate) fn hole_controls_ui(&mut self, ui: &mut egui::Ui) {
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            return;
        }
        self.validate_hole_state();
        ui.separator();
        let title = self.tr("panel.holes.title").to_owned();
        ui.label(RichText::new(title.as_str()).strong().size(12.5));
        let options = self.hole_spec_options();
        if options.is_empty() {
            let empty_hint = self.tr("panel.holes.empty_hint").to_owned();
            ui.label(RichText::new(empty_hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
            let add_label = self.tr("panel.holes.add_spec").to_owned();
            if ui.button(add_label.as_str()).clicked() {
                self.open_add_hole_spec_dialog();
            }
            return;
        }

        let select_label = self.tr("panel.holes.select_spec").to_owned();
        let manage_label = self.tr("panel.holes.manage").to_owned();
        let add_label = self.tr("panel.holes.add_spec").to_owned();
        let mut action: Option<ControlAction> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(select_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
            spec_combo(
                ui,
                "hole_selected_spec",
                &options,
                &mut self.holes.selected_spec_id,
                150.0,
            );
            if ui.small_button(manage_label.as_str()).clicked() {
                action = Some(ControlAction::TogglePanel);
            }
            if ui.small_button(add_label.as_str()).clicked() {
                action = Some(ControlAction::AddSpec);
            }
        });

        // 命名螺孔按鈕列：按下去直接待鑽，點 Instance 的面就鑽
        // （不必先選取 Instance；被點的 Instance 就是目標）
        ui.horizontal_wrapped(|ui| {
            for (id, name) in &options {
                let selected = self.holes.armed
                    && self.holes.selected_spec_id.as_deref() == Some(id.as_str());
                if ui.selectable_label(selected, name.as_str()).clicked() {
                    action = Some(ControlAction::UseSpec(id.clone()));
                }
            }
        });

        // 打孔目標：選取的組裝實例優先，否則選取的 Instance 節點
        // （與爆炸編輯同一套目標判斷）。沒選目標不解除待鑽狀態，
        // 因為按命名孔後是靠點面決定目標；只提示孔清單需要選取。
        let target = self.explode_edit_target();
        let Some((assembly_id, instance_id)) = target else {
            let hint = self
                .tr(if self.holes.armed {
                    "panel.holes.drilling_hint"
                } else {
                    "panel.holes.need_target"
                })
                .to_owned();
            ui.label(RichText::new(hint.as_str()).size(11.5).color(LIGHT_CAD.muted));
            self.apply_hole_control_action(action, None);
            return;
        };

        let drill_label = self
            .tr(if self.holes.armed {
                "panel.holes.stop_drill"
            } else {
                "panel.holes.drill"
            })
            .to_owned();
        let drill_hint = self
            .tr(if self.holes.armed {
                "panel.holes.drilling_hint"
            } else {
                "panel.holes.drill_hint"
            })
            .to_owned();
        ui.horizontal_wrapped(|ui| {
            if ui.button(drill_label.as_str()).clicked() {
                action = Some(ControlAction::ToggleDrill);
            }
            ui.label(RichText::new(drill_hint.as_str()).size(11.0).color(LIGHT_CAD.muted));
        });

        // 這個 Instance 的孔清單：規格名稱下拉（單顆改規格）＋刪除
        let holes = self
            .session
            .doc
            .holes_for(assembly_id.as_deref(), &instance_id)
            .unwrap_or_default();
        let list_title = self.tr_args(
            "panel.holes.hole_list",
            &[("count", &holes.len().to_string())],
        );
        ui.label(RichText::new(list_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
        if holes.is_empty() {
            let empty = self.tr("panel.holes.hole_empty").to_owned();
            ui.label(RichText::new(empty.as_str()).size(11.5).color(LIGHT_CAD.muted));
        }
        let delete_label = self.tr("panel.holes.delete_hole").to_owned();
        let missing_label = self.tr("panel.holes.missing_spec").to_owned();
        for (idx, hole) in holes.iter().enumerate() {
            let row_label = self.tr_args(
                "panel.holes.hole_row",
                &[("n", &(idx + 1).to_string())],
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(row_label.as_str()).size(11.5));
                if options.iter().any(|(id, _)| id == &hole.spec_id) {
                    let mut selected = Some(hole.spec_id.clone());
                    spec_combo(
                        ui,
                        &format!("hole_row_spec_{}", hole.id),
                        &options,
                        &mut selected,
                        150.0,
                    );
                    if let Some(spec_id) = selected
                        && spec_id != hole.spec_id
                    {
                        action = Some(ControlAction::SetHoleSpec {
                            hole_id: hole.id.clone(),
                            spec_id,
                        });
                    }
                } else {
                    // 引用不存在的規格（壞檔）：顯示缺失，仍可刪除這顆孔
                    ui.label(
                        RichText::new(missing_label.as_str())
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                }
                if ui.small_button(delete_label.as_str()).clicked() {
                    action = Some(ControlAction::DeleteHole { hole_id: hole.id.clone() });
                }
            });
        }

        // 單一 Instance 內批次換規格
        if options.len() >= 2 && !holes.is_empty() {
            let batch_title = self.tr("panel.holes.batch_instance").to_owned();
            let from_label = self.tr("panel.holes.batch_from").to_owned();
            let to_label = self.tr("panel.holes.batch_to").to_owned();
            let apply_label = self.tr("panel.holes.batch_apply").to_owned();
            ui.label(RichText::new(batch_title.as_str()).size(11.5).color(LIGHT_CAD.muted));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(from_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                spec_combo(ui, "hole_batch_from", &options, &mut self.holes.batch_from, 130.0);
                ui.label(RichText::new(to_label.as_str()).size(11.5).color(LIGHT_CAD.muted));
                spec_combo(ui, "hole_batch_to", &options, &mut self.holes.batch_to, 130.0);
                let ready = self.holes.batch_from.is_some()
                    && self.holes.batch_to.is_some()
                    && self.holes.batch_from != self.holes.batch_to;
                if ui
                    .add_enabled(ready, egui::Button::new(apply_label.as_str()))
                    .clicked()
                    && let (Some(from), Some(to)) =
                        (self.holes.batch_from.clone(), self.holes.batch_to.clone())
                {
                    action = Some(ControlAction::BatchInstance { from, to });
                }
            });
        }

        self.apply_hole_control_action(action, Some((assembly_id, instance_id)));
    }

    fn apply_hole_control_action(
        &mut self,
        action: Option<ControlAction>,
        target: Option<(Option<String>, String)>,
    ) {
        match action {
            Some(ControlAction::AddSpec) => self.open_add_hole_spec_dialog(),
            Some(ControlAction::UseSpec(spec_id)) => {
                // 再按一次同一條命名孔就停止待鑽（切換）
                if self.holes.armed
                    && self.holes.selected_spec_id.as_deref() == Some(spec_id.as_str())
                {
                    self.holes.armed = false;
                    self.set_ok(self.tr("msg.holes.cancelled").to_owned());
                } else {
                    self.holes.selected_spec_id = Some(spec_id);
                    self.holes.armed = true;
                    self.shared.armed = false;
                    self.set_ok(self.tr("msg.holes.armed").to_owned());
                }
            }
            Some(ControlAction::TogglePanel) => self.holes.open = !self.holes.open,
            Some(ControlAction::ToggleDrill) => {
                self.holes.armed = !self.holes.armed;
                if self.holes.armed {
                    self.set_ok(self.tr("msg.holes.armed").to_owned());
                } else {
                    self.set_ok(self.tr("msg.holes.cancelled").to_owned());
                }
            }
            Some(ControlAction::SetHoleSpec { hole_id, spec_id }) => {
                if let Some((assembly_id, instance_id)) = target {
                    self.exec(Command::SetHoleSpec {
                        assembly_id,
                        instance_id,
                        hole_id,
                        spec_id,
                    });
                }
            }
            Some(ControlAction::DeleteHole { hole_id }) => {
                if let Some((assembly_id, instance_id)) = target {
                    self.exec(Command::DeleteHole {
                        assembly_id,
                        instance_id,
                        hole_id,
                    });
                }
            }
            Some(ControlAction::BatchInstance { from, to }) => {
                if let Some((assembly_id, instance_id)) = target {
                    self.exec(Command::ReplaceHoleSpec {
                        from_spec_id: from,
                        to_spec_id: to,
                        scope: HoleSpecScope::Instance { assembly_id, instance_id },
                    });
                }
            }
            None => {}
        }
    }

    // ---------- 3D 點面打孔 ----------

    /// 打孔工具啟用時點到實體面：把世界座標的命中點／法線換算回
    /// Instance 原型局部座標（扣除爆炸顯示位移與擺放變換），
    /// 再 exec `AddHole`。點到非 Instance 的實體只提示、不打孔。
    /// 工具保持啟用，可連打多顆；Esc 或「停止打孔」結束。
    pub(crate) fn hole_click(&mut self, hit: viewport::PickHit) {
        if !self.holes.armed {
            return;
        }
        let Some(spec_id) = self.holes.selected_spec_id.clone() else {
            self.set_err(self.tr("err.holes.need_spec").to_owned());
            self.holes.open = true;
            return;
        };
        // 目標：組裝實例（solid_id 是 instance id）或 Instance 節點
        let (assembly_id, instance_id) =
            if let Some(iid) = self.assembly_instance_for_pick(&hit.top_id, &hit.solid_id) {
                (Some(hit.top_id.clone()), iid)
            } else if matches!(self.session.doc.find(&hit.solid_id), Some(SceneNode::Instance(_))) {
                (None, hit.solid_id.clone())
            } else {
                self.set_err(self.tr("err.holes.need_instance").to_owned());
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
            self.set_err(self.tr("err.holes.need_face").to_owned());
            return;
        };
        let inv = world.inverse();
        let local_point = inv.transform_point3(DVec3::new(
            hit.point.x as f64,
            hit.point.y as f64,
            hit.point.z as f64,
        ));
        let local_dir = inv.transform_vector3(DVec3::new(
            hit.normal.x as f64,
            hit.normal.y as f64,
            hit.normal.z as f64,
        ));
        if !local_point.is_finite() || !local_dir.is_finite() || local_dir.length_squared() <= 1e-18 {
            self.set_err(self.tr("err.holes.need_face").to_owned());
            return;
        }
        // 選取同步到被打的 Instance，孔清單立刻顯示新孔
        match &assembly_id {
            Some(aid) => self.select_assembly_instance(aid.clone(), instance_id.clone()),
            None => {
                self.session.selection = vec![instance_id.clone()];
                self.clear_selected_instance();
                self.sub_sel = None;
            }
        }
        self.exec(Command::AddHole {
            assembly_id,
            instance_id,
            position: local_point.to_array(),
            direction: local_dir.normalize().to_array(),
            spec_id,
        });
    }
}
