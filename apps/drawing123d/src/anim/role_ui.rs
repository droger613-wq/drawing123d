//! 在畫面上點零件設定物理角色：上方選角色，再點零件；右側清單照常同步。
//! 只在模型位置（沒有預覽、沒有錄製）時接手點擊。

use super::AnimCtx;
use super::physics_ui::physics_targets;
use crate::anim_ctrl::AnimState;
use doc::Doc;
use eframe::egui::{self, Color32, RichText};
use geom::anim::AnimTarget;
use geom::physics::{BodyKind, BodySetup, PhysicsSetup};
use session::Command;
use std::collections::HashMap;

const KINDS: [(BodyKind, &str); 3] = [
    (BodyKind::Dynamic, "panel.anim.physics_dynamic"),
    (BodyKind::WakeOnHit, "panel.anim.physics_wake_on_hit"),
    (BodyKind::Fixed, "panel.anim.physics_fixed"),
];

/// 角色底色；固定的零件保留原色。
pub(crate) fn role_hex(kind: BodyKind) -> Option<&'static str> {
    match kind {
        BodyKind::Dynamic => Some("#f59e0b"),
        BodyKind::WakeOnHit => Some("#a855f7"),
        _ => None,
    }
}

fn color_of(kind: BodyKind) -> Color32 {
    match kind {
        BodyKind::Dynamic => Color32::from_rgb(0xF5, 0x9E, 0x0B),
        BodyKind::WakeOnHit => Color32::from_rgb(0xA8, 0x55, 0xF7),
        _ => Color32::from_rgb(0x64, 0x74, 0x8B),
    }
}

/// 設定一個零件的角色；新加入的零件套用目前的反彈係數。
pub(super) fn set_kind(setup: &mut PhysicsSetup, target: AnimTarget, kind: BodyKind, restitution: f64) {
    match setup.bodies.iter_mut().find(|b| b.target == target) {
        Some(b) => b.kind = kind,
        None => {
            let mut b = BodySetup::new(target, kind);
            b.restitution = restitution;
            setup.bodies.push(b);
        }
    }
}

impl AnimState {
    /// 選了角色且畫面是模型位置時，點擊用來設定角色。
    pub(crate) fn role_picking(&self) -> bool {
        self.mode && self.physics_brush.is_some() && self.rec.is_none() && !self.previewing
    }
}

/// 各零件目前的角色（key＝攤平實體 id）。
pub(crate) fn role_map(doc: &Doc) -> HashMap<String, BodyKind> {
    physics_targets(doc)
        .into_iter()
        .map(|(t, id, _)| (id, doc.physics.body(&t).map(|b| b.kind).unwrap_or_default()))
        .collect()
}

impl AnimCtx<'_> {
    /// 點到 `solid_id`：套用目前選的角色（單一復原步驟）。
    pub(crate) fn anim_role_pick(&mut self, solid_id: Option<&str>) {
        let Some(kind) = self.state.physics_brush else {
            return;
        };
        let target = solid_id.and_then(|id| {
            physics_targets(self.doc())
                .into_iter()
                .find(|(_, flat, _)| flat == id)
                .map(|(t, _, _)| t)
        });
        let Some(target) = target else {
            self.queue_set_err(self.tr("panel.anim.role_pick_miss").to_owned());
            return;
        };
        let mut setup = self.doc().physics.clone();
        if setup.body(&target).map(|b| b.kind).unwrap_or_default() == kind {
            return;
        }
        let restitution = self.physics_shown_restitution(&setup);
        if !matches!(kind, BodyKind::Dynamic | BodyKind::WakeOnHit)
            && self.state.physics_bounce_edit.as_ref() == Some(&target)
        {
            self.state.physics_bounce_edit = None;
            self.state.physics_bounce_ring_drag = None;
        }
        set_kind(&mut setup, target, kind, restitution);
        self.queue_exec(Command::SetPhysics { setup });
    }

    /// 舞台上方的角色選擇列與每個零件的角色標籤。
    pub(crate) fn anim_role_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.state.role_picking() {
            return;
        }
        self.role_labels(ctx, stage);
        egui::Area::new(egui::Id::new("anim_role_palette"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(stage.center_top() + egui::vec2(0.0, 10.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.tr("panel.anim.role_pick_step1")).strong());
                        for (kind, key) in KINDS {
                            let on = self.state.physics_brush == Some(kind);
                            let button = egui::Button::selectable(on, self.tr(key));
                            if ui.add(button).clicked() {
                                self.state.physics_brush = Some(kind);
                            }
                        }
                        ui.label(RichText::new(self.tr("panel.anim.role_pick_step2")).strong());
                        if ui.button(self.tr("panel.anim.role_pick_done")).clicked() {
                            self.state.physics_brush = None;
                        }
                    });
                });
            });
    }

    fn role_labels(&self, ctx: &egui::Context, stage: egui::Rect) {
        let roles = role_map(self.doc());
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::new("anim_role_labels"),
            ))
            .with_clip_rect(stage);
        for flat in self.doc().flatten(false) {
            let Some(kind) = roles.get(flat.id).copied() else {
                continue;
            };
            let Some(mesh) = self.core.meshes.get(&geom::geom_key(&flat.geom)) else {
                continue;
            };
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for p in mesh.positions.chunks_exact(3) {
                for i in 0..3 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
            }
            if min[0] > max[0] {
                continue;
            }
            let local = (glam::Vec3::from(min) + glam::Vec3::from(max)) * 0.5;
            let world = flat.world.as_mat4().transform_point3(local);
            let Some([x, y]) = self.core.camera.world_to_screen(world, stage.width(), stage.height())
            else {
                continue;
            };
            let at = stage.min + egui::vec2(x, y);
            let key = KINDS.iter().find(|(k, _)| *k == kind).map(|(_, key)| *key);
            let text = self.tr(key.unwrap_or("panel.anim.physics_kinematic")).to_owned();
            let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), Color32::WHITE);
            let rect = egui::Rect::from_center_size(at, galley.size() + egui::vec2(16.0, 6.0));
            painter.rect_filled(rect, rect.height() / 2.0, color_of(kind));
            painter.galley(at - galley.size() / 2.0, galley, Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use session::Command;
    use geom::{PrimKind, Transform};

    #[test]
    fn clicking_a_part_sets_the_chosen_role_in_one_undo_step() {
        let mut app = App::new();
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let id = app.doc().nodes[0].id().to_owned();
        app.anim_enter_mode();
        app.anim.physics_brush = Some(BodyKind::Dynamic);
        app.anim_role_pick(Some(&id));
        let kind = |app: &App| app.doc().physics.bodies.first().map(|b| b.kind);
        assert_eq!(kind(&app), Some(BodyKind::Dynamic));
        app.exec(Command::Undo);
        assert!(app.doc().physics.bodies.is_empty(), "一次點擊一個復原步驟");
        app.anim.previewing = true;
        assert!(!app.anim.role_picking(), "預覽中不接手點擊");
    }
}
