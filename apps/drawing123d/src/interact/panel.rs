//! 「節點」面板：增加與編輯節點、六個自由度、預覽時輸入數值。

use super::dot::AXIS_COLORS;
use super::{Draft, InteractCtx, InteractExit, target_name};
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::AnimTarget;
use geom::interact::{AXES, Dof, InteractNode, Preset, is_rotation};
use ui_kit::{LIGHT_CAD, num_field_value};

pub(super) const AXIS_KEYS: [&str; AXES] = [
    "panel.interact.move_x",
    "panel.interact.move_y",
    "panel.interact.move_z",
    "panel.interact.turn_x",
    "panel.interact.turn_y",
    "panel.interact.turn_z",
];
const PRESETS: [(Preset, &str, &str); 3] = [
    (Preset::Hinge, "panel.interact.hinge", "panel.interact.hinge_tip"),
    (Preset::Slider, "panel.interact.slider", "panel.interact.slider_tip"),
    (Preset::Planar, "panel.interact.planar", "panel.interact.planar_tip"),
];
/// 自由度數值的上限（mm 或度）。
pub(super) const LIMIT: f64 = 1.0e6;
const WIDTH: f32 = 330.0;

fn axis_color(axis: usize) -> Color32 {
    let c = AXIS_COLORS[axis % 3].map(|v| (v * 255.0) as u8);
    Color32::from_rgb(c[0], c[1], c[2])
}

/// 改成「有範圍」時的預設範圍，一定包含目前的值。
fn default_range(axis: usize, value: f64) -> Dof {
    let half = if is_rotation(axis) { 90.0 } else { 50.0 };
    Dof::Range { min: value - half, max: value + half }
}

