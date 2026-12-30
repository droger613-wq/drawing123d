//! 工具列下方的場景分頁列，以及切換場景時收起跟著舊場景的狀態。
//!
//! 每個場景各有自己的物件、動畫、互動與鏡頭；切換是 `Command::SwitchScene`，
//! 復原也可能跳回別的場景，所以收尾統一在 `scene_sync` 比對目前是哪個場景。

use super::state::App;
use doc::{Doc, SceneSet, SceneSlot};
use eframe::egui::{self, Button, Frame, Margin, RichText, TextEdit, Ui, vec2};
use i18n::I18n;
use session::Command;
use std::collections::{HashMap, HashSet};
use viewport::Camera;

/// 分頁高度；手指點得到。
const TAB_HEIGHT: f32 = 28.0;

pub(crate) struct ScenesState {
    /// 分頁列的開關；沒按過時，檔案有多個場景（或取過名字）才顯示。
    open: Option<bool>,
    /// 畫面目前屬於哪個場景。
    shown: String,
    /// 離開場景時的視角，回來時還原。不存檔。
    views: HashMap<String, Camera>,
    /// 改名中的場景 id 與輸入內容。
    rename: Option<(String, String)>,
    /// 和其他場景共用模型的物件；畫物件樹之前更新。
    shared: HashSet<String>,
}

impl Default for ScenesState {
    fn default() -> Self {
        Self { open: None, shown: doc::MAIN_SCENE.into(), views: HashMap::new(), rename: None, shared: HashSet::new() }
    }
}

enum SceneAct {
    Run(Command),
    Rename(String, String),
}

/// 還沒取名的場景依介面語系顯示。
pub(super) fn scene_name<'a>(i18n: &'a I18n, slot: &'a SceneSlot) -> &'a str {
    if slot.name.is_empty() { i18n.t("panel.scene.first") } else { &slot.name }
}

/// 沒跟現有場景重複的「場景 N」。
fn next_name(i18n: &I18n, set: &SceneSet) -> Option<String> {
    (set.list().len() + 1..)
        .map(|n| i18n.t_args("panel.scene.numbered", &[("n", &n.to_string())]))
        .find(|name| set.list().iter().all(|s| scene_name(i18n, s) != name && s.label() != name))
}

/// 正在編輯的場景的名稱。
pub(crate) fn active_scene_name<'a>(i18n: &'a I18n, doc: &'a Doc) -> &'a str {
    let set = doc.scenes();
    set.get(set.active()).map_or("", |slot| scene_name(i18n, slot))
}

/// 匯出對話框的提醒：多個場景時，除了 HTML 只匯出目前的。
pub(crate) fn export_scene_note(i18n: &I18n, doc: &Doc) -> Option<String> {
    (doc.scenes().list().len() > 1)
        .then(|| i18n.t_args("dialog.export_format.scene_only", &[("name", active_scene_name(i18n, doc))]))
}

