//! 「出入口」面板：目前場景的入口、觸發區、點了會換場景的物件，以及換場景時留著的變數。

use super::WIDTH;
use super::camera_panel::NARROW;
use super::panel::axis_field;
use super::places_mark::PlaceDrag;
use super::scene_map::SceneMap;
use crate::blocks::Model;
use doc::{Doc, logic_object};
use eframe::egui::{self, Align2, Button, ComboBox, RichText, TextEdit, Ui, vec2};
use geom::anim::AnimTarget;
use geom::interact::{Entry, Places, Zone};
use geom::{LengthUnit, Vec3};
use i18n::I18n;
use ui_kit::LIGHT_CAD;

/// 手指按得到的高度。
const TOUCH: f32 = 32.0;
const MAX_MM: f64 = 1e6;
/// 旋轉用的自由度編號，數值欄才會顯示度。
const TURN: usize = 5;

#[derive(Default)]
pub(crate) struct PlacesState {
    pub(crate) open: bool,
    /// 展開中的入口或觸發區。
    pub(crate) selected: Option<String>,
    pub(crate) drag: Option<PlaceDrag>,
    pub(crate) hover: Option<String>,
    /// 改名中的編號與輸入內容。
    name: Option<(String, String)>,
    /// 還沒按「設定」的（哪一列, 物件, 目的地）。
    link: Option<(String, String, String)>,
    pub(crate) map_open: bool,
    pub(crate) map: Option<(u64, SceneMap)>,
}

impl PlacesState {
    /// 換了場景：放掉指向舊場景的東西。
    pub(crate) fn leave(&mut self) {
        *self = Self { open: self.open, map_open: self.map_open, ..Self::default() };
    }
}

pub(crate) enum PlacesExit {
    Set(Places),
    AddEntry,
    AddZone,
    /// 物件走進觸發區（或被點一下）就去那裡。
    Link { object: String, zone: Option<String>, to: String },
    ToggleMap,
    /// 打開程式，看這塊積木。
    ShowBlock(String),
}

pub(crate) struct PlacesCtx<'a> {
    pub(crate) state: &'a mut PlacesState,
    pub(crate) doc: &'a Doc,
    pub(crate) model: &'a Model,
    pub(crate) i18n: &'a I18n,
    pub(crate) unit: LengthUnit,
    /// 不能改的原因（翻譯 key）。
    pub(crate) blocked: Option<&'static str>,
    /// 可以選的物件。
    pub(crate) objects: Vec<(String, AnimTarget)>,
    /// 3D 畫面選取的物件，積木裡的寫法。
    pub(crate) target: Option<String>,
    pub(crate) exits: &'a mut Vec<PlacesExit>,
}

