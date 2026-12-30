//! 做動作的 adapter：加內建動作、在 3D 畫面轉骨頭，以及把身體彎成目前的姿勢。

use super::interact_ui::Cursor;
use super::state::App;
use crate::interact::dot::Screen;
use crate::interact::figure_motion::MotionDraft;
use crate::interact::figure_motion_panel::PRESETS;
use eframe::egui;
use geom::figure::{Preset, Worn};
use geom::{Geom, decode_mesh_b64, geom_key};
use glam::DMat4;
use session::Command;
use std::collections::HashMap;
use viewport_egui::{PointMarker, ThickLineSegment};

/// 彎過的網格放在網格表裡的名稱開頭。
const KEY: &str = "__figure_";

/// 擺成某個姿勢的人物。
#[derive(Default)]
pub(crate) struct Shown {
    /// 每個實體：原來網格的名稱與每個點跟著的骨頭。
    worn: HashMap<String, (String, Worn)>,
    /// 實體 → 彎過的網格名稱。
    keys: HashMap<String, String>,
    placed: Vec<DMat4>,
    count: u64,
}

impl App {
    pub(super) fn figure_add_preset(&mut self, id: &str, preset: Preset) {
        let Some(mut rig) = self.session.doc.figures().iter().find(|f| f.node.id == id).map(|f| f.rig.clone()) else { return };
        match rig.motion_from_keys(self.tr(PRESETS[preset as usize]).to_owned(), &preset.keys()) {
            Ok(motion) => {
                rig.motions.push(motion);
                self.exec(Command::SetRig { rig });
            }
            Err(e) => self.set_err(e),
        }
    }

    pub(super) fn figure_motion_start(&mut self, id: String, motion: Option<&str>) {
        let Some(rig) = self.session.doc.figures().iter().find(|f| f.node.id == id).map(|f| f.rig.clone()) else { return };
        match MotionDraft::new(id, rig, self.tr("panel.figure_motion.new_name").to_owned(), motion) {
            Ok(draft) => {
                // 選取著會出現移動把手，擋到骨頭
                self.session.selection.clear();
                self.figures.motion = Some(draft);
            }
            Err(e) => self.set_err(e),
        }
    }

    pub(super) fn figure_motion_done(&mut self) {
        let Some(draft) = self.figures.motion.take() else { return };
        self.session.selection = vec![draft.figure.clone()];
        self.exec(Command::SetRig { rig: draft.finish() });
    }

    /// 人物不見了就放棄草稿；播放中往前走。
    pub(super) fn figure_motion_check(&mut self, ctx: &egui::Context) {
        let known = |id: &str| self.session.doc.figures().iter().any(|f| f.node.id == id) && self.session.doc.get(id).is_some();
        if self.figures.motion.as_ref().is_some_and(|d| !known(&d.figure)) {
            self.figures.motion = None;
        }
        let blocked = self.places_blocked().is_some();
        let Some(draft) = self.figures.motion.as_mut().filter(|d| d.playing) else { return };
        if blocked {
            draft.playing = false;
            return;
        }
        draft.tick(ctx.input(|i| f64::from(i.stable_dt)).min(0.1));
        ctx.request_repaint();
    }

    // ---------- 彎過的網格 ----------

    pub(super) fn figure_mesh_key(&self, solid: &str) -> Option<String> {
        self.figure_shown.keys.get(solid).cloned()
    }