/// 一個場景的功能選單。
fn scene_menu(ui: &mut Ui, i18n: &I18n, set: &SceneSet, slot: &SceneSlot, out: &mut Vec<SceneAct>) {
    let index = set.list().iter().position(|s| s.id == slot.id).unwrap_or_default();
    let last = set.list().len() - 1;
    let id = || slot.id.clone();
    let mut item = |ui: &mut Ui, key: &str, enabled: bool, why: &str, act: SceneAct| {
        let button = Button::new(i18n.t(key)).min_size(vec2(120.0, TAB_HEIGHT));
        if ui.add_enabled(enabled, button).on_disabled_hover_text(i18n.t(why)).clicked() {
            out.push(act);
            ui.close();
        }
    };
    let name = scene_name(i18n, slot).to_owned();
    item(ui, "panel.scene.rename", true, "", SceneAct::Rename(id(), name.clone()));
    let copy = i18n.t_args("panel.scene.copy_name", &[("name", &name)]);
    let copy = (!set.list().iter().any(|s| scene_name(i18n, s) == copy)).then_some(copy).or_else(|| next_name(i18n, set));
    let duplicate = |share| SceneAct::Run(Command::AddScene { name: copy.clone(), copy_of: Some(id()), share });
    item(ui, "panel.scene.duplicate_shared", true, "", duplicate(true));
    item(ui, "panel.scene.duplicate", true, "", duplicate(false));
    let is_start = set.start() == slot.id;
    item(ui, "panel.scene.set_start", !is_start, "panel.scene.is_start", SceneAct::Run(Command::SetStartScene { id: id() }));
    let left = Command::MoveScene { id: id(), to: index.saturating_sub(1) };
    item(ui, "panel.scene.move_left", index > 0, "panel.scene.at_end", SceneAct::Run(left));
    let right = Command::MoveScene { id: id(), to: index + 1 };
    item(ui, "panel.scene.move_right", index < last, "panel.scene.at_end", SceneAct::Run(right));
    ui.separator();
    item(ui, "panel.scene.delete", last > 0, "panel.scene.keep_one", SceneAct::Run(Command::DeleteScene { id: id() }));
}

