//! 人物擺成某個姿勢時的畫面：做動作與播放共用。網格換成彎過的，也能畫出骨架。

use super::guide_act_ui::ActShow;
use super::state::App;
use crate::interact::figure_play::draw_bones;
use geom::figure::Worn;
use geom::{Geom, decode_mesh_b64, geom_key};
use glam::DMat4;
use std::collections::{HashMap, HashSet};
use viewport_egui::{PointMarker, ThickLineSegment};

/// 彎過的網格放在網格表裡的名稱開頭。
pub(super) const KEY: &str = "__figure_";

/// 一個實體的每個點跟著哪些骨頭；網格或位置變了要重算。
struct Dressed {
    base: String,
    place: DMat4,
    worn: Worn,
}

/// 擺成某個姿勢的人物。
#[derive(Default)]
pub(crate) struct Shown {
    worn: HashMap<String, Dressed>,
    /// 實體 → 彎過的網格名稱。
    keys: HashMap<String, String>,
    /// 人物 → 目前的姿勢。
    placed: HashMap<String, Vec<DMat4>>,
    count: u64,
    /// 解說正在演的一步。
    pub(super) act: Option<ActShow>,
}

impl App {
    pub(super) fn figure_mesh_key(&self, solid: &str) -> Option<String> {
        self.figure_shown.keys.get(solid).cloned()
    }

    /// 現在不是靜止姿勢的人物，以及每根骨頭的位置（人物座標）。
    fn figure_poses(&self) -> HashMap<String, Vec<DMat4>> {
        let mut out = self.figure_shown.act.as_ref().map(|a| a.placed.clone()).unwrap_or_default();
        if !self.figures.open || self.places_blocked().is_some() {
            return out;
        }
        let figures = self.session.doc.figures();
        out.extend(figures.iter().filter_map(|f| Some((f.node.id.clone(), self.figures.play.placed(&f.node.id, f.rig)?))));
        out.extend(self.figure_motion_live().map(|(d, _)| (d.figure.clone(), d.placed())));
        out
    }

    /// 把人物的網格換成目前姿勢的樣子；姿勢沒變的不重算。
    pub(super) fn figure_bend(&mut self) {
        let poses = self.figure_poses();
        if poses.is_empty() && self.figure_shown.placed.is_empty() {
            return;
        }
        let doc = &self.session.doc;
        let shown = &mut self.figure_shown;
        let mut alive = HashSet::new();
        for (figure, placed) in &poses {
            let same = shown.placed.get(figure) == Some(placed);
            for (solid, place) in doc.figure_solids(figure) {
                let base = geom_key(&solid.geom);
                let (Some(skin), Some(mesh)) = (&solid.skin, self.meshes.get(&base)) else { continue };
                alive.insert(solid.id.clone());
                let known = shown.worn.get(&solid.id).is_some_and(|d| d.base == base && d.place == place);
                if known && same {
                    continue;
                }
                if !known {
                    let source = match &solid.geom {
                        Geom::Mesh { data, hash, .. } => decode_mesh_b64(data).ok().map(|m| (m, hash.as_str())),
                        _ => None,
                    };
                    let worn = Worn::new(skin, place, mesh, source.as_ref().map(|(m, h)| (m, *h)));
                    shown.worn.insert(solid.id.clone(), Dressed { base, place, worn });
                }
                let bent = shown.worn[&solid.id].worn.bend(mesh, placed);
                shown.count += 1;
                let key = format!("{KEY}{}_{}", solid.id, shown.count);
                if let Some(old) = shown.keys.insert(solid.id.clone(), key.clone()) {
                    self.meshes.remove(&old);
                }
                self.meshes.insert(key, bent);
            }
        }
        shown.worn.retain(|id, _| alive.contains(id));
        shown.keys.retain(|id, key| {
            let keep = alive.contains(id);
            if !keep {
                self.meshes.remove(key);
            }
            keep
        });
        shown.placed = poses;
    }

    /// 開了「看骨架」時畫出每個人物的骨頭；正在擺骨架或做動作時不畫。
    pub(super) fn figure_bones_overlays(&self, lines: &mut Vec<ThickLineSegment>, marks: &mut Vec<PointMarker>) {
        let f = &self.figures;
        if !f.open || !f.play.bones || f.rig.is_some() || f.motion.is_some() || self.places_blocked().is_some() {
            return;
        }
        let doc = &self.session.doc;
        for f in doc.figures() {
            let Some(place) = doc.world_of(&f.node.id) else { continue };
            let placed = self.figures.play.placed(&f.node.id, f.rig).unwrap_or_else(|| f.rig.placed(&f.rig.rest()));
            let placed: Vec<DMat4> = placed.iter().map(|m| place * *m).collect();
            if let Some(show) = self.figures.play.movers(&f.node.id) {
                draw_bones(f.rig, &placed, show, lines, marks);
            }
        }
    }
}

#[cfg(test)]
#[path = "figure_show_ui_tests.rs"]
mod tests;
