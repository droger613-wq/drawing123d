//! 樓梯和屋頂：點一下放好，再到屬性面板調整。

use doc::{mat_to_t, t_to_mat};
use eframe::egui::{ComboBox, Id, RichText, Ui};
use geom::Transform;
use geom::build::{Build, RailSide, Roof, RoofKind, StairShape, Stairs};
use glam::{DMat4, DQuat, DVec3, Vec3};
use session::Command;
use viewport::subpick::pick_scene_solid;

use super::build_ui::{ROW, typed_field};
use super::interact_ui::Cursor;
use super::state::App;
use crate::input::{Armed, InputCtx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StandKind {
    Stairs,
    Roof,
}

/// 沒點在牆上時，屋頂先做這個大小。
const ROOF_SIZE: (f64, f64) = (6000.0, 4000.0);

/// 從鏡頭往前看的方向，取最接近的四個正方向之一，回傳樓梯要轉的角度。
fn away_from(dir: Vec3) -> f64 {
    let quarter = std::f64::consts::FRAC_PI_2;
    if dir.truncate().length() < 1e-3 {
        return 0.0;
    }
    let angle = f64::from(dir.y).atan2(f64::from(dir.x)) - quarter;
    (angle / quarter).round() * quarter
}

fn shape_key(s: StairShape) -> &'static str {
    match s {
        StairShape::Straight => "panel.build.stair_straight",
        StairShape::Left => "panel.build.stair_left",
        StairShape::Right => "panel.build.stair_right",
        StairShape::BackLeft => "panel.build.stair_back_left",
        StairShape::BackRight => "panel.build.stair_back_right",
    }
}

fn rail_key(r: RailSide) -> &'static str {
    match r {
        RailSide::None => "panel.build.rail_none",
        RailSide::Left => "panel.build.rail_left",
        RailSide::Right => "panel.build.rail_right",
        RailSide::Both => "panel.build.rail_both",
    }
}

fn roof_key(k: RoofKind) -> &'static str {
    match k {
        RoofKind::Gable => "panel.build.roof_gable",
        RoofKind::Hip => "panel.build.roof_hip",
        RoofKind::Shed => "panel.build.roof_shed",
    }
}

impl App {
    /// 選好一面牆再按屋頂就直接蓋上去，其餘等使用者點位置。
    pub(crate) fn start_stand(&mut self, kind: StandKind) {
        if kind == StandKind::Roof
            && let [id] = self.selection().as_slice()
            && let Some((build, t)) = self.roof_over(id)
        {
            self.exec(Command::AddBuild { build: Box::new(build), t });
            return;
        }
        self.arm_or_start(Armed::Stand(kind));
    }

    fn roof_over(&self, id: &str) -> Option<(Build, Transform)> {
        let Some(Build::Wall(wall)) = self.doc().live_build(id) else { return None };
        let (mut roof, t) = Roof::over_wall(wall)?;
        roof.host = Some(id.to_owned());
        Some((Build::Roof(roof), mat_to_t(self.doc().world_of(id)? * t_to_mat(&t))))
    }

