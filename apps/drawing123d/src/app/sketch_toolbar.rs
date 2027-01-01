//! 草圖模式工具條與 SketchUiAction 分派：由 ui() 在視口覆蓋層之後呼叫。

use doc::{Doc, SceneNode};
use eframe::egui;
use geom::{LengthUnit, SketchEntity, SketchRegion, sketch_entities_sig};
use glam::{DVec3, Vec3};
use session::Command;
use crate::sketch_ctrl::{SketchSession, SketchUiAction, constraint_badges};
use crate::sketch_dim;
use super::state::{App};

impl App {
    /// 草圖工具條的動作分派：SketchUiAction 在這裡轉成 Command，
    /// 約束/尺寸的 Undo 粒度以一次動作為一筆。
    pub(crate) fn sketch_toolbar_block(
        &mut self,
        ctx: &egui::Context,
        vp_rect_for_prompt: Option<egui::Rect>,
    ) {
        let unit = self.unit();
        self.sketch_infer_setup(ctx.input(|i| i.modifiers.shift));
        if let Some(vp_rect) = vp_rect_for_prompt
            && let Some(ss) = &mut self.sketch_session
        {
            let (ent_cnt, reg_cnt, sel_ents, cons, all_ents) =
                sketch_toolbar_snapshot(&self.session.doc, &self.sketch_regions, ss);
            // v0.24：約束診斷（自由度、衝突）每幀更新快取，圖元著色與狀態列都讀它。
            ss.refresh_diag(&all_ents, &cons);
            let conflict_ids = ss.conflict_constraint_ids();
            sketch_constraint_badges(
                ctx, vp_rect, &self.camera, &self.session.doc, &self.i18n, ss,
                &all_ents, &cons, &conflict_ids, unit,
            );
            let ui_act = sketch_toolbar_areas(
                ctx, vp_rect, &self.camera, &self.session.doc, &self.i18n, ss,
                ent_cnt, reg_cnt, &sel_ents, &all_ents, &cons,
            );
            let sid = ss.sketch_id.clone();
            self.sketch_ui_action(ctx, ui_act, sid);
        }
    }

    /// 把介面模式、草圖平面與輔助線交給畫圖的推斷。
    fn sketch_infer_setup(&mut self, hold: bool) {
        let Some(ss) = &mut self.sketch_session else { return };
        let Some(world) = self.session.doc.world_of(&ss.sketch_id) else { return };
        let guides: Vec<_> = crate::measure_ctrl::construct_lines(&self.session.doc)
            .filter(|_| self.annotation_prefs.visible)
            .collect();
        ss.infer_setup(self.profile == crate::UiProfile::Architectural, hold, world, &guides);
    }

    /// 方向鍵鎖定座標軸；`None` 是平行／垂直輪流切換。
    pub(crate) fn sketch_lock(&mut self, axis: Option<u8>) {
        use crate::sketch_ctrl::infer::DirLock;
        let Some(ss) = &mut self.sketch_session else { return };
        let done = match axis {
            Some(a) => ss.toggle_lock(DirLock::Axis(a)),
            None => ss.cycle_lock(),
        };
        if !done {
            let key = if axis.is_some() { "err.sketch.lock_axis" } else { "err.sketch.lock_along" };
            self.set_err(self.tr(key).to_owned());
        }
    }

    fn sketch_ui_action(&mut self, ctx: &egui::Context, ui_act: SketchUiAction, sid: String) {
        match ui_act {
            SketchUiAction::AlignView
            | SketchUiAction::Finish
            | SketchUiAction::StartExtrude
            | SketchUiAction::StartRevolve
            | SketchUiAction::SmartScale
            | SketchUiAction::None => self.sketch_ui_action_view(ctx, ui_act, sid),
            SketchUiAction::AddConstraint(..)
            | SketchUiAction::AutoConstrain
            | SketchUiAction::RemoveConstraint(..)
            | SketchUiAction::UpdateDimension { .. }
            | SketchUiAction::SetConstraintEnabled { .. }
            | SketchUiAction::SetReference { .. }
            | SketchUiAction::AddConstraintReplacing { .. }
            | SketchUiAction::StretchEdge { .. } => {
                self.sketch_ui_action_constraint(ui_act, sid)
            }
        }
    }

