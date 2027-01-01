//! 內建現成元件庫面板（工業 CAD 浮動視窗／建築 CAD 右側托盤共用）：
//! 瀏覽門窗與家具、搜尋與分類篩選、調整家具方向，支援點一下預覽放置或直接拖進 3D 畫面。

use doc::t_to_mat;
use eframe::egui::{
    self, Button, Color32, Context, CornerRadius, Id, Order, Rect, RichText, ScrollArea, Sense,
    Stroke, TextEdit, Ui, pos2, vec2,
};
use geom::Transform;
use geom::build::{
    COMPONENTS, ComponentCategory, ComponentDef, ComponentKind, Opening, OpeningKind,
};
use glam::{DMat4, DQuat, DVec3, Vec3};
use session::Command;
use ui_kit::LIGHT_CAD;
use ui_kit::icons::{ACTIVE_FILL, ACTIVE_STROKE, HOVER_FILL};
use viewport::subpick::pick_scene_solid;

use super::build_ui::{ROW, outline};
use super::interact_ui::Cursor;
use super::state::App;
use crate::UiProfile;
use crate::input::{Armed, InputCtx};

const ANGLES: [i32; 4] = [0, 90, 180, 270];

#[derive(Default)]
pub(super) struct ComponentsUiState {
    pub(crate) open: bool,
    category: Option<ComponentCategory>,
    search: String,
    pub(super) turn_deg: i32,
    pub(super) dragging: Option<usize>,
}

fn category_color(cat: ComponentCategory) -> Color32 {
    match cat {
        ComponentCategory::Openings => Color32::from_rgb(0x4a, 0x89, 0xbd),
        ComponentCategory::Living => Color32::from_rgb(0x6f, 0x7f, 0x90),
        ComponentCategory::Dining => Color32::from_rgb(0xb5, 0x83, 0x5a),
        ComponentCategory::Bedroom => Color32::from_rgb(0x5f, 0x7d, 0x99),
        ComponentCategory::Kitchen => Color32::from_rgb(0x6e, 0x88, 0x78),
        ComponentCategory::Bath => Color32::from_rgb(0x56, 0x9c, 0xae),
    }
}

/// 家具的 12 條外框線與 `-Y` 正面朝向 V 形記號。
fn furniture_ghost(size: [f64; 3], at: DMat4) -> Vec<[Vec3; 2]> {
    let [hx, hy, h] = [size[0] / 2.0, size[1] / 2.0, size[2]];
    let p = |x: f64, y: f64, z: f64| at.transform_point3(DVec3::new(x, y, z)).as_vec3();
    let ring = |z: f64| [p(-hx, -hy, z), p(hx, -hy, z), p(hx, hy, z), p(-hx, hy, z)];
    let (low, high) = (ring(0.0), ring(h));
    let mut out: Vec<[Vec3; 2]> = (0..4)
        .flat_map(|i| [[low[i], low[(i + 1) % 4]], [high[i], high[(i + 1) % 4]], [low[i], high[i]]])
        .collect();
    let tip = p(0.0, -hy - (hy * 0.35).clamp(80.0, 240.0), 10.0);
    let wing = (hx * 0.25).clamp(50.0, 140.0);
    out.push([p(-wing, -hy, 10.0), tip]);
    out.push([p(wing, -hy, 10.0), tip]);
    out
}

fn format_dims(def: &ComponentDef, unit: geom::LengthUnit) -> String {
    let code = unit.code();
    let f = |v: f64| unit.format_mm(v);
    match def.kind {
        ComponentKind::Opening { w, h, .. } => format!("{} × {} {code}", f(w), f(h)),
        ComponentKind::Furniture { size: [w, d, h] } => {
            format!("{} × {} × {} {code}", f(w), f(d), f(h))
        }
    }
}

fn filtered_indices(
    app: &App,
    category: Option<ComponentCategory>,
    query: &str,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    COMPONENTS
        .iter()
        .enumerate()
        .filter(|(_, def)| {
            if !q.is_empty() {
                app.tr(def.name_key).to_lowercase().contains(&q)
                    || def.id.to_lowercase().contains(&q)
            } else {
                category.is_none_or(|c| c == def.category)
            }
        })
        .map(|(i, _)| i)
        .collect()
}

