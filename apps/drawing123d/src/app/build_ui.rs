//! 建築元件：畫牆和樓板、在牆上放門窗、屬性面板的參數。
//!
//! 牆和樓板用草圖工具畫，軸向鎖定與數字輸入都照常；離開草圖時才換成牆或樓板。

use doc::{SceneNode, SketchNode};
use eframe::egui::{self, Button, ComboBox, Id, RichText, TextEdit, Ui, vec2};
use geom::build::{Build, Cut, Opening, OpeningKind, RailSide, Slab, Wall, WallAlign, WallSpec};
use geom::import2d::in_face;
use geom::sketch::outline::{chain_points, is_outline};
use geom::sketch::profile_chains;
use geom::{LengthUnit, units::parse_length};
use glam::{DMat4, DVec3, Vec3};
use session::Command;
use viewport::subpick::pick_scene_solid;
use viewport_egui::ThickLineSegment;

use super::interact_ui::Cursor;
use super::state::{App, SubSelection};
use crate::input::Armed;
use crate::sketch_ctrl::SketchTool;

/// 手機上也按得到的高度。
pub(super) const ROW: f32 = 28.0;
/// 一段一段列出長度的上限；圓弧切出來的牆太多段，不列。
const MAX_ROWS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawKind {
    Wall,
    Slab,
}

/// 正在畫的牆或樓板；還沒選好平面時沒有草圖。
#[derive(Clone, Debug)]
struct Drawing {
    kind: DrawKind,
    sketch: Option<String>,
}

pub(super) struct BuildState {
    /// 下一面牆的尺寸：上次改過的值。
    pub(super) spec: WallSpec,
    slab: f64,
    drawing: Option<Drawing>,
    /// 一層樓的高度，新樓梯用。
    pub(super) storey: f64,
    /// 新樓梯的扶手側別與高度。
    pub(super) rail: RailSide,
    pub(super) rail_h: f64,
    /// 游標下要放的東西的外框。
    pub(super) ghost: Vec<[Vec3; 2]>,
}

impl Default for BuildState {
    fn default() -> Self {
        Self {
            spec: WallSpec::default(),
            slab: 150.0,
            drawing: None,
            storey: 3000.0,
            rail: RailSide::Both,
            rail_h: 900.0,
            ghost: Vec::new(),
        }
    }
}

/// 離開欄位時才回傳新的值，打到一半不動文件。
pub(super) fn typed_field(ui: &mut Ui, id: Id, shown: String, parse: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    let typed = ui.data(|d| d.get_temp::<String>(id));
    let mut text = typed.unwrap_or(shown);
    let field = ui.add_sized([84.0, ROW], TextEdit::singleline(&mut text).id(id.with("field")));
    if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    parse(&text).filter(|_| field.lost_focus())
}

pub(super) fn length_field(ui: &mut Ui, id: Id, now: f64, unit: LengthUnit) -> Option<f64> {
    let shown = unit.format_mm(now);
    let parse = |s: &str| (s != shown).then(|| parse_length(s, unit)).flatten();
    typed_field(ui, id, shown.clone(), parse).filter(|v| (v - now).abs() > 1e-9)
}

pub(super) fn outline(at: DMat4, w: f64, h: f64) -> Vec<[Vec3; 2]> {
    let p = [(-w, 0.0), (w, 0.0), (w, h), (-w, h)].map(|(x, z)| at.transform_point3(DVec3::new(x / 2.0, 0.0, z)).as_vec3());
    (0..4).map(|i| [p[i], p[(i + 1) % 4]]).collect()
}

impl App {
    /// 選好線或區域就直接做；否則進入草圖，畫完再換成牆或樓板。
    pub(crate) fn start_build(&mut self, kind: DrawKind) {
        // 有分樓層時，牆先做成和這一層一樣高
        self.build.spec.h = self.storey_height().unwrap_or(self.build.spec.h);
        if let Some(s) = &self.sketch_session {
            let id = s.sketch_id.clone();
            self.sketch_session = None;
            self.build.drawing = Some(Drawing { kind, sketch: Some(id) });
            return;
        }
        if let Some(cmd) = self.build_from_selection(kind) {
            self.sub_sel = None;
            self.exec(cmd);
            return;
        }
        self.arm_or_start(Armed::SketchPlane(SketchTool::Polyline));
        self.build.drawing = Some(Drawing { kind, sketch: None });
    }