impl PlacesCtx<'_> {
    fn tr(&self, key: &str) -> String {
        self.i18n.t(key).to_owned()
    }

    fn hint(&self, ui: &mut Ui, key: &str) {
        ui.label(RichText::new(self.i18n.t(key)).color(LIGHT_CAD.muted).size(12.0));
    }

    fn button(&self, ui: &mut Ui, on: bool, key: &str) -> egui::Response {
        ui.add_enabled(on, Button::new(self.i18n.t(key)).min_size(vec2(0.0, TOUCH)))
    }

    fn change(&mut self, f: impl FnOnce(&mut Places)) {
        let mut places = self.doc.interact.places.clone();
        f(&mut places);
        self.exits.push(PlacesExit::Set(places));
    }

    fn change_entry(&mut self, id: &str, f: impl FnOnce(&mut Entry)) {
        self.change(|p| {
            if let Some(e) = p.entries.iter_mut().find(|e| e.id == id) {
                f(e);
            }
        });
    }

    fn change_zone(&mut self, id: &str, f: impl FnOnce(&mut Zone)) {
        self.change(|p| {
            if let Some(z) = p.zones.iter_mut().find(|z| z.id == id) {
                f(z);
            }
        });
    }

    pub(crate) fn window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let mut open = true;
        // 手機上放在下方，看得到上半部的畫面
        let phone = stage.width() < NARROW;
        let (pivot, at) = if phone {
            (Align2::LEFT_BOTTOM, stage.left_bottom() + vec2(8.0, -8.0))
        } else {
            (Align2::LEFT_TOP, stage.left_top() + vec2(14.0, 14.0))
        };
        let height = if phone { stage.height() * 0.45 } else { (stage.height() - 120.0).max(200.0) };
        egui::Window::new(self.tr("panel.interact_places.title"))
            .id(egui::Id::unique("interact_places_window"))
            .open(&mut open)
            .pivot(pivot)
            .default_pos(at)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(WIDTH.min(stage.width() - 40.0));
                egui::ScrollArea::vertical().id_salt("interact_places").max_height(height).show(ui, |ui| self.body_ui(ui));
            });
        self.state.open = open;
    }

    fn body_ui(&mut self, ui: &mut Ui) {
        let free = self.blocked.is_none();
        ui.horizontal_wrapped(|ui| {
            for (key, exit) in [
                ("panel.interact_places.add_entry", PlacesExit::AddEntry),
                ("panel.interact_places.add_zone", PlacesExit::AddZone),
            ] {
                if self.button(ui, free, key).on_hover_text(self.tr(&format!("{key}_tip"))).clicked() {
                    self.exits.push(exit);
                }
            }
            let map = Button::selectable(self.state.map_open, self.tr("panel.interact_places.map")).min_size(vec2(0.0, TOUCH));
            if ui.add(map).on_hover_text(self.tr("panel.interact_places.map_tip")).clicked() {
                self.exits.push(PlacesExit::ToggleMap);
            }
        });
        self.hint(ui, self.blocked.unwrap_or("panel.interact_places.hint"));
        let doc = self.doc;
        let places = &doc.interact.places;
        if !places.entries.is_empty() {
            ui.separator();
            ui.strong(self.tr("panel.interact_places.entries"));
        }
        for e in &places.entries {
            ui.push_id(&e.id, |ui| self.entry_ui(ui, e, free));
        }
        if !places.zones.is_empty() {
            ui.separator();
            ui.strong(self.tr("panel.interact_places.zones"));
        }
        for z in &places.zones {
            ui.push_id(&z.id, |ui| self.zone_ui(ui, z, free));
        }
        ui.separator();
        self.click_ui(ui, free);
        self.vars_ui(ui, free);
    }

    /// 清單上的一列；展開中回 `true`。
    fn row_ui(&mut self, ui: &mut Ui, id: &str, name: &str, free: bool) -> bool {
        let on = self.state.selected.as_deref() == Some(id);
        let row = Button::selectable(on, name).min_size(vec2(ui.available_width(), TOUCH));
        if ui.add_enabled(free, row).clicked() {
            self.state.selected = (!on).then(|| id.to_owned());
            self.state.name = None;
            self.state.link = None;
        }
        on && free
    }

    /// 名稱與刪除；回傳改好的名稱。
    fn name_ui(&mut self, ui: &mut Ui, id: &str, name: &str) -> Option<String> {
        let mut out = None;
        ui.horizontal(|ui| {
            let mut text = self.state.name.as_ref().filter(|n| n.0 == id).map_or_else(|| name.to_owned(), |n| n.1.clone());
            let label = ui.label(self.i18n.t("panel.interact_places.name")).id;
            let r = ui.add(TextEdit::singleline(&mut text).desired_width(150.0).min_size(vec2(0.0, TOUCH)));
            let r = r.labelled_by(label);
            if r.has_focus() {
                self.state.name = Some((id.to_owned(), text));
            } else if r.lost_focus() {
                self.state.name = None;
                let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                out = Some(text.trim().to_owned()).filter(|t| !cancelled && !t.is_empty() && t != name);
            }
            if self.button(ui, true, "panel.interact_places.delete").clicked() {
                self.change(|p| {
                    p.entries.retain(|e| e.id != id);
                    p.zones.retain(|z| z.id != id);
                });
            }
        });
        out
    }

    /// 三個長度，回傳改好的整組。
    fn lengths_ui(&self, ui: &mut Ui, key: &str, names: [&str; 3], value: Vec3, min: f64) -> Option<Vec3> {
        let mut out = None;
        ui.label(RichText::new(self.i18n.t(key)).size(12.0));
        ui.horizontal_wrapped(|ui| {
            for (k, name) in names.into_iter().enumerate() {
                ui.label(RichText::new(self.i18n.t(name)).color(LIGHT_CAD.muted).size(12.0));
                if let Some(v) = axis_field(ui, self.unit, (key, k), k, value[k], min..=MAX_MM) {
                    let mut next = value;
                    next[k] = v;
                    out = Some(next).filter(|n| *n != value);
                }
            }
        });
        out
    }

    fn turn_ui(&self, ui: &mut Ui, turn: f64) -> Option<f64> {
        let mut out = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.i18n.t("panel.interact_places.turn")).size(12.0));
            out = axis_field(ui, self.unit, "turn", TURN, turn, -360.0..=360.0).filter(|v| *v != turn);
        });
        out
    }

    fn entry_ui(&mut self, ui: &mut Ui, e: &Entry, free: bool) {
        if !self.row_ui(ui, &e.id, &e.name, free) {
            return;
        }
        if let Some(name) = self.name_ui(ui, &e.id, &e.name) {
            self.change_entry(&e.id, |e| e.name = name);
        }
        let none = self.tr("panel.interact_places.nobody");
        let shown = e.object.as_ref().and_then(|t| self.objects.iter().find(|o| o.1 == *t)).map_or(none.clone(), |o| o.0.clone());
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.label(self.i18n.t("panel.interact_places.who"));
            ComboBox::from_id_salt("entry_object").width(180.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(e.object.is_none(), none).clicked() {
                    pick = Some(None);
                }
                for (name, target) in &self.objects {
                    let on = e.object.as_ref() == Some(target);
                    if ui.push_id(target, |ui| ui.selectable_label(on, name.as_str())).inner.clicked() {
                        pick = Some(Some(target.clone()));
                    }
                }
            });
        });
        if let Some(object) = pick.filter(|p| *p != e.object) {
            self.change_entry(&e.id, |e| e.object = object);
        }
        if let Some(at) = self.lengths_ui(ui, "panel.interact_places.at", ["X", "Y", "Z"], e.at, -MAX_MM) {
            self.change_entry(&e.id, |e| e.at = at);
        }
        if let Some(turn) = self.turn_ui(ui, e.turn) {
            self.change_entry(&e.id, |e| e.turn = turn);
        }
    }

    fn zone_ui(&mut self, ui: &mut Ui, z: &Zone, free: bool) {
        if !self.row_ui(ui, &z.id, &z.name, free) {
            return;
        }
        if let Some(name) = self.name_ui(ui, &z.id, &z.name) {
            self.change_zone(&z.id, |z| z.name = name);
        }
        self.link_ui(ui, Some(&z.id));
        if let Some(at) = self.lengths_ui(ui, "panel.interact_places.at", ["X", "Y", "Z"], z.at, -MAX_MM) {
            self.change_zone(&z.id, |z| z.at = at);
        }
        let names = ["panel.interact_places.width", "panel.interact_places.depth", "panel.interact_places.height"];
        if let Some(size) = self.lengths_ui(ui, "panel.interact_places.size", names, z.size, 0.1) {
            self.change_zone(&z.id, |z| z.size = size);
        }
        if let Some(turn) = self.turn_ui(ui, z.turn) {
            self.change_zone(&z.id, |z| z.turn = turn);
        }
    }

    /// 點一下就換場景的物件。
    fn click_ui(&mut self, ui: &mut Ui, free: bool) {
        egui::CollapsingHeader::new(self.tr("panel.interact_places.click")).id_salt("places_click").show(ui, |ui| {
            ui.add_enabled_ui(free, |ui| self.link_ui(ui, None));
        });
    }

    /// 已經有的積木，以及「誰、去哪裡」。
    fn link_ui(&mut self, ui: &mut Ui, zone: Option<&str>) {
        let made = links(self.model, zone);
        for (block, object, to) in &made {
            let name = self.object_name(object);
            let text = format!("{name} → {}", self.place_name(to));
            if ui.add(Button::new(text).frame(false).wrap()).on_hover_text(self.tr("panel.interact_places.show_block")).clicked() {
                self.exits.push(PlacesExit::ShowBlock(block.clone()));
            }
        }
        let row = zone.unwrap_or_default();
        let (mut object, mut to) = match self.state.link.take() {
            Some((r, object, to)) if r == row => (object, to),
            _ => made.first().map_or_else(Default::default, |(_, object, to)| (object.clone(), to.clone())),
        };
        if object.is_empty() {
            object = self.target.clone().or_else(|| Some(logic_object(&self.objects.first()?.1))).unwrap_or_default();
        }
        let who = if zone.is_some() { "panel.interact_places.walker" } else { "panel.interact_places.clicked" };
        let objects: Vec<_> = self.objects.iter().map(|(name, t)| (logic_object(t), name.clone())).collect();
        self.pick_ui(ui, who, &objects, &mut object);
        self.pick_ui(ui, "panel.interact_places.to", self.model.look.entries(), &mut to);
        let ready = !object.is_empty() && !to.is_empty();
        if self.button(ui, ready, "panel.interact_places.link").on_hover_text(self.tr("panel.interact_places.link_tip")).clicked() {
            self.exits.push(PlacesExit::Link { object, zone: zone.map(str::to_owned), to });
        } else {
            self.state.link = Some((row.to_owned(), object, to));
        }
    }

    fn pick_ui(&self, ui: &mut Ui, key: &str, list: &[(String, String)], value: &mut String) {
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.label(self.i18n.t(key));
            let shown = list.iter().find(|o| o.0 == *value).map_or(self.i18n.t("panel.blocks.choose"), |o| o.1.as_str());
            ComboBox::from_id_salt(key).width(180.0).selected_text(shown).show_ui(ui, |ui| {
                for (id, name) in list {
                    if ui.push_id(id, |ui| ui.selectable_label(id == value, name.as_str())).inner.clicked() {
                        value.clone_from(id);
                    }
                }
            });
        });
    }

    fn object_name(&self, id: &str) -> String {
        let found = self.objects.iter().find(|(_, t)| logic_object(t) == id);
        found.map_or_else(|| self.tr("panel.interact_places.gone"), |o| o.0.clone())
    }

    fn place_name(&self, key: &str) -> String {
        let found = self.model.look.entries().iter().find(|e| e.0 == key);
        found.map_or_else(|| self.tr("panel.interact_places.gone"), |e| e.1.clone())
    }

    /// 哪些變數換場景時留著。
    fn vars_ui(&mut self, ui: &mut Ui, free: bool) {
        let model = self.model;
        if model.ws.variables.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(self.tr("panel.interact_places.vars")).id_salt("places_vars").show(ui, |ui| {
            self.hint(ui, "panel.interact_places.vars_hint");
            for v in &model.ws.variables {
                let mut kept = !self.doc.interact.places.own_vars.contains(&v.id);
                ui.spacing_mut().interact_size.y = TOUCH;
                if ui.add_enabled(free, egui::Checkbox::new(&mut kept, v.name.as_str())).changed() {
                    self.change(|p| {
                        if kept { p.own_vars.remove(&v.id) } else { p.own_vars.insert(v.id.clone()) };
                    });
                }
            }
        });
    }
}

/// 已經有的（換場景積木, 物件, 目的地）；`zone` 是空的時候找點擊的。
fn links(model: &Model, zone: Option<&str>) -> Vec<(String, String, String)> {
    let kind = if zone.is_some() { "d123_on_zone" } else { "d123_on_click" };
    let stacks = model.ws.stacks.iter().filter_map(|s| Some((s.first()?, s)));
    let mine = stacks.filter(|(head, _)| head.kind == kind && !head.disabled() && zone.is_none_or(|z| head.text("ZONE") == z));
    mine.flat_map(|(head, stack)| {
        let go = stack.iter().filter(|b| b.kind == "d123_go_scene" && !b.disabled());
        go.map(|b| (b.id.clone(), head.text("OBJ").to_owned(), b.text("ENTRY").to_owned()))
    })
    .collect()
}