    /// 游標下要放的東西：點在朝上的面上就放在面上，否則放在地面。
    fn stand_under(&self, c: Cursor, kind: StandKind) -> Option<(Build, Transform)> {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets());
        if kind == StandKind::Roof
            && let Some(over) = hit.as_ref().and_then(|h| self.roof_over(&h.solid_id))
        {
            return Some(over);
        }
        let at = match hit.filter(|h| h.normal.z > 0.7) {
            Some(h) => h.point,
            None => InputCtx::ground_point(orig, dir, self.work_z())?,
        };
        let (build, turn) = match kind {
            StandKind::Stairs => {
                let s = Stairs {
                    rail: self.build.rail,
                    rail_h: self.build.rail_h,
                    ..Stairs::new(self.storey_height().unwrap_or(self.build.storey))
                };
                (Build::Stairs(s), away_from(dir))
            }
            StandKind::Roof => (Build::Roof(Roof::new(ROOF_SIZE.0, ROOF_SIZE.1)), 0.0),
        };
        let q = DQuat::from_rotation_z(turn).to_array();
        Some((build, Transform { p: at.as_dvec3().to_array(), q, s: [1.0; 3] }))
    }

    pub(super) fn stand_hover(&mut self, c: Cursor, kind: StandKind) {
        self.build.ghost = self.stand_under(c, kind).map(|(b, t)| ghost(&b, t_to_mat(&t))).unwrap_or_default();
    }

    pub(super) fn stand_click(&mut self, c: Cursor, kind: StandKind) {
        match self.stand_under(c, kind) {
            Some((build, t)) => {
                // 放一個就好，接著調整尺寸
                self.input.armed = None;
                self.exec(Command::AddBuild { build: Box::new(build), t });
            }
            None => self.set_err(self.tr("err.build.no_ground").to_owned()),
        }
    }

    /// 一排「名稱＋數字」；離開欄位才回傳新的值。
    fn number_row(&self, ui: &mut Ui, id: &str, key: &'static str, now: f64) -> Option<f64> {
        let shown = format!("{now:.1}").trim_end_matches('0').trim_end_matches('.').to_owned();
        let parse = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        ui.horizontal(|ui| {
            self.row_name(ui, key);
            typed_field(ui, Id::new(("build", id, key)), shown, parse)
        })
        .inner
        .filter(|v| (v - now).abs() > 1e-9)
    }

    pub(super) fn stairs_fields_ui(&mut self, ui: &mut Ui, id: &str, s: &Stairs) -> Option<Stairs> {
        self.title_ui(ui, "panel.node.stairs");
        let mut new = s.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            self.row_name(ui, "panel.build.shape");
            ComboBox::from_id_salt("stair_shape").selected_text(self.tr(shape_key(s.shape))).show_ui(ui, |ui| {
                use StairShape::{BackLeft, BackRight, Left, Right, Straight};
                for k in [Straight, Left, Right, BackLeft, BackRight] {
                    ui.selectable_value(&mut new.shape, k, self.tr(shape_key(k)));
                }
            });
        });
        if let Some(h) = self.length_row(ui, id, "panel.build.storey", s.h) {
            // 階數沒改過就跟著高度重算
            if s.steps == Stairs::steps_for(s.h) {
                new.steps = Stairs::steps_for(h);
            }
            new.h = h;
        }
        if let Some(n) = self.number_row(ui, id, "panel.build.steps", s.steps as f64) {
            new.steps = n.round().max(0.0) as usize;
        }
        new.w = self.length_row(ui, id, "panel.build.width", s.w).unwrap_or(new.w);
        new.going = self.length_row(ui, id, "panel.build.going", s.going).unwrap_or(new.going);
        new.t = self.length_row(ui, id, "panel.build.thickness", s.t).unwrap_or(new.t);
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            self.row_name(ui, "panel.build.rail");
            ComboBox::from_id_salt("stair_rail").selected_text(self.tr(rail_key(s.rail))).show_ui(ui, |ui| {
                for r in [RailSide::None, RailSide::Left, RailSide::Right, RailSide::Both] {
                    ui.selectable_value(&mut new.rail, r, self.tr(rail_key(r)));
                }
            });
        });
        if !new.rail.is_none() {
            new.rail_h = self.length_row(ui, id, "panel.build.rail_h", s.rail_h).unwrap_or(new.rail_h);
        }
        let unit = self.unit();
        let riser = format!("{} {}", unit.format_mm(s.riser()), unit.code());
        ui.label(RichText::new(self.tr_args("panel.build.riser", &[("size", &riser)])).weak().size(11.5));
        if new == *s {
            return None;
        }
        self.build.storey = new.h;
        self.build.rail = new.rail;
        self.build.rail_h = new.rail_h;
        Some(new)
    }

    pub(super) fn roof_fields_ui(&mut self, ui: &mut Ui, id: &str, r: &Roof) -> Option<Roof> {
        self.title_ui(ui, "panel.node.roof");
        let mut new = r.clone();
        if r.host.is_some() {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW;
                ui.label(RichText::new(self.tr("panel.build.roof_hosted")).weak().size(11.5));
                if ui.add(eframe::egui::Button::new(self.tr("panel.build.roof_unlink")).min_size(eframe::egui::vec2(0.0, ROW))).clicked() {
                    new.host = None;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            self.row_name(ui, "panel.build.shape");
            ComboBox::from_id_salt("roof_kind").selected_text(self.tr(roof_key(r.kind))).show_ui(ui, |ui| {
                for k in [RoofKind::Gable, RoofKind::Hip, RoofKind::Shed] {
                    ui.selectable_value(&mut new.kind, k, self.tr(roof_key(k)));
                }
            });
        });
        new.angle = self.number_row(ui, id, "panel.build.angle", r.angle).unwrap_or(new.angle);
        let rows: [(&'static str, fn(&mut Roof) -> &mut f64); 5] = [
            ("panel.build.over", |r| &mut r.over),
            ("panel.build.thickness", |r| &mut r.t),
            ("panel.build.width", |r| &mut r.w),
            ("panel.build.depth", |r| &mut r.d),
            ("panel.build.gable", |r| &mut r.gable),
        ];
        let count = if r.kind == RoofKind::Hip { 4 } else { 5 };
        for (key, field) in &rows[..count] {
            let value = field(&mut new);
            if let Some(v) = self.length_row(ui, id, *key, *value) {
                *value = v;
                if *key == "panel.build.width" || *key == "panel.build.depth" {
                    new.host = None;
                    new.outline.clear();
                }
            }
        }
        (new != *r).then_some(new)
    }
}

/// 要放的東西的底邊與頂邊外框。
fn ghost(b: &Build, at: DMat4) -> Vec<[Vec3; 2]> {
    let p = |x: f64, y: f64, z: f64| at.transform_point3(DVec3::new(x, y, z)).as_vec3();
    let (pts, top) = match b {
        Build::Stairs(s) => {
            let (min, max) = s.footprint();
            (vec![[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]], s.h)
        }
        Build::Roof(r) => (r.overhang_outline(), r.top()),
        _ => return Vec::new(),
    };
    let n = pts.len();
    let low: Vec<Vec3> = pts.iter().map(|&[x, y]| p(x, y, 0.0)).collect();
    let high: Vec<Vec3> = pts.iter().map(|&[x, y]| p(x, y, top)).collect();
    (0..n).flat_map(|i| [[low[i], low[(i + 1) % n]], [high[i], high[(i + 1) % n]], [low[i], high[i]]]).collect()
}

#[cfg(test)]
#[path = "build_stand_ui_tests.rs"]
mod tests;
