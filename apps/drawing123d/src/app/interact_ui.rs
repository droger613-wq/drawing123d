//! 「互動」節點的 adapter：面板、視口點選與拖拉、姿態套到顯示。
//!
//! 放置與預覽都只改 `InteractState`，寫文件一律經 `exec`，每次一筆復原。

use super::interact_contact_ui::{self, on_contact};
use super::interact_track_ui::draw_track;
use super::state::App;
use crate::anim_ctrl::PoseCache;
use crate::anim_export_ui::ExportFocus;
use crate::gizmo_ctrl::SHIFT_TURN_DEG;
use crate::interact::dot::{self, DotDrag, Handle, Screen};
use crate::interact::{Draft, InteractCore, InteractCtx, InteractExit, Preview, PreviewDrag};
use eframe::egui;
use geom::anim::eval::Poses;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::{Grab, InteractNode, Locals, Ray, Shifts, Values, drag_to, draggable_node, evaluate_shifted, node_base_with, node_frame, place};
use glam::{DMat4, Vec3};
use session::Command;
use std::rc::Rc;
use viewport::axis;
use viewport::facesnap::FaceSnapKind;
use viewport::gizmo::gizmo_scale;
use viewport::subpick::{edge_circle, pick_edge, pick_scene_solid, pick_sketch};
use viewport_egui::{DragMods, PointMarker, SketchFillOverlay, ThickLineSegment};

pub(super) const NODE_COLOR: [f32; 4] = [0.95, 0.45, 0.10, 1.0];

/// 視口上的游標：位置與畫面大小。
#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

/// 點到的零件。
pub(super) struct Picked {
    pub(super) leaf: AnimTarget,
    pub(super) top_id: String,
    point: Vec3,
}

impl App {
    // ---------- 開關 ----------

    pub(crate) fn interact_toggle(&mut self) {
        if self.interact.open {
            self.interact_stop();
            self.interact.open = false;
        } else {
            self.interact.open = true;
            self.places.open = false;
            self.figures.open = false;
        }
    }

    /// 結束放置與預覽，模型不變。
    pub(crate) fn interact_stop(&mut self) {
        self.interact_clear();
        self.travel_home();
    }

    /// 只收起放置與預覽；試玩走進別的場景時仍留在那裡。
    pub(super) fn interact_clear(&mut self) {
        self.interact.draft = None;
        self.interact.preview = None;
        self.anim.interact_pose = None;
    }

    /// 每幀一次：文件被別的操作改掉、動畫開始播放或視窗關掉時結束放置與預覽。
    pub(super) fn interact_tick(&mut self, ctx: &egui::Context) {
        self.play_prep_tick(ctx);
        self.travel_tick(ctx);
        if !self.interact.busy() {
            return;
        }
        let open = if self.interact.play().is_some() { self.blocks.open } else { self.interact.open };
        if self.interact.rev != self.doc_rev || !open || self.interact_blocked().is_some() {
            self.interact_stop();
        }
        if let Some(p) = &mut self.interact.preview
            && ctx.input(|i| i.multi_touch()).is_some()
        {
            // 第二根手指放下就是縮放，不再轉視角
            p.turn = None;
        }
        self.interact_contacts();
        self.play_tick(ctx);
    }