    fn sketch_node(&self, id: &str) -> Option<&SketchNode> {
        match self.doc().find(id) {
            Some(SceneNode::Sketch(sk)) => Some(sk),
            _ => None,
        }
    }

    /// 草圖每一塊封閉區域裡的一點；還沒算好回 `None`。畫在實體面上時只算自己圍出來的。
    fn region_points(&self, id: &str) -> Option<Vec<[f64; 2]>> {
        let sk = self.sketch_node(id)?;
        let regions = self.sketch_regions.get(&sk.region_sig())?;
        let own: Vec<_> = sk.entities.iter().filter(|e| !is_outline(e)).cloned().collect();
        let loops: Vec<_> = profile_chains(&own).iter().map(|c| chain_points(c)).collect();
        let mine = |p: [f64; 2]| loops.is_empty() || loops.iter().any(|l| in_face(std::slice::from_ref(l), p));
        Some(regions.iter().map(|r| r.point).filter(|p| mine(*p)).collect())
    }

    fn build_from_selection(&self, kind: DrawKind) -> Option<Command> {
        let walls = |id: &String, lines: &[String]| Command::BuildWalls { sketch_id: id.clone(), lines: lines.to_vec(), spec: self.build.spec, consume: false };
        let slabs = |id: &String, points| Command::BuildSlabs { sketch_id: id.clone(), points, t: self.build.slab, top: false, consume: false };
        match (kind, &self.sub_sel) {
            (DrawKind::Wall, Some(SubSelection::SketchLines { sketch_id, lines })) => return Some(walls(sketch_id, lines)),
            (DrawKind::Slab, Some(SubSelection::SketchRegion { sketch_id, point })) => return Some(slabs(sketch_id, vec![*point])),
            _ => {}
        }
        let [id] = self.selection().as_slice() else { return None };
        self.sketch_node(id).filter(|sk| !sk.entities.is_empty())?;
        match kind {
            DrawKind::Wall => Some(walls(id, &[])),
            DrawKind::Slab => self.region_points(id).map(|p| slabs(id, p)),
        }
    }

    /// 每一幀：選好平面後記下是哪張草圖，離開草圖後換成牆或樓板。
    pub(super) fn build_tick(&mut self) {
        let Some(Drawing { kind, sketch }) = self.build.drawing.take() else { return };
        let open = self.sketch_session.as_ref().map(|s| s.sketch_id.clone());
        match (sketch, open) {
            (None, Some(id)) => {
                let hint = if kind == DrawKind::Wall { "panel.build.draw_wall" } else { "panel.build.draw_slab" };
                self.set_ok(self.tr(hint).to_owned());
                self.build.drawing = Some(Drawing { kind, sketch: Some(id) });
            }
            // 還在選平面；換了別的工具就不畫了
            (None, None) if matches!(self.input.armed, Some(Armed::SketchPlane(_))) => {
                self.build.drawing = Some(Drawing { kind, sketch: None });
            }
            (Some(id), open) if open.as_ref() == Some(&id) => self.build.drawing = Some(Drawing { kind, sketch: Some(id) }),
            (Some(id), None) if self.feature_session.is_none() => self.finish_drawing(kind, id),
            _ => {}
        }
    }

    fn finish_drawing(&mut self, kind: DrawKind, id: String) {
        if self.sketch_node(&id).is_none_or(|sk| sk.entities.is_empty()) {
            return;
        }
        let (sketch_id, consume) = (id.clone(), true);
        let cmd = match kind {
            DrawKind::Wall => Command::BuildWalls { sketch_id, lines: Vec::new(), spec: self.build.spec, consume },
            DrawKind::Slab => match self.region_points(&id) {
                Some(points) => Command::BuildSlabs { sketch_id, points, t: self.build.slab, top: false, consume },
                // 區域在背景算，下一幀再看
                None => {
                    self.build.drawing = Some(Drawing { kind, sketch: Some(id) });
                    return;
                }
            },
        };
        self.exec(cmd);
    }

