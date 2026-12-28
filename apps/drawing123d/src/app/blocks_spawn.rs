//! 積木在試玩中複製與刪除物件。匯出的 HTML 對應 `tools/glb-viewer/src/copies.js`，算法要一致。

use super::interact_ui::leaf_target;
use super::state::App;
use crate::blocks::copies::CopyPart;
use crate::blocks::play::chain;
use geom::anim::AnimTarget;
use geom::geom_key;
use glam::{DMat4, DVec3};
use logic_run::Spawn;

/// 一個方框（最小, 最大）。
type Bounds = (DVec3, DVec3);

impl App {
    /// 做完這一幀的複製與刪除。
    pub(super) fn play_spawns(&mut self, orders: &[Spawn]) {
        if orders.is_empty() {
            return;
        }
        for order in orders {
            match order {
                Spawn::Spawn { id, object, at, offset } => self.play_spawn(id, object, at, *offset),
                Spawn::Delete { object } => self.play_delete(object),
            }
        }
        let Some(play) = self.interact.play_mut() else { return };
        play.copies.list.retain(|c| !c.dead);
        play.relook();
    }

    fn play_spawn(&mut self, uid: &str, object: &str, at: &str, offset: [f64; 3]) {
        let Some(from) = self.rest_center(object) else { return };
        let Some(to) = self.shown_center(at).or_else(|| self.rest_center(at)) else { return };
        let delta = to + DVec3::from(offset) - from;
        let Some(play) = self.interact.play() else { return };
        let scene = play.scene.clone();
        let mut parts = Vec::new();
        for flat in self.session.doc.flatten(false) {
            let Some(leaf) = leaf_target(&scene, flat.top_id, flat.id) else { continue };
            let names = chain(&scene, &leaf, None);
            if names.iter().any(|n| n == object) {
                parts.push((leaf, names, DMat4::from_translation(delta) * flat.world));
            }
        }
        let many = parts.len() > 1;
        let Some(play) = self.interact.play_mut() else { return };
        for (k, (source, chained, world)) in parts.into_iter().enumerate() {
            let id = if many { format!("{uid}/{k}") } else { uid.to_owned() };
            let mut names = vec![id.clone()];
            if many {
                names.push(uid.to_owned());
            }
            names.extend(chained);
            if let Some(physics) = &mut play.physics {
                physics.spawn(&id, &source, names.clone(), delta.to_array());
            }
            let center = from + delta;
            play.copies.list.push(CopyPart { uid: uid.to_owned(), id, source, names, world, center, dead: false });
        }
    }

    /// 拿掉叫這個名字的複製品與原物件。
    fn play_delete(&mut self, object: &str) {
        let Some(play) = self.interact.play_mut() else { return };
        for c in play.copies.list.iter_mut().filter(|c| c.uid == object || c.names.iter().any(|n| n == object)) {
            c.dead = true;
            if let Some(physics) = &mut play.physics {
                physics.remove(&c.id);
            }
        }
        let scene = play.scene.clone();
        let mine = |t: &&AnimTarget| chain(&scene, t, None).iter().any(|n| n == object);
        play.copies.gone.extend(scene.nodes.keys().filter(mine).map(|t| t.leaf_id().to_owned()));
    }

    /// 畫面上現在叫這個名字的東西的中心；藏起來的不算。
    fn shown_center(&self, name: &str) -> Option<DVec3> {
        let play = self.interact.play()?;
        let shown = crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent());
        let mut bounds = None;
        for flat in shown {
            let mine = match play.copies.get(flat.id) {
                Some(c) => c.names.iter().any(|n| n == name),
                None => leaf_target(&play.scene, flat.top_id, flat.id)
                    .is_some_and(|leaf| chain(&play.scene, &leaf, None).iter().any(|n| n == name)),
            };
            if mine {
                self.grow(&mut bounds, &geom_key(&flat.geom), flat.world);
            }
        }
        // 剛產生的還沒畫到
        let fresh = || play.copies.list.iter().find(|c| c.names.iter().any(|n| n == name)).map(|c| c.center);
        bounds.map(|(lo, hi)| (lo + hi) * 0.5).or_else(fresh)
    }

    /// 一開始的中心，和現在在哪裡、藏不藏無關。
    fn rest_center(&self, name: &str) -> Option<DVec3> {
        let play = self.interact.play()?;
        let mut bounds = None;
        for flat in self.session.doc.flatten(false) {
            let leaf = leaf_target(&play.scene, flat.top_id, flat.id);
            if leaf.is_some_and(|leaf| chain(&play.scene, &leaf, None).iter().any(|n| n == name)) {
                self.grow(&mut bounds, &geom_key(&flat.geom), flat.world);
            }
        }
        bounds.map(|(lo, hi)| (lo + hi) * 0.5)
    }

    fn grow(&self, bounds: &mut Option<Bounds>, mesh: &str, world: DMat4) {
        let Some(b) = self.meshes.get(mesh).map(|m| m.bbox) else { return };
        for i in 0..8 {
            let c = |k: usize| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] };
            let p = world.transform_point3(DVec3::new(c(0), c(1), c(2)));
            let (lo, hi) = bounds.get_or_insert((p, p));
            (*lo, *hi) = (lo.min(p), hi.max(p));
        }
    }

    /// 物理走完一步後，複製品跟到新的位置。
    pub(super) fn play_copies_moved(&mut self) {
        let Some(play) = self.interact.play_mut() else { return };
        if play.copies.list.is_empty() {
            return;
        }
        let Some(physics) = &play.physics else { return };
        for c in &mut play.copies.list {
            if let Some(world) = physics.copy_world(&c.id) {
                c.world = DMat4::from_cols_array(&world);
            }
        }
        play.relook();
    }
}

#[cfg(test)]
#[path = "blocks_spawn_tests.rs"]
mod tests;