fn paint_badge(ui: &mut Ui, rect: Rect, def: &ComponentDef) {
    let bg = category_color(def.category).gamma_multiply(0.18);
    let fg = category_color(def.category);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), bg);
    p.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, fg.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    let c = rect.center();
    match def.kind {
        ComponentKind::Opening { kind: OpeningKind::Door, .. } => {
            let r = Rect::from_center_size(c, vec2(12.0, 18.0));
            p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.5, fg), egui::StrokeKind::Inside);
            p.circle_filled(pos2(r.right() - 3.5, c.y + 1.0), 1.5, fg);
        }
        ComponentKind::Opening { kind: OpeningKind::Window, .. } => {
            let r = Rect::from_center_size(c, vec2(18.0, 14.0));
            p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.5, fg), egui::StrokeKind::Inside);
            p.line_segment([pos2(c.x, r.top()), pos2(c.x, r.bottom())], Stroke::new(1.2, fg));
        }
        ComponentKind::Furniture { .. } => {
            let seat = Rect::from_center_size(c + vec2(0.0, 2.0), vec2(18.0, 9.0));
            p.rect_filled(seat, CornerRadius::same(2), fg);
            let back = Rect::from_center_size(c + vec2(0.0, -5.0), vec2(15.0, 5.0));
            p.rect_stroke(back, CornerRadius::same(1), Stroke::new(1.2, fg), egui::StrokeKind::Inside);
        }
    }
}

impl App {
    fn components_blocked_reason(&self) -> Option<String> {
        if self.anim_locks_modeling() {
            return Some(self.tr("tool.animation.blocked_tip").to_owned());
        }
        if self.part_editing().is_some() || self.shared_hole_editing().is_some() {
            return Some(self.tr("err.parts.edit_busy").to_owned());
        }
        None
    }