    /// Esc 逐層退出：拖動 → 點選承載物 → 放置或預覽。有處理就回 true。
    pub(super) fn interact_escape(&mut self, ctx: &egui::Context) -> bool {
        if !self.interact.busy() && self.blocks.travel.is_none()
            || self.anim_output.anim_export_dialog.is_some()
            || self.input.field_focused
            || ctx.egui_wants_keyboard_input()
            || !ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            return false;
        }
        match &mut self.interact.draft {
            Some(d) if d.pick_attach => d.pick_attach = false,
            _ => self.interact_stop(),
        }
        true
    }

    pub(super) fn interact_blocked(&self) -> Option<&'static str> {
        if self.session.part_editing().is_some() || self.session.shared_hole_editing().is_some() {
            Some("err.interact.part_editing")
        } else if self.anim.previewing || self.anim.rec.is_some() || self.anim_locks_modeling() {
            Some("err.interact.animating")
        } else if self.sketch_session.is_some() || self.feature_session.is_some() || self.arrange.is_some() {
            Some("err.interact.tool_busy")
        } else {
            None
        }
    }

    pub(super) fn interact_scene(&mut self) -> Rc<AnimScene> {
        match &self.interact.scene {
            Some((rev, scene)) if *rev == self.doc_rev => scene.clone(),
            _ => {
                let scene = Rc::new(self.session.doc.anim_scene_nodes());
                self.interact.scene = Some((self.doc_rev, scene.clone()));
                scene
            }
        }
    }

    /// 目前選取的單一物件；點到組裝裡的零件時是那個零件。
    pub(super) fn interact_target(&self) -> Option<AnimTarget> {
        if let Some((asm, inst)) = &self.assembly.selected_instance {
            return Some(AnimTarget::instance(asm, inst));
        }
        match self.session.selection.as_slice() {
            [id] => Some(AnimTarget::node(id)),
            _ => None,
        }
    }

    // ---------- 面板 ----------

    pub(super) fn interact_window_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if !self.interact.open {
            return;
        }
        let scene = self.interact_scene();
        let blocked = self.interact_blocked().or(self.interact.play().map(|_| "err.interact.playing"));
        let target = self.interact_target().filter(|t| scene.nodes.contains_key(t));
        let mut exits = Vec::new();
        InteractCtx {
            state: &mut self.interact,
            core: InteractCore {
                doc: &self.session.doc,
                i18n: &self.i18n,
                unit: self.session.doc.display_unit,
                scene,
                target,
                blocked,
            },
            exits: &mut exits,
        }
        .window_ui(ctx, stage.left_top() + egui::vec2(14.0, 14.0));
        for exit in exits {
            self.interact_exit(exit);
        }
    }

    fn interact_exit(&mut self, exit: InteractExit) {
        match exit {
            InteractExit::Begin(target) => self.interact_begin(target),
            InteractExit::BeginTrack(target) => self.interact_begin_track(target),
            InteractExit::Follow(on) => self.interact_set_follow(on),
            InteractExit::Commit => self.interact_commit(),
            InteractExit::Cancel | InteractExit::EndPreview => self.interact_stop(),
            InteractExit::Delete(id) => {
                self.interact.draft = None;
                self.exec(Command::DeleteInteractNode { id });
                self.interact_after_exec();
            }
            InteractExit::StartPreview => {
                self.interact_take_over();
                self.interact.preview = Some(Preview::default());
                self.interact_refresh();
            }
            InteractExit::Refresh => self.interact_refresh(),
            InteractExit::Home => {
                if let Some(p) = &mut self.interact.preview {
                    p.values.clear();
                }
                self.interact_refresh();
            }
            InteractExit::Apply => self.interact_apply(),
            InteractExit::ExportHtml => self.open_anim_export_for(true, None, ExportFocus::Interact),
        }
    }

    /// 開始放置或預覽前收起進行中的工具，左鍵才會交給互動。
    pub(super) fn interact_take_over(&mut self) {
        self.interact_stop();
        self.interact_seize();
    }

    /// 收起工具，左鍵交給互動。
    pub(super) fn interact_seize(&mut self) {
        self.interact.rev = self.doc_rev;
        self.blocks.picking = None;
        self.cancel_modes_for_recording();
        self.gizmo.cancel();
        self.gizmo.prompt = None;
        self.chrome.nav = None;
        self.sub_sel = None;
    }

    pub(super) fn interact_begin(&mut self, target: AnimTarget) {
        self.interact_take_over();
        let scene = self.interact_scene();
        let draft = match self.session.doc.interact.node_for(&target) {
            Some(n) if n.track.is_some() => return self.interact_begin_track(target),
            Some(n) => Draft { node: n.clone(), is_new: false, pick_attach: false, hover: None, drag: None, along: None },
            None => {
                let mut node = InteractNode::new(doc::new_id("node"), target);
                let frame = DMat4::from_translation(self.interact_center(&scene, &node.target).as_dvec3());
                place(&scene, &mut node, &frame.to_cols_array());
                Draft { node, is_new: true, pick_attach: false, hover: None, drag: None, along: None }
            }
        };
        self.interact.draft = Some(draft);
        self.interact_refresh();
    }

    /// 物件外框的中心，新節點先放在這裡。
    pub(super) fn interact_center(&self, scene: &AnimScene, target: &AnimTarget) -> Vec3 {
        let (lo, hi) = self.interact_bounds(scene, target);
        (lo + hi) * 0.5
    }

    /// 物件現在的外框（最小, 最大）；沒有形狀時是它的原點。
    pub(super) fn interact_bounds(&self, scene: &AnimScene, target: &AnimTarget) -> (Vec3, Vec3) {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let mut add = |p: Vec3| {
            lo = lo.min(p);
            hi = hi.max(p);
        };
        let mine = |top: &str, id: &str| {
            leaf_target(scene, top, id).is_some_and(|t| scene.is_ancestor_or_self(target, &t))
        };
        for t in self.collect_solid_pick_targets().iter().filter(|t| mine(t.top_id, t.solid_id)) {
            let b = &t.mesh.bbox;
            for i in 0..8 {
                let c = |k: usize| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] } as f32;
                add(t.model.transform_point3(Vec3::new(c(0), c(1), c(2))));
            }
        }
        for t in self.collect_sketch_pick_targets().iter().filter(|t| mine(t.top_id, t.sketch_id)) {
            for p in t.entities.iter().flat_map(|e| geom::sketch::sample_entity(e, 24)) {
                add(t.world.transform_point3(glam::DVec3::new(p[0], p[1], 0.0)).as_vec3());
            }
        }
        if lo.x <= hi.x {
            return (lo, hi);
        }
        let at = scene.rest_world(target).map_or(Vec3::ZERO, |m| DMat4::from_cols_array(&m).w_axis.truncate().as_vec3());
        (at, at)
    }

    fn interact_commit(&mut self) {
        let Some(node) = self.interact.draft.as_ref().map(|d| d.node.clone()) else { return };
        self.exec(Command::UpsertInteractNode { node });
        if self.status_is_err() {
            // 沒有寫進去：留在原地讓使用者修正
            return;
        }
        self.interact_stop();
    }

    fn interact_apply(&mut self) {
        let Some(values) = self.interact.preview.as_ref().map(|p| p.values.clone()) else { return };
        self.exec(Command::ApplyInteractPose { values });
        if !self.status_is_err()
            && let Some(p) = &mut self.interact.preview
        {
            p.values.clear();
        }
        self.interact_after_exec();
    }

    /// 自己送出的指令改了文件：預覽繼續，姿態照新的模型重算。
    fn interact_after_exec(&mut self) {
        if self.interact.play().is_some() {
            // 試玩用的是舊的節點，要重新開始
            self.interact_stop();
        }
        self.interact.rev = self.doc_rev;
        let doc = &self.session.doc;
        if let Some(p) = &mut self.interact.preview {
            p.values.retain(|id, _| doc.interact.node(id).is_some());
        }
        self.interact_refresh();
    }

    /// 重算顯示的姿態。放置時套空的姿態，讓爆炸圖先收起、物件在真實位置。
    pub(super) fn interact_refresh(&mut self) {
        let scene = self.interact_scene();
        let shifts = self.shots_shifts();
        self.anim.interact_pose = match (&self.interact.draft, &self.interact.preview) {
            (Some(_), _) => Some(PoseCache::fixed(scene, Poses::default())),
            (None, Some(p)) => {
                let mut poses = evaluate_shifted(&scene, &self.session.doc.interact, &p.values, &p.fixed, &shifts);
                if let Some(physics) = p.play.as_ref().and_then(|play| play.physics.as_ref()) {
                    physics.overlay(&scene, &mut poses);
                }
                let me = self.shots_me().cloned();
                let mut pose = PoseCache::fixed(scene, poses);
                if let Some(play) = &p.play {
                    pose.look = play.look.clone();
                    if let Some(me) = me {
                        let mine = pose.scene.nodes.keys().filter(|t| pose.scene.is_ancestor_or_self(&me, t));
                        Rc::make_mut(&mut pose.look).hidden.extend(mine.map(|t| t.leaf_id().to_owned()));
                    }
                }
                Some(pose)
            }
            (None, None) if shifts.is_empty() => None,
            // 鏡頭面板：物件被推著走
            (None, None) => {
                let poses = evaluate_shifted(&scene, &self.session.doc.interact, &Values::new(), &Locals::new(), &shifts);
                Some(PoseCache::fixed(scene, poses))
            }
        };
    }

    // ---------- 視口：點選、移入、拖拉 ----------

    /// 游標移動；互動接手時回 true。
    pub(super) fn interact_hover(&mut self, c: Cursor, alt: bool) -> bool {
        if !self.interact.busy() {
            return false;
        }
        self.hover_sub = None;
        self.hovered_top_id = None;
        self.face_snap_hover = None;
        if self.interact.draft.is_some() {
            let hit = self.interact_dot_hit(c);
            let free = hit.is_none();
            let Some(d) = &mut self.interact.draft else { return true };
            d.hover = hit;
            if d.along.is_some() {
                self.interact_hover_track(c);
            } else if d.pick_attach {
                self.hovered_top_id = self.interact_pick(c).map(|p| p.top_id);
            } else if free {
                // 先標出按下去會吸到的點
                self.interact_snap(c, alt);
            }
        } else if let Some(p) = self.interact_pick(c) {
            let scene = self.interact_scene();
            let reacts = match self.interact.play() {
                Some(_) => self.play_reacts(&p),
                None => draggable_node(&scene, &self.session.doc.interact, &p.leaf).is_some(),
            };
            if reacts {
                self.hovered_top_id = Some(p.top_id);
            }
        }
        true
    }

    /// 點一下：放置時把圓點移到點到的位置，或選承載的物件。
    pub(super) fn interact_click(&mut self, c: Cursor, alt: bool) -> bool {
        if !self.interact.busy() {
            return false;
        }
        if self.interact.play().is_some() {
            if let Some(p) = self.interact_pick(c) {
                self.play_click(&p);
            }
            return true;
        }
        let Some(draft) = &self.interact.draft else { return true };
        if draft.along.is_some() {
            self.interact_pick_track(c);
        } else if draft.pick_attach {
            self.interact_pick_attach(c);
        } else if self.interact_dot_hit(c).is_none() {
            self.interact_place_at(c, alt);
        }
        true
    }

    pub(super) fn interact_drag_start(&mut self, c: Cursor) -> bool {
        if !self.interact.busy() {
            return false;
        }
        if self.interact.draft.is_some() {
            let Some(handle) = self.interact_dot_hit(c) else { return true };
            let scene = self.interact_scene();
            let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
            if let Some(d) = &mut self.interact.draft {
                d.drag = d.frame(&scene).and_then(|f| DotDrag::begin(handle, f, orig, dir));
            }
        } else {
            self.interact_grab(c);
            if let Some(p) = self.interact.preview.as_mut().filter(|p| p.drag.is_none()) {
                p.turn = Some([c.x, c.y]);
            }
        }
        true
    }

    pub(super) fn interact_drag_move(&mut self, c: Cursor, mods: DragMods) -> bool {
        if !self.interact.busy() {
            return false;
        }
        if self.interact.draft.is_some() {
            self.interact_drag_dot(c, mods);
        } else {
            self.interact_drag_object(c);
        }
        true
    }

    pub(super) fn interact_drag_end(&mut self) -> bool {
        if !self.interact.busy() {
            return false;
        }
        if let Some(d) = &mut self.interact.draft {
            d.drag = None;
        }
        if let Some(p) = &mut self.interact.preview {
            p.drag = None;
            p.turn = None;
        }
        self.play_drag_end();
        self.face_snap_hover = None;
        true
    }

    // ---------- 放置圓點 ----------

    fn interact_dot_hit(&mut self, c: Cursor) -> Option<Handle> {
        let scene = self.interact_scene();
        let draft = self.interact.draft.as_ref().filter(|d| d.along.is_none())?;
        let frame = draft.frame(&scene)?;
        let scale = gizmo_scale(&self.camera, frame.w_axis.truncate().as_vec3(), c.h);
        dot::hit(&Screen { camera: &self.camera, w: c.w, h: c.h }, [c.x, c.y], &frame, scale)
    }

    fn interact_set_frame(&mut self, frame: &DMat4) {
        let scene = self.interact_scene();
        if let Some(d) = &mut self.interact.draft {
            place(&scene, &mut d.node, &frame.to_cols_array());
        }
    }

    fn interact_drag_dot(&mut self, c: Cursor, mods: DragMods) {
        let Some(mut drag) = self.interact.draft.as_ref().and_then(|d| d.drag.clone()) else { return };
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let cfg = &self.snap.cfg;
        let on = cfg.enabled && !mods.alt;
        let grid = if on { cfg.grid_step_mm } else { 0.0 };
        let turn = if on { cfg.angle_step_deg } else { 0.0 };
        let frame = if drag.handle == Handle::Center {
            let hit = self.interact_snap(c, mods.alt).point;
            if mods.shift {
                let screen = Screen { camera: &self.camera, w: c.w, h: c.h };
                drag.straight(&screen, [c.x, c.y], self.face_snap_hover.map(|p| p.point), grid)
            } else {
                let (_, forward) = self.camera.ray_from_screen(c.w * 0.5, c.h * 0.5, c.w, c.h);
                hit.or_else(|| drag.plane_point(orig, dir, forward)).map(|p| drag.moved_to(p))
            }
        } else {
            drag.update(orig, dir, Some((grid, if mods.shift { SHIFT_TURN_DEG } else { turn })))
        };
        if let Some(f) = frame {
            self.interact_set_frame(&f);
        }
        if let Some(d) = &mut self.interact.draft {
            d.drag = Some(drag);
        }
    }

    /// 把圓點放到點到的位置，Z 軸對齊圓孔、圓柱的軸線或平面的法向。
    fn interact_place_at(&mut self, c: Cursor, alt: bool) {
        let scene = self.interact_scene();
        let Some(frame) = self.interact.draft.as_ref().and_then(|d| d.frame(&scene)) else { return };
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let snap = self.interact_snap(c, alt);
        let on_axis = if alt { None } else { self.interact_axis_at(c) };
        // 點在圓孔邊上時照舊取圓心，除非吸到的是接觸處的特徵點或接觸線
        let hit = snap.contact.filter(|s| on_axis.is_none() || s.line || s.at.kind != FaceSnapKind::ContactEdge);
        if let Some(s) = hit {
            self.interact_set_frame(&on_contact(&frame, &s));
            return;
        }
        if let Some((p, z)) = on_axis {
            self.interact_set_frame(&dot::aligned(&frame, p, axis::upward(z)));
            return;
        }
        let normal = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets).filter(|h| h.planar).map(|h| h.normal)
        };
        let Some(p) = snap.point else { return };
        let next = match normal {
            Some(n) => dot::aligned(&frame, p, axis::upward(n)),
            None => dot::at(&frame, p),
        };
        self.interact_set_frame(&next);
    }

    /// 游標下的圓邊或圓柱面的軸線。
    fn interact_axis_at(&self, c: Cursor) -> Option<(Vec3, Vec3)> {
        let targets = self.collect_solid_pick_targets();
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let hit = pick_scene_solid(orig, dir, &targets);
        let mesh_of = |id: &str| targets.iter().find(|t| t.solid_id == id);
        let edge = pick_edge(&self.camera, c.w, c.h, c.x, c.y, &targets, 8.0).filter(|e| {
            // 被前面的面擋住的邊不算
            hit.as_ref().is_none_or(|h| (e.point - orig).dot(dir) <= h.distance + (0.02 * h.distance).max(0.5))
        });
        if let Some(e) = edge
            && let Some(t) = mesh_of(&e.solid_id)
            && let Some(circle) = edge_circle(t.mesh, e.edge_index, t.model)
        {
            return Some(circle);
        }
        let hit = hit.filter(|h| !h.planar)?;
        let t = mesh_of(&hit.solid_id)?;
        axis::round_face(t.mesh, hit.face_index, t.model)
    }

    fn interact_pick_attach(&mut self, c: Cursor) {
        let Some(p) = self.interact_pick(c) else { return };
        let scene = self.interact_scene();
        let Some(d) = &mut self.interact.draft else { return };
        // 點到自己（或自己裡面的零件）不能當承載物
        if scene.is_ancestor_or_self(&d.node.target, &p.leaf) {
            let msg = self.tr("err.interact.attach_self").to_owned();
            self.set_err(msg);
            return;
        }
        d.node.attach = Some(carrier_of(&scene, &d.node.target, p.leaf, &p.top_id));
        d.pick_attach = false;
    }

    // ---------- 預覽拖拉 ----------

    pub(super) fn interact_pick(&mut self, c: Cursor) -> Option<Picked> {
        let scene = self.interact_scene();
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let solids = self.collect_solid_pick_targets();
        let solid = pick_scene_solid(orig, dir, &solids);
        let sketches = self.collect_sketch_pick_targets();
        let sketch = pick_sketch(orig, dir, |p| self.camera.world_per_px(p, c.h), &sketches)
            .filter(|s| solid.as_ref().is_none_or(|h| s.distance <= h.distance));
        let (top_id, id, point) = match (sketch, solid) {
            (Some(s), _) => (s.top_id, s.sketch_id, s.world_point),
            (None, Some(h)) => (h.top_id, h.solid_id, h.point),
            (None, None) => return None,
        };
        let copy = self.interact.play().is_some_and(|play| play.copies.get(&id).is_some());
        let leaf = if copy { Some(AnimTarget::node(&id)) } else { leaf_target(&scene, &top_id, &id) };
        Some(Picked { leaf: leaf?, top_id, point })
    }

    fn interact_grab(&mut self, c: Cursor) {
        let Some(p) = self.interact_pick(c) else { return };
        if self.interact.play().is_some() && !self.play_drag_start(&p) {
            return;
        }
        let scene = self.interact_scene();
        let shifts = self.shots_shifts();
        let setup = &self.session.doc.interact;
        let Some(node) = draggable_node(&scene, setup, &p.leaf) else {
            let msg = self.tr("msg.interact.not_movable").to_owned();
            self.set_ok(msg);
            return;
        };
        let Some(preview) = &mut self.interact.preview else { return };
        let Some(base) = node_base_with(&scene, setup, &preview.values, node, &preview.fixed, &shifts) else { return };
        let grab = Grab::new(node, &base, &preview.value(node), p.point.as_dvec3().to_array());
        preview.drag = grab.map(|grab| PreviewDrag { grab, base });
    }

    fn interact_drag_object(&mut self, c: Cursor) {
        if let Some(last) = self.interact.preview.as_mut().and_then(|p| p.turn.as_mut()) {
            self.camera.orbit(c.x - last[0], c.y - last[1]);
            *last = [c.x, c.y];
            return;
        }
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let ray = Ray { orig: orig.as_dvec3().to_array(), dir: dir.as_dvec3().normalize_or_zero().to_array() };
        let Some(preview) = &mut self.interact.preview else { return };
        let Some(drag) = &preview.drag else { return };
        let Some(node) = self.session.doc.interact.node(&drag.grab.node_id) else { return };
        let value = drag_to(node, &drag.base, &drag.grab, &ray, preview.value(node));
        preview.values.insert(node.id.clone(), value);
        self.interact_refresh();
    }

    // ---------- 畫面標示 ----------

    /// 放置中畫圓點；預覽中在每個能動的節點畫出可動的方向。
    pub(super) fn interact_overlays(
        &self,
        h: f32,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        marks: &mut Vec<PointMarker>,
    ) {
        self.places_overlays(h, fills, lines, marks);
        let Some((_, scene)) = &self.interact.scene else { return };
        if let Some(d) = self.interact.draft.as_ref().filter(|d| d.along.is_some()) {
            self.interact_draw_along(d, scene, h, lines, marks);
        } else if let Some(d) = &self.interact.draft {
            if let Some(c) = &self.interact.contacts {
                interact_contact_ui::draw(&c.list, lines, marks);
            }
            if let Some(frame) = d.frame(scene) {
                let scale = gizmo_scale(&self.camera, frame.w_axis.truncate().as_vec3(), h);
                let hover = d.drag.as_ref().map(|d| d.handle).or(d.hover);
                dot::draw(&self.camera, &frame, scale, hover, lines, marks);
            }
        } else if let Some(p) = self.interact.editable_preview() {
            let setup = &self.session.doc.interact;
            let nodes = setup.nodes.iter().filter(|n| n.movable());
            for (node, m) in nodes.filter_map(|n| Some((n, node_frame(scene, setup, &p.values, n)?))) {
                let frame = DMat4::from_cols_array(&m);
                if node.track.is_some() {
                    let base = node_base_with(scene, setup, &p.values, node, &p.fixed, &Shifts::new());
                    draw_track(node, &frame, base.as_ref(), lines, marks);
                } else {
                    self.interact_draw_node(node, &frame, h, lines, marks);
                }
            }
        }
    }

    pub(super) fn interact_draw_node(
        &self,
        node: &InteractNode,
        frame: &DMat4,
        h: f32,
        lines: &mut Vec<ThickLineSegment>,
        marks: &mut Vec<PointMarker>,
    ) {
        let c = frame.w_axis.truncate().as_vec3();
        let view = (self.camera.pos - c).normalize_or_zero();
        let scale = gizmo_scale(&self.camera, c, h) * 0.45;
        for i in 0..3 {
            let dir = frame.col(i).truncate().as_vec3().normalize_or_zero();
            if node.dofs[i].is_open() {
                dot::arrow(lines, view, c, dir * scale, dot::AXIS_COLORS[i], 3.0);
                dot::arrow(lines, view, c, -dir * scale, dot::AXIS_COLORS[i], 3.0);
            }
            if node.dofs[i + 3].is_open() {
                dot::circle(lines, c, dir, scale * 0.7, dot::AXIS_COLORS[i], 3.0);
            }
        }
        dot::center(marks, c, NODE_COLOR, 11.0);
    }

    /// 目前預覽的值（測試用）。
    #[cfg(test)]
    pub(crate) fn interact_values(&self) -> geom::interact::Values {
        self.interact.preview.as_ref().map(|p| p.values.clone()).unwrap_or_default()
    }
}

/// 點到零件時要接的物件：一般接整個物件；和 `target` 在同一個群組或組裝裡的才接零件。
pub(super) fn carrier_of(scene: &AnimScene, target: &AnimTarget, leaf: AnimTarget, top_id: &str) -> AnimTarget {
    let top = AnimTarget::node(top_id);
    if scene.is_ancestor_or_self(&top, target) { leaf } else { top }
}

/// 拾取結果對應的場景目標：一般物件，或 `top_id` 底下組裝裡的零件。
pub(super) fn leaf_target(scene: &AnimScene, top_id: &str, id: &str) -> Option<AnimTarget> {
    let node = AnimTarget::node(id);
    if scene.nodes.contains_key(&node) {
        return Some(node);
    }
    let top = AnimTarget::node(top_id);
    scene.nodes.keys().find(|t| t.leaf_id() == id && scene.is_ancestor_or_self(&top, t)).cloned()
}

#[cfg(test)]
#[path = "interact_tests.rs"]
mod tests;
