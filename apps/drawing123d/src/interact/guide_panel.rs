//! 「解說」面板：一列一步，選場景、鏡頭、動畫與要標示的零件，再寫說明。
//!
//! 寬的畫面排成表格，窄的（手機、小視窗）每一步變成一張卡片，兩種排法用同樣的欄位。
//! 這裡只收集修改，整份改好後由 `app/guide_ui.rs` 送一筆 Command。

use super::camera_rig::clock;
use super::guide_act::GripEdit;
use super::guide_next::Typed;
use super::guide_film::{Film, FilmDialog};
use super::guide_voice::{GuideSound, VoiceAct};
use super::guide_watch::Watch;
use doc::{Doc, SceneView, StepLook};
use eframe::egui::{self, Button, Color32, ComboBox, DragValue, Frame, Layout, RichText, Ui, vec2};
use geom::anim::AnimTarget;
use geom::guide::{Guide, GuideStep, Next, STEP_SECS};
use geom::viewer_html::ViewerLang;
use i18n::I18n;
use std::collections::HashSet;
use ui_kit::LIGHT_CAD;

/// 手指按得到的高度。
pub(super) const TOUCH: f32 = 32.0;
/// 比這窄就排成卡片。
const TABLE: f32 = 1110.0;
/// 表格各欄的寬度：編號、場景、鏡頭、動畫、標示；說明用剩下的，再來是下一步與順序。
const COLS: [f32; 5] = [40.0, 120.0, 190.0, 130.0, 150.0];
const TAIL: [f32; 2] = [150.0, 112.0];
pub(super) const GAP: f32 = 8.0;
/// 每一列外框留的邊。
const EDGE: f32 = 4.0;
const RECORD: Color32 = Color32::from_rgb(197, 34, 31);

pub(crate) struct GuideState {
    pub(crate) open: bool,
    /// 目前這一步的 id。
    pub(crate) current: Option<String>,
    /// 正在寫哪一種語言。
    pub(crate) lang: ViewerLang,
    /// 還沒寫進文件的說明或選項。
    pub(crate) text: Option<Typed>,
    /// 拖動或輸入中的秒數。
    pub(crate) secs: Option<(String, f64)>,
    /// 拖動中的工具握法。
    pub(crate) grip: Option<GripEdit>,
    /// 要亮起來的零件。
    pub(crate) lit: HashSet<String>,
    /// 正在觀看；這時面板收起來。
    pub(crate) watch: Option<Watch>,
    pub(crate) sound: GuideSound,
    /// 匯出影片的對話框，以及正在做的影片。
    pub(crate) film_dialog: Option<FilmDialog>,
    pub(crate) film: Option<Film>,
    /// 做影片時畫面的時間走得和平常不一樣，之後要接得上：畫面時間比真正的時間快幾秒。
    pub(crate) clock_shift: f64,
}

impl Default for GuideState {
    fn default() -> Self {
        let lang = ViewerLang::ZhTw;
        Self {
            open: false,
            current: None,
            lang,
            text: None,
            secs: None,
            grip: None,
            lit: HashSet::new(),
            watch: None,
            sound: Default::default(),
            film_dialog: None,
            film: None,
            clock_shift: 0.0,
        }
    }
}

pub(crate) enum GuideExit {
    Set(Guide),
    /// 在目前這一步後面加一步。
    Add,
    /// 到這一步：換場景、鏡頭、動畫與標示。
    Show(String),
    /// 用目前畫面當這一步的鏡頭。
    UseView(String),
    Record(String),
    StopRecord,
    /// 在這一步加一個定點，讓人物（id）走過去。
    Spot(String, String),
    /// 結束動畫預覽，回到模型的樣子。
    Home,
    /// 從第一步開始觀看。
    Watch,
    Voice(VoiceAct),
    ExportHtml,
    ExportFilm,
}

pub(crate) struct GuideCtx<'a> {
    pub(crate) state: &'a mut GuideState,
    pub(crate) doc: &'a Doc,
    pub(crate) i18n: &'a I18n,
    /// 場景的 id 與名稱。
    pub(crate) scenes: Vec<(String, String)>,
    /// 不能換步驟或改鏡頭的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
    /// 正在錄的步驟與錄了幾秒。
    pub(crate) recording: Option<(String, f64)>,
    /// 模型正停在動畫的樣子。
    pub(crate) posed: bool,
    /// 目前這一步裡，手碰不到目標的人物。
    pub(crate) short: Vec<String>,
    /// 3D 畫面選取的物件。
    pub(crate) target: Option<AnimTarget>,
    /// 改到一半的整份步驟。
    pub(crate) draft: Guide,
    pub(crate) exits: &'a mut Vec<GuideExit>,
}