    fn sketch_ui_action_view(
        &mut self,
        ctx: &egui::Context,
        ui_act: SketchUiAction,
        sid: String,
    ) {
        match ui_act {
            SketchUiAction::AlignView => {
                let sid = sid.clone();
                if let Some(w) = self.session.doc.world_of(&sid) {
                    let o = w.transform_point3(DVec3::ZERO).as_vec3();
                    let n = w
                        .transform_vector3(DVec3::Z)
                        .as_vec3()
                        .normalize_or(Vec3::Z);
                    self.camera
                        .animate_to_plane(o, n, 110.0, ctx.input(|i| i.time));
                }
            }
            SketchUiAction::Finish => {
                self.sketch_session = None;
                self.set_ok(self.tr("msg.sketch.done").to_owned());
            }
            SketchUiAction::StartExtrude => {
                let sid = sid.clone();
                self.session.selection = vec![sid];
                self.start_extrude_action();
            }
            SketchUiAction::StartRevolve => {
                let sid = sid.clone();
                self.session.selection = vec![sid];
                self.start_revolve_action();
            }
            SketchUiAction::SmartScale => {
                // 結束草圖編輯後對整張草圖開智慧縮放（寬／高尺寸線）。
                // 共用孔編輯場景也適用：縮放的是編輯中的定義草圖，
                // 之後按橫幅「完成編輯」存回、全部已挖洞一起重挖。
                let sid = sid.clone();
                self.sketch_session = None;
                self.session.selection = vec![sid];
                self.toggle_smart_scale();
            }
            SketchUiAction::None => {}
            _ => unreachable!("sketch_ui_action_view 只收檢視類動作"),
        }
    }

    fn sketch_ui_action_constraint(&mut self, ui_act: SketchUiAction, sid: String) {
        match ui_act {
            SketchUiAction::AddConstraint(c) => {
                let sid = sid.clone();
                self.exec(Command::AddConstraint {
                    sketch_id: sid,
                    constraint: c,
                });
            }
            SketchUiAction::AutoConstrain => self.exec(Command::AutoConstrain {
                sketch_id: sid,
                tolerance: geom::sketch_auto::DEFAULT_AUTO_TOLERANCE,
            }),
            SketchUiAction::RemoveConstraint(id) => {
                let sid = sid.clone();
                self.exec(Command::RemoveConstraint {
                    sketch_id: sid,
                    constraint_id: id,
                });
            }
            SketchUiAction::UpdateDimension {
                constraint_id,
                value,
            } => {
                let sid = sid.clone();
                self.exec(Command::UpdateDimension {
                    sketch_id: sid,
                    constraint_id,
                    value,
                });
            }
            SketchUiAction::SetConstraintEnabled {
                constraint_id,
                enabled,
            } => {
                let sid = sid.clone();
                self.exec(Command::SetConstraintEnabled {
                    sketch_id: sid,
                    constraint_id,
                    enabled,
                });
            }
            SketchUiAction::SetReference {
                constraint_id,
                reference,
            } => {
                let sid = sid.clone();
                self.exec(Command::SetConstraintReference {
                    sketch_id: sid,
                    constraint_id,
                    reference,
                });
            }
            SketchUiAction::AddConstraintReplacing {
                constraint,
                disable,
            } => {
                let sid = sid.clone();
                self.exec(Command::AddConstraintReplacing {
                    sketch_id: sid,
                    constraint,
                    disable,
                });
            }
            SketchUiAction::StretchEdge { entity_id, length } => {
                let sid = sid.clone();
                self.exec(Command::StretchSketchEdge {
                    sketch_id: sid,
                    entity_id,
                    length,
                    moving: geom::EndPoint::End,
                });
            }
            _ => unreachable!("sketch_ui_action_constraint 只收約束類動作"),
        }
    }
}

// 快照/符號/浮動區用 free fn 而非 method：ss 是 &mut 欄位借用，
// camera/doc/i18n 分開傳入，避免與 &mut self 衝突。
fn sketch_toolbar_snapshot(
    doc: &Doc,
    sketch_regions: &std::collections::HashMap<String, Vec<SketchRegion>>,
    ss: &SketchSession,
) -> (
    usize,
    usize,
    Vec<SketchEntity>,
    Vec<geom::sketch_constraints::SketchConstraint>,
    Vec<SketchEntity>,
) {
        match doc.find(&ss.sketch_id) {
            Some(SceneNode::Sketch(sk)) => {
                let sig = sketch_entities_sig(&sk.entities);
                let sel: Vec<geom::SketchEntity> = ss
                    .selected_entity_ids
                    .iter()
                    .filter_map(|id| {
                        sk.entities
                            .iter()
                            .find(|e| geom::sketch::entity_id(e) == id)
                    })
                    .cloned()
                    .collect();
                (
                    sk.entities.len(),
                    sketch_regions.get(&sig).map(Vec::len).unwrap_or(0),
                    sel,
                    sk.constraints.clone(),
                    sk.entities.clone(),
                )
            }
            _ => (0, 0, Vec::new(), Vec::new(), Vec::new()),
    }
}