impl App {
    /// 現在不能換場景或改場景清單的原因。
    pub(super) fn scene_blocked(&self) -> Option<&'static str> {
        let anim = &self.anim;
        let calculating = self.pending_verify.is_some()
            || !self.pending_bools.is_empty()
            || self.anim_output.frames_job.is_some()
            || anim.collision_job.is_some()
            || anim.physics_job.is_some()
            || anim.stop.running();
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            Some("err.interact.part_editing")
        } else if anim.recording() || self.shots.rig.run.is_some() {
            Some("err.scene.recording")
        } else if self.sketch_session.is_some() || self.feature_session.is_some() || self.arrange.is_some() {
            Some("err.interact.tool_busy")
        } else if self.interact.play().is_some() || self.blocks.preparing() {
            Some("err.interact.playing")
        } else {
            calculating.then_some("err.scene.calculating")
        }
    }

    /// 畫面目前屬於哪個場景。
    #[cfg(test)]
    pub(super) fn scenes_active(&self) -> &str {
        &self.scenes.shown
    }

    /// 分頁列現在有沒有顯示。
    pub(super) fn scenes_shown(&self) -> bool {
        let list = self.session.scenes().list();
        self.scenes.open.unwrap_or(list.len() > 1 || !list[0].name.is_empty())
    }

    /// 「互動」→「場景」：開關分頁列。
    pub(crate) fn scenes_toggle(&mut self) {
        self.scenes.open = Some(!self.scenes_shown());
        self.scenes.rename = None;
    }

    /// 場景分頁列。要在停靠面板之前加入，才會跨整個寬度。
    pub(super) fn scene_tabs_ui(&mut self, ui: &mut Ui) {
        if !self.scenes_shown() {
            return;
        }
        let blocked = self.scene_blocked();
        if blocked.is_some() {
            self.scenes.rename = None;
        }
        let mut out = Vec::new();
        let frame = Frame::NONE.fill(ui_kit::LIGHT_CAD.panel_bg).inner_margin(Margin::symmetric(8, 3));
        egui::Panel::top("scene_tabs").exact_size(TAB_HEIGHT + 8.0).frame(frame).show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("scene_tabs_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = TAB_HEIGHT;
                    self.scene_tabs_row(ui, blocked, &mut out);
                });
            });
        });
        for act in out {
            match act {
                SceneAct::Rename(id, name) => self.scenes.rename = Some((id, name)),
                SceneAct::Run(cmd) => {
                    // 先結束鏡頭試看，視角才會還原成試看之前的
                    self.shots.preview = None;
                    self.shots_end();
                    self.exec(cmd);
                }
            }
        }
    }

    fn scene_tabs_row(&mut self, ui: &mut Ui, blocked: Option<&str>, out: &mut Vec<SceneAct>) {
        let i18n = &self.i18n;
        let set = self.session.scenes();
        let why = blocked.map_or("", |key| i18n.t(key));
        let free = blocked.is_none();
        for slot in set.list() {
            if let Some((id, text)) = &mut self.scenes.rename
                && *id == slot.id
            {
                let r = ui.add(TextEdit::singleline(text).desired_width(120.0).min_size(vec2(0.0, TAB_HEIGHT)));
                if !r.lost_focus() {
                    r.request_focus();
                    continue;
                }
                let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape)) || text.trim() == scene_name(i18n, slot);
                let cmd = Command::RenameScene { id: id.clone(), name: text.clone() };
                self.scenes.rename = None;
                if !cancelled {
                    out.push(SceneAct::Run(cmd));
                }
                continue;
            }
            let active = slot.id == set.active();
            let start = set.list().len() > 1 && slot.id == set.start();
            let name = scene_name(i18n, slot);
            let text = RichText::new(if start { format!("★ {name}") } else { name.to_owned() });
            let text = if active { text.strong() } else { text };
            let tab = Button::new(text).selected(active).min_size(vec2(64.0, TAB_HEIGHT));
            let r = ui.add_enabled(free, tab).on_disabled_hover_text(why);
            let r = r.on_hover_text(i18n.t(if start { "panel.scene.tab_start_tip" } else { "panel.scene.tab_tip" }));
            if r.double_clicked() {
                out.push(SceneAct::Rename(slot.id.clone(), name.to_owned()));
            } else if r.clicked() && !active {
                out.push(SceneAct::Run(Command::SwitchScene { id: slot.id.clone() }));
            }
            r.context_menu(|ui| scene_menu(ui, i18n, set, slot, out));
        }
        let size = vec2(TAB_HEIGHT, TAB_HEIGHT);
        let more = ui.add_enabled(free, Button::new(i18n.t("panel.scene.more")).min_size(size));
        let more = more.on_hover_text(i18n.t("panel.scene.more_tip")).on_disabled_hover_text(why);
        if free && let Some(slot) = set.get(set.active()) {
            egui::Popup::menu(&more).show(|ui| scene_menu(ui, i18n, set, slot, out));
        }
        let add = ui.add_enabled(free, Button::new(i18n.t("panel.scene.add")).min_size(size));
        if add.on_hover_text(i18n.t("panel.scene.add_tip")).on_disabled_hover_text(why).clicked() {
            out.push(SceneAct::Run(Command::AddScene { name: next_name(i18n, set), copy_of: None, share: false }));
        }
    }

    /// 物件樹要標示哪些物件和其他場景共用。
    pub(super) fn scenes_mark_shared(&mut self) {
        self.scenes.shared = self.session.doc.shared_models();
    }

    pub(crate) fn scene_shared(&self, id: &str) -> bool {
        self.scenes.shared.contains(id)
    }

    /// 屬性面板的「出現在哪些場景」：勾選就放進那個場景（共用模型），取消就移出。
    pub(super) fn scene_members_ui(&self, ui: &mut Ui) -> Option<Command> {
        let set = self.session.scenes();
        let ids = self.selection();
        let doc = self.doc();
        if set.list().len() < 2 || ids.is_empty() || ids.iter().any(|id| doc.get(id).is_none()) {
            return None;
        }
        let blocked = self.scene_blocked();
        if matches!(blocked, Some("err.interact.part_editing")) {
            return None;
        }
        let why = blocked.map_or("", |key| self.i18n.t(key));
        let mut out = None;
        ui.separator();
        ui.strong(self.tr("panel.scene.members"));
        let within: Vec<Vec<&str>> = ids.iter().map(|id| doc.model_scenes(id)).collect();
        for slot in set.list() {
            let active = slot.id == set.active();
            let mut on = within.iter().all(|list| list.contains(&slot.id.as_str()));
            let name = scene_name(&self.i18n, slot);
            let text = if active { self.tr_args("panel.scene.member_here", &[("name", name)]) } else { name.to_owned() };
            let r = ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = TAB_HEIGHT;
                ui.add_enabled(!active && blocked.is_none(), egui::Checkbox::new(&mut on, text))
            });
            let r = r.inner.on_disabled_hover_text(if active { self.tr("panel.scene.member_here_tip") } else { why });
            if r.changed() {
                out = Some(Command::SetInScene { ids: ids.clone(), scene: slot.id.clone(), on });
            }
        }
        ui.weak(self.tr("panel.scene.members_note"));
        let shared = within.iter().any(|list| list.len() > 1);
        let button = Button::new(self.tr("panel.scene.unshare")).min_size(vec2(0.0, TAB_HEIGHT));
        let r = ui.add_enabled(shared && blocked.is_none(), button).on_hover_text(self.tr("panel.scene.unshare_tip"));
        if r.on_disabled_hover_text(if shared { why } else { self.tr("panel.scene.not_shared") }).clicked() {
            out = Some(Command::UnshareModels { ids: ids.clone() });
        }
        out
    }

    /// 文件換到別的場景了，就把畫面接過去：收起指向舊場景物件的工具、預覽與選取，
    /// 還原這個場景上次的視角。每次執行指令後與每幀各呼叫一次（AI 套用不經過 `exec`）。
    pub(super) fn scene_sync(&mut self) {
        let editing = self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some();
        if editing || self.session.doc.scenes().active() == self.scenes.shown {
            return;
        }
        let now = self.session.doc.scenes().active().to_owned();
        self.interact_stop();
        self.shots_leave();
        self.scenes.views.insert(self.scenes.shown.clone(), self.camera.clone());
        self.scene_show(now);
    }

    /// 畫面接到目前文件的場景 `now`；離開前要記的視角由呼叫端先記好。
    pub(super) fn scene_show(&mut self, now: String) {
        self.scenes.shown = now;
        self.scenes.rename = None;
        let handles = self.gizmo.enabled;
        self.cancel_active_tools();
        self.gizmo.enabled = handles;
        self.blocks.stop();
        self.blocks.selected = None;
        self.places.leave();
        self.anim_leave_scene();
        self.sub_sel = None;
        self.picked_hole = None;
        self.hover_sub = None;
        self.hovered_top_id = None;
        self.assembly.selected_instance = None;
        self.doc_rev = self.doc_rev.wrapping_add(1);
        match self.scenes.views.get(&self.scenes.shown) {
            Some(view) => {
                self.camera = view.clone();
                self.pending_fit = false;
            }
            None => {
                self.pending_fit = true;
                self.home_if_empty();
            }
        }
    }

    /// 開新檔或開啟別的檔案後：忘掉上一個檔案的視角。
    pub(super) fn scenes_reset(&mut self) {
        self.scenes = ScenesState { shown: self.session.doc.scenes().active().to_owned(), ..Default::default() };
    }

    /// 鏡頭面板可以繼續開著，但不再看著舊場景的鏡頭；視角回到一般的看法。
    pub(super) fn shots_leave(&mut self) {
        self.shots.preview = None;
        self.shots_end();
        self.shots.viewing = None;
        self.shots.rename = None;
        self.shots.rig.about = None;
        self.shots.rig.run = None;
        let plain = Camera::default();
        self.camera.fov_deg = plain.fov_deg;
        self.camera.roll = plain.roll;
        self.camera.lock = plain.lock;
    }

    /// 動畫分頁裡跟著段落走的狀態；動畫模式與面板維持原樣。
    fn anim_leave_scene(&mut self) {
        let anim = &mut self.anim;
        anim.home();
        anim.clip = None;
        anim.sel.clear();
        anim.rename = None;
        anim.explode = None;
        anim.path = None;
        anim.collision_marker = None;
        anim.collision_lines = None;
        anim.physics_lines = None;
        anim.physics_preview = None;
        anim.physics_bounce_edit = None;
        anim.physics_bounce_ring_drag = None;
    }
}

#[cfg(test)]
#[path = "scenes_ui_tests.rs"]
mod tests;