impl InteractCtx<'_> {
    pub(super) fn tr(&self, key: &str) -> String {
        self.core.i18n.t(key).to_owned()
    }

    pub(super) fn hint(&self, ui: &mut Ui, key: &str) {
        ui.label(RichText::new(self.tr(key)).color(LIGHT_CAD.muted).size(12.0));
    }

    pub(crate) fn window_ui(&mut self, ctx: &egui::Context, at: egui::Pos2) {
        if !self.state.open {
            return;
        }
        let mut open = true;
        egui::Window::new(self.tr("panel.interact.title"))
            .id(egui::Id::unique("interact_window"))
            .open(&mut open)
            .default_pos(at)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                if self.state.draft.as_ref().is_some_and(|d| d.along.is_some()) {
                    self.track_ui(ui);
                } else if self.state.draft.is_some() {
                    self.draft_ui(ui);
                } else {
                    self.nodes_ui(ui);
                }
            });
        self.state.open = open;
    }

    // ---------- 節點清單與預覽 ----------

    fn nodes_ui(&mut self, ui: &mut Ui) {
        self.add_button(ui);
        ui.separator();
        self.node_list(ui);
        ui.separator();
        self.preview_ui(ui);
        let movable = self.core.doc.interact.nodes.iter().any(InteractNode::movable);
        let export = ui
            .add_enabled(movable, egui::Button::new(self.tr("panel.interact.export")))
            .on_hover_text(self.tr("panel.interact.export_tip"))
            .on_disabled_hover_text(self.tr("panel.interact.nothing_moves"));
        if export.clicked() {
            self.exits.push(InteractExit::ExportHtml);
        }
    }

    fn add_button(&mut self, ui: &mut Ui) {
        let existing = self.core.target.as_ref().is_some_and(|t| self.core.doc.interact.node_for(t).is_some());
        let label = self.tr(if existing { "panel.interact.edit_selected" } else { "panel.interact.add" });
        let reason = self.core.blocked.or(match self.core.target {
            None => Some("panel.interact.need_one"),
            Some(_) => None,
        });
        ui.horizontal(|ui| {
            let r = ui
                .add_enabled(reason.is_none(), egui::Button::new(label))
                .on_hover_text(self.tr("panel.interact.add_tip"));
            if r.clicked()
                && let Some(t) = self.core.target.clone()
            {
                self.exits.push(InteractExit::Begin(t));
            }
            let along = ui
                .add_enabled(reason.is_none(), egui::Button::new(self.tr("panel.interact.track")))
                .on_hover_text(self.tr("panel.interact.track_tip"));
            if along.clicked()
                && let Some(t) = self.core.target.clone()
            {
                self.exits.push(InteractExit::BeginTrack(t));
            }
            if let Some(t) = &self.core.target {
                ui.label(RichText::new(target_name(&self.core.scene, t)).strong());
            }
        });
        if let Some(key) = reason {
            self.hint(ui, key);
        }
    }

    fn node_list(&mut self, ui: &mut Ui) {
        let doc = self.core.doc;
        if doc.interact.is_empty() {
            self.hint(ui, "panel.interact.empty");
            return;
        }
        egui::ScrollArea::vertical().id_salt("interact_nodes").max_height(320.0).show(ui, |ui| {
            for node in &doc.interact.nodes {
                ui.push_id(&node.id, |ui| self.node_row(ui, node));
            }
        });
    }

    fn node_row(&mut self, ui: &mut Ui, node: &InteractNode) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(target_name(&self.core.scene, &node.target)).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(self.tr("panel.interact.delete")).clicked() {
                    self.exits.push(InteractExit::Delete(node.id.clone()));
                }
                let edit = ui.add_enabled(self.core.blocked.is_none(), egui::Button::new(self.tr("panel.interact.edit")));
                if edit.clicked() {
                    self.exits.push(InteractExit::Begin(node.target.clone()));
                }
            });
        });
        if let Some(a) = &node.attach {
            let name = target_name(&self.core.scene, a);
            let key = if node.track.is_some() { "panel.interact.along" } else { "panel.interact.attached_to" };
            let text = self.core.i18n.t_args(key, &[("name", &name)]);
            ui.label(RichText::new(text).color(LIGHT_CAD.muted).size(12.0));
        }
        if !node.movable() {
            self.hint(ui, "panel.interact.all_fixed");
        } else if self.state.editable_preview().is_some() {
            self.value_fields(ui, node);
        }
    }

    /// 預覽中開放的自由度：輸入數值就移到那個位置。
    fn value_fields(&mut self, ui: &mut Ui, node: &InteractNode) {
        // 面上的位置沒有好懂的數值，只能用拖的
        let on_track = node.track.as_ref().map(geom::interact::Track::path_length);
        if on_track == Some(None) {
            return;
        }
        let Some(preview) = &mut self.state.preview else { return };
        let mut value = preview.value(node);
        let mut changed = false;
        for axis in (0..AXES).filter(|a| node.dofs[*a].is_open()) {
            let (min, max) = match node.dofs[axis] {
                Dof::Range { min, max } => (min, max),
                _ => (-LIMIT, LIMIT),
            };
            ui.horizontal(|ui| {
                let key = if on_track.is_some() { "panel.interact.track_at" } else { AXIS_KEYS[axis] };
                ui.colored_label(axis_color(axis), self.core.i18n.t(key));
                if let Some(v) = axis_field(ui, self.core.unit, ("value", axis), axis, value[axis], min..=max) {
                    value[axis] = v;
                    changed = true;
                }
            });
        }
        if changed {
            preview.values.insert(node.id.clone(), value);
            self.exits.push(InteractExit::Refresh);
        }
    }

    fn preview_ui(&mut self, ui: &mut Ui) {
        let setup = &self.core.doc.interact;
        let Some(preview) = self.state.editable_preview() else {
            let reason = self.core.blocked.or(match setup.nodes.iter().any(InteractNode::movable) {
                true => None,
                false => Some("panel.interact.nothing_moves"),
            });
            let r = ui
                .add_enabled(reason.is_none(), egui::Button::new(self.tr("panel.interact.preview")))
                .on_hover_text(self.tr("panel.interact.preview_tip"));
            if r.clicked() {
                self.exits.push(InteractExit::StartPreview);
            }
            if let Some(key) = reason {
                self.hint(ui, key);
            }
            return;
        };
        let moved = preview.moved(setup);
        self.hint(ui, "panel.interact.preview_hint");
        ui.horizontal(|ui| {
            if ui.button(self.tr("panel.interact.preview_end")).clicked() {
                self.exits.push(InteractExit::EndPreview);
            }
            let home = ui.add_enabled(moved, egui::Button::new(self.tr("panel.interact.home")));
            if home.on_hover_text(self.tr("panel.interact.home_tip")).clicked() {
                self.exits.push(InteractExit::Home);
            }
            let apply = ui.add_enabled(moved, egui::Button::new(self.tr("panel.interact.apply")));
            if apply.on_hover_text(self.tr("panel.interact.apply_tip")).clicked() {
                self.exits.push(InteractExit::Apply);
            }
        });
    }

    // ---------- 放置與自由度 ----------

    fn draft_ui(&mut self, ui: &mut Ui) {
        let Some(draft) = &self.state.draft else { return };
        let name = target_name(&self.core.scene, &draft.node.target);
        ui.label(RichText::new(name).strong());
        self.hint(ui, "panel.interact.place_hint");
        ui.separator();
        self.presets_ui(ui);
        for axis in 0..AXES {
            self.dof_row(ui, axis);
        }
        self.hint(ui, "panel.interact.zero_hint");
        ui.separator();
        self.attach_ui(ui);
        ui.separator();
        self.finish_ui(ui, None);
    }

    /// 完成、取消、刪除；`blocked` 是還不能完成的原因。
    pub(super) fn finish_ui(&mut self, ui: &mut Ui, blocked: Option<&str>) {
        let Some(draft) = &self.state.draft else { return };
        let (is_new, id) = (draft.is_new, draft.node.id.clone());
        ui.horizontal(|ui| {
            let done = egui::Button::new(RichText::new(self.tr("panel.interact.done")).strong());
            let mut done = ui.add_enabled(blocked.is_none(), done);
            if let Some(key) = blocked {
                done = done.on_disabled_hover_text(self.tr(key));
            }
            if done.clicked() {
                self.exits.push(InteractExit::Commit);
            }
            if ui.button(self.tr("panel.interact.cancel")).clicked() {
                self.exits.push(InteractExit::Cancel);
            }
            if !is_new && ui.button(self.tr("panel.interact.delete")).clicked() {
                self.exits.push(InteractExit::Delete(id));
            }
        });
    }

    fn presets_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.hint(ui, "panel.interact.presets");
            for (preset, label, tip) in PRESETS {
                let r = ui.button(self.tr(label)).on_hover_text(self.tr(tip));
                if r.clicked()
                    && let Some(d) = &mut self.state.draft
                {
                    d.node.dofs = preset.dofs();
                }
            }
        });
    }

    /// 一個自由度：固定、有範圍、無限制三選一，有範圍時多最小與最大。
    pub(super) fn dof_row(&mut self, ui: &mut Ui, axis: usize) {
        let i18n = self.core.i18n;
        let unit = self.core.unit;
        let Some(Draft { node, .. }) = &mut self.state.draft else { return };
        let value = node.value[axis];
        let dof = &mut node.dofs[axis];
        ui.push_id(("dof", axis), |ui| {
            ui.horizontal(|ui| {
                let name = RichText::new(i18n.t(AXIS_KEYS[axis])).color(axis_color(axis));
                ui.add_sized([72.0, 20.0], egui::Label::new(name));
                if ui.selectable_label(*dof == Dof::Fixed, i18n.t("panel.interact.fixed")).clicked() {
                    *dof = Dof::Fixed;
                }
                let ranged = matches!(dof, Dof::Range { .. });
                if ui.selectable_label(ranged, i18n.t("panel.interact.range")).clicked() && !ranged {
                    *dof = default_range(axis, value);
                }
                if ui.selectable_label(*dof == Dof::Free, i18n.t("panel.interact.free")).clicked() {
                    *dof = Dof::Free;
                }
            });
            if let Dof::Range { min, max } = dof {
                ui.horizontal(|ui| {
                    ui.add_space(76.0);
                    // 範圍要包含物件目前的位置
                    ui.label(i18n.t("panel.interact.min"));
                    if let Some(v) = axis_field(ui, unit, "min", axis, *min, -LIMIT..=value) {
                        *min = v;
                    }
                    ui.label(i18n.t("panel.interact.max"));
                    if let Some(v) = axis_field(ui, unit, "max", axis, *max, value..=LIMIT) {
                        *max = v;
                    }
                });
            }
        });
    }

    fn attach_ui(&mut self, ui: &mut Ui) {
        let scene = self.core.scene.clone();
        let none = self.tr("panel.interact.attach_none");
        let (label, pick, tip) =
            (self.tr("panel.interact.attach"), self.tr("panel.interact.attach_pick"), self.tr("panel.interact.attach_tip"));
        let Some(Draft { node, pick_attach, .. }) = &mut self.state.draft else { return };
        let mut options: Vec<(String, &AnimTarget)> = scene
            .nodes
            .keys()
            .filter(|t| !scene.is_ancestor_or_self(&node.target, t))
            .map(|t| (target_name(&scene, t), t))
            .collect();
        options.sort_by(|a, b| (&a.0, a.1.leaf_id()).cmp(&(&b.0, b.1.leaf_id())));
        ui.horizontal(|ui| {
            ui.label(label).on_hover_text(&tip);
            let shown = node.attach.as_ref().map_or_else(|| none.clone(), |a| target_name(&scene, a));
            egui::ComboBox::from_id_salt("interact_attach").width(140.0).selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut node.attach, None, &none);
                for (name, t) in options {
                    ui.push_id(t, |ui| ui.selectable_value(&mut node.attach, Some(t.clone()), name));
                }
            });
            ui.toggle_value(pick_attach, pick).on_hover_text(tip);
        });
        if *pick_attach {
            self.hint(ui, "panel.interact.attach_pick_hint");
        }
    }
}

/// 一個自由度的數值欄：平移用目前單位，旋轉用度。回傳內部值（mm／度）。
pub(super) fn axis_field(
    ui: &mut Ui,
    unit: geom::LengthUnit,
    salt: impl std::hash::Hash + std::fmt::Debug,
    axis: usize,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
) -> Option<f64> {
    let (from, to) = range.clone().into_inner();
    let inside = |v: f64| v.max(from).min(to);
    if is_rotation(axis) {
        return num_field_value(ui, salt, value, range, 1, "°", 56.0).0.map(inside);
    }
    let shown = unit.from_mm(from)..=unit.from_mm(to);
    num_field_value(ui, salt, unit.from_mm(value), shown, unit.decimals(), unit.code(), 56.0)
        .0
        .map(|v| inside(unit.to_mm(v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ranges_contain_the_current_value() {
        for axis in 0..AXES {
            let mut n = InteractNode::new("n", AnimTarget::node("a"));
            n.value[axis] = 123.0;
            n.dofs[axis] = default_range(axis, 123.0);
            assert_eq!(n.validate(), Ok(()));
        }
    }
}
