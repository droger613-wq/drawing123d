//! 「出入口」的 adapter：面板、拖動 3D 畫面上的入口與觸發區、場景連線圖。

use super::interact_record_ui::rig_subjects;
use super::interact_ui::Cursor;
use super::state::App;
use crate::interact::dot::Screen;
use crate::interact::places_mark::{self, Marks, PlaceDrag};
use crate::interact::places_panel::{PlacesCtx, PlacesExit};
use crate::interact::scene_map::SceneMap;
use doc::logic_object;
use eframe::egui;
use geom::anim::AnimTarget;
use geom::interact::{Entry, Places, Zone};
use session::Command;
use viewport_egui::{DragMods, PointMarker, SketchFillOverlay, ThickLineSegment};

/// 新觸發區至少這麼大（mm）。
const MIN_ZONE: f64 = 10.0;

fn round(v: f32) -> f64 {
    (f64::from(v) * 1e3).round() / 1e3
}

impl App {
    pub(crate) fn places_toggle(&mut self) {
        self.places.open = !self.places.open;
        self.places.drag = None;
        if self.places.open {
            // 幾個面板在同一個位置，只留一個
            self.interact.open = false;
            self.figures.open = false;
            self.shots_close();
            self.interact_take_over();
        }
    }

    pub(super) fn places_blocked(&self) -> Option<&'static str> {
        let playing = self.interact.play().is_some() || self.blocks.preparing();
        self.interact_blocked().or(playing.then_some("err.interact.playing"))
    }

    /// 3D 畫面上的標示現在能不能用。
    fn places_live(&self) -> bool {
        self.places.open && self.places_blocked().is_none() && !self.interact.busy()
    }

    // ---------- 面板 ----------

    pub(super) fn places_window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.places_map_ui(ctx, stage);
        if !self.places.open {
            return;
        }
        let scene = self.interact_scene();
        let model = self.blocks_model();
        let mut exits = Vec::new();
        PlacesCtx {
            blocked: self.places_blocked(),
            target: self.interact_target().filter(|t| scene.nodes.contains_key(t)).map(|t| logic_object(&t)),
            objects: rig_subjects(&scene),
            state: &mut self.places,
            doc: &self.session.doc,
            model: &model,
            i18n: &self.i18n,
            unit: self.session.doc.display_unit,
            exits: &mut exits,
        }
        .window_ui(ctx, stage);
        for exit in exits {
            self.places_exit(exit);
        }
    }

    fn places_exit(&mut self, exit: PlacesExit) {
        match exit {
            PlacesExit::Set(places) => self.places_set(places, None),
            PlacesExit::AddEntry => self.places_add_entry(),
            PlacesExit::AddZone => self.places_add_zone(),
            PlacesExit::Link { object, zone, to } => {
                match self.session.doc.logic_with_route(&object, zone.as_deref(), &to) {
                    Ok(logic) => self.places_set(self.session.doc.interact.places.clone(), Some(logic)),
                    Err(e) => self.set_err(e),
                }
            }
            PlacesExit::ToggleMap => self.places.map_open = !self.places.map_open,
            PlacesExit::ShowBlock(id) => {
                self.guide_close();
                self.blocks.open = true;
                self.blocks.show(id);
            }
        }
    }

    fn places_set(&mut self, places: Places, logic: Option<String>) {
        self.exec(Command::SetInteractPlaces { places, logic });
    }

    /// 沒有重複的「入口 N」或「觸發區 N」。
    fn places_name(&self, key: &str) -> String {
        let p = &self.session.doc.interact.places;
        let used: Vec<&str> = p.entries.iter().map(|e| e.name.as_str()).chain(p.zones.iter().map(|z| z.name.as_str())).collect();
        let named = |n: usize| self.tr_args(key, &[("n", &n.to_string())]);
        (1..).map(named).find(|name| !used.contains(&name.as_str())).unwrap_or_default()
    }

    /// 新的放在選取物件的腳下；沒選就在畫面中央的地面。回傳位置與外框大小。
    fn places_spot(&mut self) -> (Option<AnimTarget>, [f64; 3], [f64; 3]) {
        let scene = self.interact_scene();
        let target = self.interact_target().filter(|t| scene.nodes.contains_key(t));
        if let Some(t) = &target {
            let (lo, hi) = self.interact_bounds(&scene, t);
            let (mid, size) = ((lo + hi) * 0.5, hi - lo);
            return (target, [mid.x, mid.y, lo.z].map(round), size.to_array().map(round));
        }
        let c = &self.camera;
        let side = f64::from(10.0_f32.powf(((c.pos - c.target).length() * 0.2).max(1.0).log10().round()));
        (None, [c.target.x, c.target.y, 0.0].map(round), [side; 3])
    }

    fn places_add_entry(&mut self) {
        let (object, at, _) = self.places_spot();
        let entry = Entry { id: doc::new_id("en"), name: self.places_name("panel.interact_places.entry_n"), at, turn: 0.0, object };
        let mut places = self.session.doc.interact.places.clone();
        self.places.selected = Some(entry.id.clone());
        places.entries.push(entry);
        self.places_set(places, None);
    }

    /// 給解說的人物走過去的定點，放在畫面中央的地面；回傳編號，加不進去時是 `None`。
    pub(super) fn places_add_spot(&mut self) -> Option<String> {
        let at = [self.camera.target.x, self.camera.target.y, 0.0].map(round);
        let entry = Entry { id: doc::new_id("en"), name: self.places_name("panel.interact_places.spot_n"), at, turn: 0.0, object: None };
        let id = entry.id.clone();
        let mut places = self.session.doc.interact.places.clone();
        places.entries.push(entry);
        self.places_set(places, None);
        self.session.doc.interact.places.entry(&id).is_some().then_some(id)
    }

    fn places_add_zone(&mut self) {
        let (_, at, size) = self.places_spot();
        // 比選取的物件大一點，走進去才看得出來
        let size = size.map(|v| (v * 1.2).max(MIN_ZONE));
        let zone = Zone { id: doc::new_id("zone"), name: self.places_name("panel.interact_places.zone_n"), at, size, turn: 0.0 };
        let mut places = self.session.doc.interact.places.clone();
        self.places.selected = Some(zone.id.clone());
        places.zones.push(zone);
        self.places_set(places, None);
    }

    /// 連線圖；點場景就切過去。
    fn places_map_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.places.map_open {
            return;
        }
        if self.places.map.as_ref().is_none_or(|(rev, _)| *rev != self.doc_rev) {
            self.places.map = Some((self.doc_rev, SceneMap::new(&self.session.doc, &self.i18n)));
        }
        let Some((_, map)) = &self.places.map else { return };
        let mut open = true;
        let size = egui::vec2(620.0, 380.0).min(stage.size() - egui::vec2(24.0, 60.0));
        let shown = egui::Window::new(self.i18n.t("panel.scene_map.title"))
            .id(egui::Id::unique("scene_map_window"))
            .open(&mut open)
            .default_size(size)
            .default_pos(stage.center() - size * 0.5)
            .show(ctx, |ui| map.ui(ui, &self.i18n));
        self.places.map_open = open;
        let picked = shown.and_then(|w| w.inner).flatten();
        if let Some(id) = picked.filter(|id| id != self.session.doc.scenes().active()) {
            match self.scene_blocked() {
                Some(why) => self.set_err(self.tr(why).to_owned()),
                None => {
                    self.shots_end();
                    self.exec(Command::SwitchScene { id });
                }
            }
        }
    }

    // ---------- 3D 畫面 ----------

    fn places_hit(&self, c: Cursor) -> Option<String> {
        if !self.places_live() {
            return None;
        }
        places_mark::hit(&Screen { camera: &self.camera, w: c.w, h: c.h }, [c.x, c.y], &self.session.doc.interact.places)
    }

    pub(super) fn places_hover(&mut self, c: Cursor) -> bool {
        self.places.hover = self.places_hit(c);
        let on = self.places.hover.is_some();
        if on {
            self.hover_sub = None;
            self.hovered_top_id = None;
            self.face_snap_hover = None;
        }
        on
    }

    pub(super) fn places_click(&mut self, c: Cursor) -> bool {
        let Some(id) = self.places_hit(c) else { return false };
        self.places.selected = Some(id);
        true
    }

    pub(super) fn places_drag_start(&mut self, c: Cursor) -> bool {
        let Some(id) = self.places_hit(c) else { return false };
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        self.places.selected = Some(id.clone());
        self.places.drag = PlaceDrag::begin(id, &self.session.doc.interact.places, orig, dir);
        true
    }

    pub(super) fn places_drag_move(&mut self, c: Cursor, mods: DragMods) -> bool {
        let Some(drag) = &mut self.places.drag else { return false };
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let cfg = &self.snap.cfg;
        drag.update(orig, dir, if cfg.enabled && !mods.alt { cfg.grid_step_mm } else { 0.0 });
        true
    }

    /// 放開才寫進文件，一筆復原。
    pub(super) fn places_drag_end(&mut self) -> bool {
        let Some(drag) = self.places.drag.take() else { return false };
        let mut places = self.session.doc.interact.places.clone();
        drag.apply(&mut places);
        if places != self.session.doc.interact.places {
            self.places_set(places, None);
        }
        true
    }

    /// 面板開著時畫出入口與觸發區；試玩時不畫。
    pub(super) fn places_overlays(
        &self,
        h: f32,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        points: &mut Vec<PointMarker>,
    ) {
        if !self.places_live() {
            return;
        }
        let mut places = self.session.doc.interact.places.clone();
        if let Some(drag) = &self.places.drag {
            drag.apply(&mut places);
        }
        let hover = self.places.drag.as_ref().map(|d| d.id.as_str()).or(self.places.hover.as_deref());
        Marks { camera: &self.camera, h, selected: self.places.selected.as_deref(), hover, fills, lines, points }.draw(&places);
    }
}

#[cfg(test)]
#[path = "places_ui_tests.rs"]
mod tests;