    /// 游標下的牆與門窗要放的位置。
    fn opening_under(&self, c: Cursor, kind: OpeningKind) -> Result<(String, Opening, DMat4), String> {
        let need = || self.tr("err.build.need_wall").to_owned();
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets()).ok_or_else(need)?;
        let Some(Build::Wall(wall)) = self.doc().live_build(&hit.solid_id) else { return Err(need()) };
        let world = self.doc().world_of(&hit.solid_id).ok_or_else(need)?;
        let mut o = Opening::new(kind, wall.t);
        o.spot = wall.drop_spot(world.inverse().transform_point3(hit.point.as_dvec3()), kind, o.w, o.h)?;
        let at = world * wall.place(&o.spot).ok_or_else(need)?;
        Ok((hit.solid_id, o, at))
    }

    /// 放建築元件的工具作用中時，更新游標下的外框。
    pub(super) fn build_hover(&mut self, c: Cursor) -> bool {
        match self.input.armed {
            Some(Armed::Opening(kind)) => {
                self.build.ghost = self.opening_under(c, kind).map(|(_, o, at)| outline(at, o.w, o.h)).unwrap_or_default();
            }
            Some(Armed::Stand(kind)) => self.stand_hover(c, kind),
            Some(Armed::Component(idx)) => self.component_hover(c, idx),
            _ => return false,
        }
        true
    }

    pub(super) fn opening_click(&mut self, c: Cursor, kind: OpeningKind) {
        match self.opening_under(c, kind) {
            Ok((wall, opening, _)) => self.exec(Command::AddOpening { wall, opening }),
            Err(e) => self.set_err(e),
        }
    }

    pub(super) fn build_ghost_overlays(&self, lines: &mut Vec<ThickLineSegment>) {
        if matches!(self.input.armed, Some(Armed::Opening(_) | Armed::Stand(_) | Armed::Component(_)))
            || self.components.dragging.is_some()
        {
            let line = |[a, b]: &[Vec3; 2]| ThickLineSegment { a: *a, b: *b, color: [0.1, 0.45, 0.95, 1.0], width_px: 3.0, depth_test: false };
            lines.extend(self.build.ghost.iter().map(line));
        }
    }

    /// 屬性面板：選取的牆、樓板或門窗的參數。
    pub(super) fn build_ui(&mut self, ui: &mut Ui) -> Option<Command> {
        let [id] = self.selection().as_slice() else { return None };
        let id = id.clone();
        if let Some(o) = self.doc().opening(&id).cloned() {
            return self.opening_fields_ui(ui, id, o);
        }
        let Some(build) = self.doc().live_build(&id).cloned() else {
            if matches!(self.doc().find(&id), Some(SceneNode::Solid(s)) if s.build.is_some()) {
                ui.separator();
                ui.label(RichText::new(self.tr("panel.build.reshaped")).weak().size(11.5));
            }
            return None;
        };
        let new = match build {
            Build::Wall(w) => Build::Wall(self.wall_fields_ui(ui, &id, w)?),
            Build::Slab(s) => Build::Slab(self.slab_fields_ui(ui, &id, s)?),
            Build::Stairs(s) => Build::Stairs(self.stairs_fields_ui(ui, &id, &s)?),
            Build::Roof(r) => Build::Roof(self.roof_fields_ui(ui, &id, &r)?),
        };
        Some(Command::SetBuild { id, build: Box::new(new) })
    }

    pub(super) fn title_ui(&self, ui: &mut Ui, key: &'static str) {
        ui.separator();
        ui.label(RichText::new(self.tr(key)).strong().size(13.0));
    }

    pub(super) fn row_name(&self, ui: &mut Ui, key: &'static str) {
        ui.add_sized([84.0, ROW], egui::Label::new(self.tr(key)));
    }

    /// 一排「名稱＋長度欄位」；有改才回傳新的值。
    pub(super) fn length_row(&self, ui: &mut Ui, id: &str, key: &'static str, now: f64) -> Option<f64> {
        let unit = self.unit();
        ui.horizontal(|ui| {
            self.row_name(ui, key);
            let v = length_field(ui, Id::new(("build", id, key)), now, unit);
            ui.weak(unit.code());
            v
        })
        .inner
    }

    fn wall_fields_ui(&mut self, ui: &mut Ui, id: &str, w: Wall) -> Option<Wall> {
        self.title_ui(ui, "panel.node.wall");
        let mut new = w.clone();
        if let Some(v) = self.length_row(ui, id, "panel.build.thickness", w.t) {
            new.t = v;
        }
        if let Some(v) = self.length_row(ui, id, "panel.build.height", w.h) {
            new.h = v;
        }
        let name = |a| match a {
            WallAlign::Center => "panel.build.align_center",
            WallAlign::Left => "panel.build.align_left",
            WallAlign::Right => "panel.build.align_right",
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            self.row_name(ui, "panel.build.align");
            ComboBox::from_id_salt("wall_align").selected_text(self.tr(name(w.align))).show_ui(ui, |ui| {
                for a in [WallAlign::Center, WallAlign::Left, WallAlign::Right] {
                    ui.selectable_value(&mut new.align, a, self.tr(name(a)));
                }
            });
        });
        let lengths = w.lengths();
        let mut failed = None;
        for (i, len) in lengths.iter().enumerate().filter(|_| lengths.len() <= MAX_ROWS) {
            ui.horizontal(|ui| {
                let label = self.tr_args("panel.build.segment", &[("n", &(i + 1).to_string())]);
                ui.add_sized([84.0, ROW], egui::Label::new(label));
                if let Some(v) = length_field(ui, Id::new(("wall_len", id, i)), *len, self.unit()) {
                    failed = new.set_length(i, v).err();
                }
                ui.weak(self.unit().code());
            });
        }
        self.add_openings_ui(ui, &w.cuts);
        if let Some(e) = failed {
            self.set_err(e);
            return None;
        }
        if new == w {
            return None;
        }
        self.build.spec = WallSpec { t: new.t, h: new.h, align: new.align };
        Some(new)
    }

    fn add_openings_ui(&mut self, ui: &mut Ui, cuts: &[Cut]) {
        ui.horizontal(|ui| {
            for (kind, key) in [(OpeningKind::Door, "panel.build.add_door"), (OpeningKind::Window, "panel.build.add_window")] {
                if ui.add(Button::new(self.tr(key)).min_size(vec2(0.0, ROW))).clicked() {
                    self.arm_or_start(Armed::Opening(kind));
                }
            }
            ui.weak(self.tr_args("panel.build.openings", &[("count", &cuts.len().to_string())]));
        });
    }

    fn slab_fields_ui(&mut self, ui: &mut Ui, id: &str, s: Slab) -> Option<Slab> {
        self.title_ui(ui, "panel.node.slab");
        let t = self.length_row(ui, id, "panel.build.thickness", s.t);
        let mut top = s.top;
        ui.checkbox(&mut top, self.tr("panel.build.below"));
        if !s.cuts.is_empty() {
            ui.weak(self.tr_args("panel.build.stair_openings", &[("count", &s.cuts.len().to_string())]));
        }
        if t.is_none() && top == s.top {
            return None;
        }
        let new = Slab { t: t.unwrap_or(s.t), top, ..s };
        self.build.slab = new.t;
        Some(new)
    }

    fn opening_fields_ui(&mut self, ui: &mut Ui, id: String, o: Opening) -> Option<Command> {
        self.title_ui(ui, if o.kind == OpeningKind::Door { "panel.node.door" } else { "panel.node.window" });
        let mut new = o.clone();
        let fields: [(&'static str, fn(&mut Opening) -> &mut f64); 4] = [
            ("panel.build.width", |o| &mut o.w),
            ("panel.build.height", |o| &mut o.h),
            ("panel.build.sill", |o| &mut o.spot.sill),
            ("panel.build.along", |o| &mut o.spot.along),
        ];
        let hung = o.host.is_some();
        for (key, field) in &fields[..if hung { 4 } else { 2 }] {
            let value = field(&mut new);
            if let Some(v) = self.length_row(ui, &id, *key, *value) {
                *value = v;
            }
        }
        if o.kind == OpeningKind::Door {
            ui.checkbox(&mut new.flip, self.tr("panel.build.flip"));
        }
        if hung {
            ui.checkbox(&mut new.turn, self.tr("panel.build.turn"));
        } else {
            ui.label(RichText::new(self.tr("panel.build.no_wall")).weak().size(11.5));
        }
        (new != o).then_some(Command::SetOpening { id, opening: new })
    }
}

#[cfg(test)]
#[path = "build_ui_tests.rs"]
mod tests;