#[allow(clippy::too_many_arguments)]
fn sketch_constraint_badges(
    ctx: &egui::Context,
    vp_rect: egui::Rect,
    camera: &viewport::Camera,
    doc: &Doc,
    i18n: &i18n::I18n,
    ss: &mut SketchSession,
    all_ents: &[SketchEntity],
    cons: &[geom::sketch_constraints::SketchConstraint],
    conflict_ids: &[String],
    unit: LengthUnit,
) {
        // v0.20.5：已有約束標在圖元旁的小符號（IronCAD 式），點符號開
        // 工具列裡的小窗（停用／啟用／刪除／改尺寸）。符號錯開在錨點
        // 右上方，不擋端點拖曳；同錨點多個符號依 stack 橫向排開。
        // 按鈕至少 32×30，手機觸控點得到。
        if let Some(world) = doc.world_of(&ss.sketch_id) {
            for badge in constraint_badges(all_ents, cons, i18n, unit) {
                if !sketch_dim::badge_visible(
                    ss.symbol_mode,
                    &badge,
                    &ss.selected_entity_ids,
                    conflict_ids,
                    ss.constraint_popup.as_deref(),
                ) {
                    continue;
                }
                let in_conflict = conflict_ids.contains(&badge.constraint_id);
                let wp = world
                    .transform_point3(DVec3::new(badge.local[0], badge.local[1], 0.0))
                    .as_vec3();
                let Some(screen) =
                    camera
                        .world_to_screen(wp, vp_rect.width(), vp_rect.height())
                else {
                    continue;
                };
                let pos = vp_rect.min
                    + egui::vec2(
                        screen[0] + 10.0 + badge.stack as f32 * 36.0,
                        screen[1] - 38.0,
                    );
                let mut text = egui::RichText::new(&badge.text).size(14.0);
                let edge = if !badge.enabled {
                    text = text.strikethrough().weak();
                    egui::Color32::from_rgb(148, 163, 184)
                } else if in_conflict {
                    text = text.color(sketch_dim::COLOR_CONFLICT);
                    sketch_dim::COLOR_CONFLICT
                } else if badge.reference {
                    text = text.color(egui::Color32::from_rgb(100, 116, 139));
                    egui::Color32::from_rgb(148, 163, 184)
                } else {
                    text = text.color(egui::Color32::from_rgb(29, 78, 216));
                    egui::Color32::from_rgb(37, 99, 235)
                };
                let mut clicked = false;
                egui::Area::new(egui::Id::unique((
                    "constraint_badge",
                    &badge.constraint_id,
                    badge.stack,
                    badge.local[0].to_bits(),
                    badge.local[1].to_bits(),
                )))
                .fixed_pos(pos)
                .constrain_to(vp_rect)
                .show(&ctx, |ui| {
                    let btn = egui::Button::new(text)
                        .min_size(egui::vec2(32.0, 30.0))
                        .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 225))
                        .stroke(egui::Stroke::new(1.0, edge));
                    clicked = ui.add(btn).on_hover_text(&badge.summary).clicked();
                });
                if clicked {
                    ss.constraint_popup = Some(badge.constraint_id.clone());
                }
            }
        }
}

#[allow(clippy::too_many_arguments)]
fn sketch_toolbar_areas(
    ctx: &egui::Context,
    vp_rect: egui::Rect,
    camera: &viewport::Camera,
    doc: &Doc,
    i18n: &i18n::I18n,
    ss: &mut SketchSession,
    ent_cnt: usize,
    reg_cnt: usize,
    sel_ents: &[SketchEntity],
    all_ents: &[SketchEntity],
    cons: &[geom::sketch_constraints::SketchConstraint],
) -> SketchUiAction {
        let mut ui_act = SketchUiAction::None;
        // v0.24 智慧尺寸：等輸入的尺寸在圖上開輸入框（含過度約束三選一）。
        if let Some(anchor) = ss.pending_dim.as_ref().map(|pd| pd.anchor)
            && let Some(world) = doc.world_of(&ss.sketch_id)
        {
            let wp = world
                .transform_point3(DVec3::new(anchor[0], anchor[1], 0.0))
                .as_vec3();
            if let Some(screen) =
                camera
                    .world_to_screen(wp, vp_rect.width(), vp_rect.height())
            {
                egui::Area::new(egui::Id::unique("sketch_pending_dim"))
                    .fixed_pos(vp_rect.min + egui::vec2(screen[0] + 12.0, screen[1] + 8.0))
                    .constrain_to(vp_rect)
                    .order(egui::Order::Foreground)
                    .show(&ctx, |ui| {
                        ui_act = ss.pending_dim_ui(ui, all_ents, cons, i18n);
                    });
            }
        }
        egui::Area::new(egui::Id::unique("sketch_floating_toolbar"))
            .fixed_pos(egui::pos2(vp_rect.left() + 12.0, vp_rect.top() + 10.0))
            .show(&ctx, |ui| {
                ui.set_max_width((vp_rect.width() - 160.0).max(260.0));
                let a = ss.toolbar_ui(ui, ent_cnt, reg_cnt, sel_ents, cons, i18n);
                if !matches!(a, SketchUiAction::None) {
                    ui_act = a;
                }
            });
    ui_act
}