    fn opening_component_under(
        &self,
        c: Cursor,
        kind: OpeningKind,
        w: f64,
        h: f64,
        sill: f64,
    ) -> Result<(String, Opening, DMat4), String> {
        let need = || self.tr("err.build.need_wall").to_owned();
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets()).ok_or_else(need)?;
        let Some(geom::build::Build::Wall(wall)) = self.doc().live_build(&hit.solid_id) else {
            return Err(need());
        };
        let world = self.doc().world_of(&hit.solid_id).ok_or_else(need)?;
        let mut o = Opening::new(kind, wall.t);
        (o.w, o.h) = (w, h);
        o.spot = wall.drop_spot_sill(world.inverse().transform_point3(hit.point.as_dvec3()), sill, w, h)?;
        let at = world * wall.place(&o.spot).ok_or_else(need)?;
        Ok((hit.solid_id, o, at))
    }

    fn furniture_under(&self, c: Cursor, _size: [f64; 3]) -> Option<Transform> {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets());
        let at = match hit.filter(|h| h.normal.z > 0.7) {
            Some(h) => h.point,
            None => InputCtx::ground_point(orig, dir, self.work_z())?,
        };
        let q = DQuat::from_rotation_z((self.components.turn_deg as f64).to_radians()).to_array();
        Some(Transform { p: at.as_dvec3().to_array(), q, s: [1.0; 3] })
    }

    pub(super) fn component_hover(&mut self, c: Cursor, idx: usize) {
        let Some(def) = COMPONENTS.get(idx) else {
            self.build.ghost.clear();
            return;
        };
        self.build.ghost = match def.kind {
            ComponentKind::Opening { kind, w, h, sill } => self
                .opening_component_under(c, kind, w, h, sill)
                .map(|(_, o, at)| outline(at, o.w, o.h))
                .unwrap_or_default(),
            ComponentKind::Furniture { size } => self
                .furniture_under(c, size)
                .map(|t| furniture_ghost(size, t_to_mat(&t)))
                .unwrap_or_default(),
        };
    }

    pub(super) fn component_click(&mut self, c: Cursor, idx: usize) {
        let Some(def) = COMPONENTS.get(idx) else { return };
        if let Some(reason) = self.components_blocked_reason() {
            self.set_err(reason);
            return;
        }
        match def.kind {
            ComponentKind::Opening { kind, w, h, sill } => {
                match self.opening_component_under(c, kind, w, h, sill) {
                    Ok((wall, opening, _)) => self.exec(Command::AddOpening { wall, opening }),
                    Err(e) => self.set_err(e),
                }
            }
            ComponentKind::Furniture { size } => match self.furniture_under(c, size) {
                Some(t) => {
                    let name = Some(self.tr(def.name_key).to_owned());
                    self.exec(Command::AddComponent {
                        component: def.id.to_owned(),
                        t,
                        name,
                    });
                }
                None => self.set_err(self.tr("err.build.no_ground").to_owned()),
            },
        }
    }

    /// 拖曳元件卡片進 3D 畫面時：即時顯示預覽外框與標籤，放開就放置。
    pub(super) fn components_drag_tick(&mut self, ctx: &Context, stage: Rect) {
        let Some(idx) = self.components.dragging else { return };
        let Some(def) = COMPONENTS.get(idx) else {
            self.components.dragging = None;
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.components.dragging = None;
            self.build.ghost.clear();
            return;
        }
        let pos = ctx.input(|i| i.pointer.latest_pos());
        let released = ctx.input(|i| i.pointer.any_released());
        let inside = pos.is_some_and(|p| stage.contains(p));
        if let Some(p) = pos {
            let cur = Cursor {
                x: p.x - stage.left(),
                y: p.y - stage.top(),
                w: stage.width(),
                h: stage.height(),
            };
            if inside {
                self.component_hover(cur, idx);
            } else {
                self.build.ghost.clear();
            }
            let text = self.tr(def.name_key).to_owned();
            egui::Area::new(Id::unique("comp_drag_pill"))
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(p + vec2(14.0, 14.0))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(28, 36, 48, 230))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(RichText::new(text).color(Color32::WHITE).size(12.0));
                        });
                });
            if released {
                self.components.dragging = None;
                self.build.ghost.clear();
                if inside {
                    self.component_click(cur, idx);
                }
            }
        } else if released {
            self.components.dragging = None;
            self.build.ghost.clear();
        }
    }

    /// 工業 CAD 模式的浮動元件庫視窗；建築 CAD 模式放在右側托盤。
    pub(crate) fn components_window_ui(&mut self, ctx: &Context) {
        if self.profile != UiProfile::Industrial || !self.components.open {
            return;
        }
        let mut open = self.components.open;
        let title = self.tr("panel.comp.title").to_owned();
        egui::Window::new(title)
            .id(Id::unique("components_library_window"))
            .open(&mut open)
            .resizable(true)
            .default_size(vec2(300.0, 500.0))
            .size_range(vec2(260.0, 320.0)..=vec2(480.0, 760.0))
            .show(ctx, |ui| self.components_panel_ui(ui));
        self.components.open = open;
    }

    /// 元件庫主內容（建築 CAD 托盤與工業 CAD 浮動視窗共用）。
    pub(super) fn components_panel_ui(&mut self, ui: &mut Ui) {
        let blocked = self.components_blocked_reason();
        let enabled = blocked.is_none();
        ui.label(RichText::new(self.tr("panel.comp.hint")).weak().size(11.0));
        self.comp_active_bar_ui(ui);
        ui.add_space(4.0);
        let search_hint = self.tr("panel.comp.search").to_owned();
        ui.add_sized(
            [ui.available_width(), ROW],
            TextEdit::singleline(&mut self.components.search).hint_text(search_hint),
        );
        self.comp_categories_ui(ui);
        self.comp_angle_ui(ui, enabled, blocked.as_deref());
        ui.separator();
        self.comp_list_ui(ui, enabled, blocked.as_deref());
    }

    fn comp_active_bar_ui(&mut self, ui: &mut Ui) {
        let Some(Armed::Component(idx)) = self.input.armed else { return };
        let Some(def) = COMPONENTS.get(idx) else { return };
        let name = self.tr(def.name_key).to_owned();
        let msg = self.tr_args("panel.comp.placing", &[("name", &name)]);
        let cancel_lbl = self.tr("panel.comp.cancel").to_owned();
        egui::Frame::NONE
            .fill(ACTIVE_FILL)
            .corner_radius(CornerRadius::same(5))
            .stroke(Stroke::new(1.0, ACTIVE_STROKE))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(msg).size(11.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new(cancel_lbl).min_size(vec2(0.0, ROW))).clicked() {
                            self.input.armed = None;
                            self.build.ghost.clear();
                        }
                    });
                });
            });
    }

    fn comp_categories_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let all_lbl = self.tr("panel.comp.cat_all").to_owned();
            let all_on = self.components.category.is_none();
            if ui
                .add(Button::new(all_lbl).selected(all_on).min_size(vec2(0.0, ROW)))
                .clicked()
            {
                self.components.category = None;
            }
            for cat in ComponentCategory::ALL {
                let lbl = self.tr(cat.label_key()).to_owned();
                let on = self.components.category == Some(cat);
                if ui
                    .add(Button::new(lbl).selected(on).min_size(vec2(0.0, ROW)))
                    .clicked()
                {
                    self.components.category = Some(cat);
                }
            }
        });
    }

    fn comp_angle_ui(&mut self, ui: &mut Ui, enabled: bool, blocked: Option<&str>) {
        let armed_opening = matches!(
            self.input.armed,
            Some(Armed::Component(i))
                if COMPONENTS.get(i).is_some_and(|c| matches!(c.kind, ComponentKind::Opening { .. }))
        );
        let opening_only = self.components.category == Some(ComponentCategory::Openings)
            && self.components.search.trim().is_empty();
        let angle_on = enabled && !armed_opening && !opening_only;
        let tip = if !enabled {
            blocked.map(str::to_owned)
        } else if armed_opening || opening_only {
            Some(self.tr("panel.comp.angle_opening_hint").to_owned())
        } else {
            None
        };
        ui.horizontal(|ui| {
            let lbl = self.tr("panel.comp.angle").to_owned();
            ui.label(RichText::new(lbl).size(11.5).weak());
            let resp = ui
                .add_enabled_ui(angle_on, |ui| {
                    for deg in ANGLES {
                        let on = self.components.turn_deg == deg;
                        let r = ui.add(
                            Button::new(format!("{deg}°"))
                                .selected(on)
                                .min_size(vec2(44.0, ROW)),
                        );
                        if r.clicked() {
                            self.components.turn_deg = deg;
                        }
                    }
                })
                .response;
            if let Some(t) = tip {
                resp.on_hover_text(t);
            }
        });
    }

    fn comp_list_ui(&mut self, ui: &mut Ui, enabled: bool, blocked: Option<&str>) {
        let indices = filtered_indices(self, self.components.category, &self.components.search);
        let unit = self.unit();
        ScrollArea::vertical()
            .id_salt("components_list_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if indices.is_empty() {
                    ui.weak(self.tr("panel.comp.no_match"));
                    return;
                }
                for idx in indices {
                    self.comp_card_ui(ui, idx, unit, enabled, blocked);
                }
            });
    }

    fn comp_card_ui(
        &mut self,
        ui: &mut Ui,
        idx: usize,
        unit: geom::LengthUnit,
        enabled: bool,
        blocked: Option<&str>,
    ) {
        let def = &COMPONENTS[idx];
        let active = self.input.armed == Some(Armed::Component(idx));
        let name = self.tr(def.name_key).to_owned();
        let dims = format_dims(def, unit);
        let sub = match def.kind {
            ComponentKind::Opening { sill, .. } if sill > 0.0 => {
                let sill_txt = format!("{} {}", unit.format_mm(sill), unit.code());
                format!(
                    "{dims} · {} · {}",
                    self.tr("panel.comp.auto_cut"),
                    self.tr_args("panel.comp.sill_fmt", &[("size", &sill_txt)])
                )
            }
            ComponentKind::Opening { .. } => {
                format!("{dims} · {}", self.tr("panel.comp.auto_cut"))
            }
            ComponentKind::Furniture { .. } => dims,
        };
        let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, &name));
        let fill = if active {
            ACTIVE_FILL
        } else if enabled && resp.hovered() {
            HOVER_FILL
        } else {
            Color32::WHITE
        };
        let stroke = if active { ACTIVE_STROKE } else { LIGHT_CAD.panel_stroke };
        let p = ui.painter();
        p.rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let badge = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(30.0, 30.0));
        paint_badge(ui, badge, def);
        let alpha = if enabled { 1.0 } else { 0.45 };
        ui.painter().text(
            pos2(rect.left() + 44.0, rect.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            &name,
            egui::FontId::proportional(12.5),
            LIGHT_CAD.text.gamma_multiply(alpha),
        );
        ui.painter().text(
            pos2(rect.left() + 44.0, rect.top() + 30.0),
            egui::Align2::LEFT_CENTER,
            &sub,
            egui::FontId::proportional(10.5),
            LIGHT_CAD.muted.gamma_multiply(alpha),
        );
        if !enabled {
            if let Some(reason) = blocked {
                resp.on_hover_text(reason);
            }
            return;
        }
        let resp = resp.on_hover_text(self.tr("panel.comp.item_tip"));
        if resp.clicked() {
            if active {
                self.input.armed = None;
                self.build.ghost.clear();
            } else {
                self.arm_or_start(Armed::Component(idx));
            }
        } else if resp.dragged() && self.components.dragging.is_none() {
            let ctx = ui.ctx().clone();
            let (from, now, touch) =
                ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.any_touches()));
            let (Some(from), Some(now)) = (from, now) else { return };
            let moved = now - from;
            // 手機上下滑動捲動清單，橫向拉出才開始拖曳元件（同 blocks/palette.rs）
            if touch && moved.y.abs() > moved.x.abs() {
                ui.scroll_with_delta(vec2(0.0, resp.drag_delta().y));
                return;
            }
            if moved.length() > 6.0 {
                self.components.dragging = Some(idx);
            }
        }
    }
}

#[cfg(test)]
#[path = "components_ui_tests.rs"]
mod tests;