    /// 做動作時把人物的網格換成目前姿勢的樣子；姿勢沒變就不重算。
    pub(super) fn figure_bend(&mut self) {
        let Some((figure, placed)) = self.figure_motion_live().map(|(d, _)| (d.figure.clone(), d.placed())) else {
            if !self.figure_shown.keys.is_empty() {
                self.meshes.retain(|k, _| !k.starts_with(KEY));
            }
            self.figure_shown = Shown { count: self.figure_shown.count, ..Default::default() };
            return;
        };
        if self.figure_shown.placed == placed {
            return;
        }
        let shown = &mut self.figure_shown;
        shown.count += 1;
        let mut bent = Vec::new();
        for (solid, place) in self.session.doc.figure_solids(&figure) {
            let base = geom_key(&solid.geom);
            let (Some(skin), Some(mesh)) = (&solid.skin, self.meshes.get(&base)) else { continue };
            if shown.worn.get(&solid.id).is_none_or(|(k, _)| *k != base) {
                let source = match &solid.geom {
                    Geom::Mesh { data, hash, .. } => decode_mesh_b64(data).ok().map(|m| (m, hash.as_str())),
                    _ => None,
                };
                let worn = Worn::new(skin, place, mesh, source.as_ref().map(|(m, h)| (m, *h)));
                shown.worn.insert(solid.id.clone(), (base, worn));
            }
            let mesh = shown.worn[&solid.id].1.bend(mesh, &placed);
            bent.push((solid.id.clone(), format!("{KEY}{}_{}", solid.id, shown.count), mesh));
        }
        shown.placed = placed;
        for (solid, key, mesh) in bent {
            if let Some(old) = shown.keys.insert(solid, key.clone()) {
                self.meshes.remove(&old);
            }
            self.meshes.insert(key, mesh);
        }
    }

    // ---------- 3D 畫面 ----------

    fn figure_motion_live(&self) -> Option<(&MotionDraft, DMat4)> {
        let draft = self.figures.motion.as_ref().filter(|_| self.figures.open && self.places_blocked().is_none())?;
        Some((draft, self.figure_place(std::slice::from_ref(&draft.figure))?))
    }

    pub(super) fn figure_motion_hover(&mut self, c: Cursor) -> bool {
        let Some((_, place)) = self.figure_motion_live() else { return false };
        let screen = Screen { camera: &self.camera, w: c.w, h: c.h };
        let on = self.figures.motion.as_mut().is_some_and(|d| d.point(&screen, [c.x, c.y], &place));
        if on {
            self.hover_sub = None;
            self.hovered_top_id = None;
            self.face_snap_hover = None;
        }
        on
    }

    /// 點圓點選骨頭；做動作時點畫面不選取物件。
    pub(super) fn figure_motion_click(&mut self, c: Cursor) -> bool {
        let Some((draft, place)) = self.figure_motion_live() else { return false };
        let screen = Screen { camera: &self.camera, w: c.w, h: c.h };
        let bone = draft.hit_bone(&screen, [c.x, c.y], &place);
        if let (Some(draft), Some(bone)) = (&mut self.figures.motion, bone) {
            (draft.bone, draft.playing) = (Some(bone), false);
        }
        true
    }

    pub(super) fn figure_motion_drag_start(&mut self, c: Cursor) -> bool {
        let Some((draft, place)) = self.figure_motion_live() else { return false };
        let ring = draft.hit_ring(&Screen { camera: &self.camera, w: c.w, h: c.h }, [c.x, c.y], &place);
        let ray = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        if let (Some(draft), Some(ring)) = (&mut self.figures.motion, ring) {
            draft.begin(ring, &place, ray);
        }
        true
    }

    pub(super) fn figure_motion_drag_move(&mut self, c: Cursor) -> bool {
        if self.figure_motion_live().is_none() {
            return false;
        }
        let ray = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        if let Some(draft) = &mut self.figures.motion {
            draft.update(ray);
        }
        true
    }

    pub(super) fn figure_motion_drag_end(&mut self) -> bool {
        let live = self.figure_motion_live().is_some();
        self.figures.motion.as_mut().is_some_and(MotionDraft::end) || live
    }

    pub(super) fn figure_motion_overlays(&self, h: f32, lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
        if let Some((draft, place)) = self.figure_motion_live() {
            draft.draw(&self.camera, h, &place, lines, marks);
        }
    }
}

#[cfg(test)]
#[path = "figure_motion_ui_tests.rs"]
mod tests;