fn cell<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layout = Layout::top_down(egui::Align::Min);
    ui.allocate_ui_with_layout(vec2(width, TOUCH), layout, |ui| {
        ui.set_width(width);
        add(ui)
    })
    .inner
}

impl GuideCtx<'_> {
    pub(super) fn small(&self, key: &str) -> RichText {
        RichText::new(self.i18n.t(key)).color(LIGHT_CAD.muted).size(12.0)
    }

    pub(super) fn button(&self, ui: &mut Ui, on: bool, key: &str) -> egui::Response {
        let why = self.i18n.t(self.blocked.unwrap_or("panel.guide.go_first"));
        ui.add_enabled(on, Button::new(self.i18n.t(key)).min_size(vec2(0.0, TOUCH))).on_disabled_hover_text(why)
    }

    pub(super) fn change(&mut self, id: &str, f: impl FnOnce(&mut GuideStep)) {
        if let Some(step) = self.draft.steps.iter_mut().find(|s| s.id == id) {
            f(step);
        }
    }

    pub(crate) fn panel_ui(&mut self, ui: &mut Ui) {
        self.head_ui(ui);
        ui.separator();
        let doc = self.doc;
        egui::ScrollArea::vertical().id_salt("guide_steps").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.spacing_mut().item_spacing.x = GAP;
            if doc.guide.is_empty() {
                ui.label(self.small("panel.guide.empty"));
                return;
            }
            let table = ui.available_width() >= TABLE;
            if table {
                self.titles_ui(ui);
            }
            for (index, step) in doc.guide.steps.iter().enumerate() {
                let look = doc.step_look(step);
                let view = doc.scene_view(&step.scene);
                let row = Row { index, step, look: &look, view: view.as_ref() };
                ui.push_id(&step.id, |ui| self.step_ui(ui, &row, table));
            }
        });
        if self.draft != doc.guide {
            // 其他動作要看得到剛改好的內容
            self.exits.insert(0, GuideExit::Set(std::mem::take(&mut self.draft)));
        }
    }

    fn head_ui(&mut self, ui: &mut Ui) {
        let doc = self.doc;
        ui.horizontal_wrapped(|ui| {
            ui.strong(self.i18n.t("panel.guide.title"));
            if self.button(ui, self.blocked.is_none(), "panel.guide.add").on_hover_text(self.i18n.t("panel.guide.add_tip")).clicked() {
                self.exits.push(GuideExit::Add);
            }
            if self.posed && self.button(ui, true, "panel.guide.home").on_hover_text(self.i18n.t("panel.guide.home_tip")).clicked() {
                self.exits.push(GuideExit::Home);
            }
            let steps = &doc.guide.steps;
            if steps.is_empty() {
                return;
            }
            let free = self.blocked.is_none();
            let buttons = [("watch", free, GuideExit::Watch), ("export", true, GuideExit::ExportHtml), ("film", free, GuideExit::ExportFilm)];
            for (key, on, exit) in buttons {
                let tip = self.i18n.t(&format!("panel.guide.{key}_tip")).to_owned();
                if self.button(ui, on, &format!("panel.guide.{key}")).on_hover_text(tip).clicked() {
                    self.exits.push(exit);
                }
            }
            self.lang_ui(ui);
            self.music_ui(ui);
            let (count, secs) = (steps.len().to_string(), format!("{:.0}", doc.guide_secs()));
            let mut total = self.i18n.t_args("panel.guide.total", &[("count", &count), ("secs", &secs)]);
            let english = self.state.lang == ViewerLang::En;
            let blank = |s: &&GuideStep| if english { s.text_en.trim().is_empty() } else { s.text.trim().is_empty() };
            let silent = steps.iter().filter(blank).count();
            if silent > 0 {
                let key = if english { "panel.guide.silent_en" } else { "panel.guide.silent" };
                total += &self.i18n.t_args(key, &[("count", &silent.to_string())]);
            }
            ui.label(RichText::new(total).color(LIGHT_CAD.muted).size(12.0));
        });
    }

    /// 換成寫另一種語言的說明與選項。
    fn lang_ui(&mut self, ui: &mut Ui) {
        let (key, other) = match self.state.lang {
            ViewerLang::ZhTw => ("panel.guide.lang_zh", ViewerLang::En),
            ViewerLang::En => ("panel.guide.lang_en", ViewerLang::ZhTw),
        };
        if self.button(ui, true, key).on_hover_text(self.i18n.t("panel.guide.lang_tip")).clicked() {
            self.state.lang = other;
        }
    }

    /// 說明那一欄多寬；`width` 是整列（不含外框）的寬度。
    fn text_width(width: f32) -> f32 {
        let fixed: f32 = COLS.iter().chain(&TAIL).sum();
        (width - fixed - GAP * 8.0).max(160.0)
    }

    fn titles_ui(&self, ui: &mut Ui) {
        let text = Self::text_width(ui.available_width() - EDGE * 2.0);
        let keys = ["number", "scene", "view", "clip", "mark", "text", "next", "order"];
        let widths = COLS.into_iter().chain([text]).chain(TAIL);
        ui.horizontal(|ui| {
            ui.add_space(EDGE);
            for (key, width) in keys.into_iter().zip(widths) {
                let label = self.small(&format!("panel.guide.col.{key}"));
                ui.allocate_ui_with_layout(vec2(width, 16.0), Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_width(width);
                    ui.label(label);
                });
            }
        });
    }

    fn step_ui(&mut self, ui: &mut Ui, row: &Row, table: bool) {
        let on = self.state.current.as_deref() == Some(&row.step.id);
        let fill = if on { LIGHT_CAD.accent_bg } else { Color32::TRANSPARENT };
        let edge = if table { egui::Stroke::NONE } else { egui::Stroke::new(1.0, LIGHT_CAD.panel_stroke) };
        Frame::NONE.fill(fill).stroke(edge).corner_radius(6).inner_margin(EDGE).show(ui, |ui| {
            if table { self.table_ui(ui, row, on) } else { self.card_ui(ui, row, on) }
            self.acts_ui(ui, row, on);
            self.choices_ui(ui, row);
        });
    }

    fn table_ui(&mut self, ui: &mut Ui, row: &Row, on: bool) {
        let text = Self::text_width(ui.available_width());
        ui.horizontal_top(|ui| {
            cell(ui, COLS[0], |ui| self.number_ui(ui, row, on));
            cell(ui, COLS[1], |ui| self.scene_ui(ui, row, COLS[1]));
            cell(ui, COLS[2], |ui| self.view_ui(ui, row));
            cell(ui, COLS[3], |ui| self.clip_ui(ui, row, COLS[3]));
            cell(ui, COLS[4], |ui| self.mark_ui(ui, row, COLS[4]));
            cell(ui, text, |ui| {
                self.text_ui(ui, row);
                self.voice_ui(ui, row);
            });
            cell(ui, TAIL[0], |ui| self.leave_ui(ui, row));
            cell(ui, TAIL[1], |ui| self.order_ui(ui, row));
        });
    }

    fn card_ui(&mut self, ui: &mut Ui, row: &Row, on: bool) {
        let half = ((ui.available_width() - GAP) * 0.5).max(100.0);
        ui.horizontal(|ui| {
            self.number_ui(ui, row, on);
            let left = (ui.available_width() - TAIL[1] - GAP).max(80.0);
            cell(ui, left, |ui| self.scene_ui(ui, row, left));
            cell(ui, TAIL[1], |ui| self.order_ui(ui, row));
        });
        self.text_ui(ui, row);
        self.voice_ui(ui, row);
        ui.horizontal_top(|ui| {
            cell(ui, half, |ui| {
                ui.label(self.small("panel.guide.col.clip"));
                self.clip_ui(ui, row, half);
            });
            cell(ui, half, |ui| {
                ui.label(self.small("panel.guide.col.mark"));
                self.mark_ui(ui, row, half);
            });
        });
        ui.horizontal_top(|ui| {
            let tail = (ui.available_width() - COLS[2] - GAP).clamp(110.0, TAIL[0]);
            cell(ui, COLS[2], |ui| self.view_ui(ui, row));
            cell(ui, tail, |ui| self.leave_ui(ui, row));
        });
    }

    // ---------- 各欄 ----------

    fn number_ui(&mut self, ui: &mut Ui, row: &Row, on: bool) {
        let number = Button::selectable(on, RichText::new((row.index + 1).to_string()).strong()).min_size(vec2(TOUCH, TOUCH));
        let r = ui.add_enabled(self.blocked.is_none(), number);
        let r = r.on_hover_text(self.i18n.t("panel.guide.show_tip")).on_disabled_hover_text(self.blocked.map_or("", |why| self.i18n.t(why)));
        if r.clicked() {
            self.exits.push(GuideExit::Show(row.step.id.clone()));
        }
    }

    /// 下拉選單；選了不一樣的才回傳。`None` 是「沒有」。
    pub(super) fn choose<T: Clone + PartialEq>(&self, ui: &mut Ui, salt: &str, width: f32, now: Pick<T>) -> Option<Option<T>> {
        let shown = match (&now.value, now.lost) {
            (_, true) => RichText::new(self.i18n.t("panel.guide.lost")).color(LIGHT_CAD.err_red),
            (None, _) => RichText::new(now.none.unwrap_or_default()).color(LIGHT_CAD.muted),
            _ => RichText::new(now.name),
        };
        let mut pick = None;
        ComboBox::from_id_salt(salt).width(width).truncate().selected_text(shown).show_ui(ui, |ui| {
            if let Some(none) = now.none
                && ui.selectable_label(now.value.is_none(), none).clicked()
            {
                pick = Some(None);
            }
            for (i, (value, name)) in now.list.iter().enumerate() {
                let on = now.value.as_ref() == Some(value);
                if ui.push_id(i, |ui| ui.selectable_label(on, name.as_str())).inner.clicked() {
                    pick = Some(Some(value.clone()));
                }
            }
        });
        pick.filter(|p| *p != now.value)
    }

    fn scene_ui(&mut self, ui: &mut Ui, row: &Row, width: f32) {
        let scene = &row.step.scene;
        let name = self.scenes.iter().find(|s| s.0 == *scene).map(|s| s.1.clone()).unwrap_or_default();
        let now = Pick { value: Some(scene.clone()), name, lost: row.look.scene_lost, none: None, list: &self.scenes };
        let Some(Some(to)) = self.choose(ui, "scene", width, now) else { return };
        // 鏡頭、動畫與物件都是原來那個場景的；先用新場景的開場鏡頭
        let start = self.doc.scene_view(&to).and_then(|v| v.interact.camera.start_shot().cloned());
        let id = row.step.id.clone();
        self.change(&id, |s| {
            s.view = start.map(|v| geom::interact::CameraShot { id: s.id.clone(), name: String::new(), ..v });
            (s.scene, s.clip, s.mark) = (to, None, None);
            s.acts.clear();
        });
        self.exits.push(GuideExit::Show(id));
    }

    fn view_ui(&mut self, ui: &mut Ui, row: &Row) {
        let step = row.step;
        if let Some((_, secs)) = self.recording.as_ref().filter(|r| r.0 == step.id) {
            let label = self.i18n.t_args("panel.guide.stop", &[("time", &clock(*secs))]);
            let stop = Button::new(RichText::new(label).color(Color32::WHITE)).fill(RECORD).min_size(vec2(120.0, TOUCH));
            if ui.add(stop).clicked() {
                self.exits.push(GuideExit::StopRecord);
            }
            return;
        }
        let here = self.blocked.is_none() && step.scene == self.doc.scenes().active();
        ui.horizontal(|ui| {
            if self.button(ui, here, "panel.guide.use_view").on_hover_text(self.i18n.t("panel.guide.use_view_tip")).clicked() {
                self.exits.push(GuideExit::UseView(step.id.clone()));
            }
            let record = Button::new(RichText::new(self.i18n.t("panel.guide.record")).color(RECORD)).min_size(vec2(0.0, TOUCH));
            let why = self.i18n.t(self.blocked.unwrap_or("panel.guide.go_first"));
            let r = ui.add_enabled(here, record).on_disabled_hover_text(why);
            if r.on_hover_text(self.i18n.t("panel.guide.record_tip")).clicked() {
                self.exits.push(GuideExit::Record(step.id.clone()));
            }
        });
        let text = match step.view.as_ref().map(|v| v.path.as_ref()) {
            Some(Some(path)) => {
                let secs = self.i18n.t_args("panel.guide.recorded", &[("secs", &format!("{:.1}", path.secs()))]);
                RichText::new(secs).color(RECORD).size(12.0)
            }
            Some(None) => self.small("panel.guide.still"),
            None => self.small("panel.guide.no_view"),
        };
        ui.label(text);
    }

    fn clip_ui(&mut self, ui: &mut Ui, row: &Row, width: f32) {
        let clips = row.view.map(|v| v.anim_clips).unwrap_or_default();
        let list: Vec<_> = clips.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
        let name = list.iter().find(|c| Some(&c.0) == row.step.clip.as_ref()).map(|c| c.1.clone()).unwrap_or_default();
        let none = Some(self.i18n.t("panel.guide.no_clip"));
        let now = Pick { value: row.step.clip.clone(), name, lost: row.look.clip_lost, none, list: &list };
        if let Some(clip) = self.choose(ui, "clip", width, now) {
            self.change(&row.step.id, |s| s.clip = clip);
            if self.blocked.is_none() {
                self.exits.push(GuideExit::Show(row.step.id.clone()));
            }
        }
    }

    fn mark_ui(&mut self, ui: &mut Ui, row: &Row, width: f32) {
        let nodes = row.view.map(|v| v.nodes).unwrap_or_default();
        let list: Vec<_> = nodes.iter().map(|n| (AnimTarget::node(n.id()), n.name().to_owned())).collect();
        let named = |t: &AnimTarget| row.view.and_then(|v| v.object_name(t));
        let mark = &row.step.mark;
        let name = mark.as_ref().and_then(named).unwrap_or_default();
        let none = Some(self.i18n.t("panel.guide.no_mark"));
        let now = Pick { value: mark.clone(), name, lost: row.look.mark_lost, none, list: &list };
        let mut pick = self.choose(ui, "mark", width, now);
        // 在 3D 畫面選到的可以是群組或組裝裡的零件
        let here = row.step.scene == self.doc.scenes().active() && self.state.current.as_ref() == Some(&row.step.id);
        if let Some(target) = self.target.as_ref().filter(|t| here && mark.as_ref() != Some(*t))
            && let Some(name) = named(target)
        {
            let label = self.i18n.t_args("panel.guide.mark_this", &[("name", &name)]);
            let button = Button::new(RichText::new(label).size(12.0)).truncate().min_size(vec2(0.0, TOUCH));
            if ui.add(button).on_hover_text(self.i18n.t("panel.guide.mark_this_tip")).clicked() {
                pick = Some(Some(target.clone()));
            }
        }
        if let Some(mark) = pick {
            self.change(&row.step.id, |s| s.mark = mark);
        }
    }

    /// 怎麼到下一步，以及停幾秒；有選項時等人選，不用秒數。
    fn leave_ui(&mut self, ui: &mut Ui, row: &Row) {
        self.next_ui(ui, row, ui.available_width());
        if !matches!(row.step.next, Next::Choice(_)) {
            ui.horizontal(|ui| self.secs_ui(ui, row));
        }
    }

    fn secs_ui(&mut self, ui: &mut Ui, row: &Row) {
        let id = &row.step.id;
        let mut secs = self.state.secs.as_ref().filter(|s| s.0 == *id).map_or(row.look.secs, |s| s.1);
        let field = DragValue::new(&mut secs).range(STEP_SECS).speed(0.1).max_decimals(1).suffix(self.i18n.t("panel.guide.secs_unit"));
        let r = ui.add_sized(vec2(64.0, TOUCH), field).on_hover_text(self.i18n.t("panel.guide.secs_tip"));
        if r.changed() {
            self.state.secs = Some((id.clone(), secs));
        }
        if (r.drag_stopped() || r.lost_focus())
            && let Some((_, secs)) = self.state.secs.take_if(|s| s.0 == *id)
        {
            self.change(id, |s| s.secs = Some((secs * 10.0).round() / 10.0));
        }
        if row.step.secs.is_none() {
            ui.label(self.small("panel.guide.auto"));
        } else if ui.link(RichText::new(self.i18n.t("panel.guide.to_auto")).size(12.0)).clicked() {
            self.change(id, |s| s.secs = None);
        }
    }

    fn order_ui(&mut self, ui: &mut Ui, row: &Row) {
        let last = self.doc.guide.steps.len() - 1;
        let i = row.index;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (label, tip, on, to) in [("↑", "up", i > 0, i.wrapping_sub(1)), ("↓", "down", i < last, i + 1)] {
                let r = ui.add_enabled(on, Button::new(label).min_size(vec2(TOUCH, TOUCH)));
                if r.on_hover_text(self.i18n.t(&format!("panel.guide.{tip}"))).clicked() && to < self.draft.steps.len() {
                    self.draft.steps.swap(i, to);
                }
            }
            let r = ui.add(Button::new("✕").min_size(vec2(TOUCH, TOUCH)));
            if r.on_hover_text(self.i18n.t("panel.guide.delete")).clicked() {
                self.draft.steps.retain(|s| s.id != row.step.id);
            }
        });
    }
}

/// 一步的內容與現況。
pub(super) struct Row<'a> {
    pub(super) index: usize,
    pub(super) step: &'a GuideStep,
    pub(super) look: &'a StepLook,
    pub(super) view: Option<&'a SceneView<'a>>,
}

/// 下拉選單目前的值與選項。
pub(super) struct Pick<'a, T> {
    pub(super) value: Option<T>,
    pub(super) name: String,
    /// 選的東西已經被刪掉。
    pub(super) lost: bool,
    /// 「沒有」的說法；不能沒有時是 `None`。
    pub(super) none: Option<&'a str>,
    pub(super) list: &'a [(T, String)],
}
