//! 積木在試玩中複製與刪除物件。匯出的 HTML 對應 `tools/glb-viewer/src/copies.js`，算法要一致。

use super::interact_ui::leaf_target;
use super::state::App;
use crate::blocks::copies::{CopyPart, muzzle};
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
                Spawn::Spawn { id, object, at, offset, shoot } => self.play_spawn(id, object, at, *offset, *shoot),
                Spawn::Delete { object } => self.play_delete(object),
            }
        }
        let Some(play) = self.interact.play_mut() else { return };
        play.copies.list.retain(|c| !c.dead);
        play.relook();
    }

    fn play_spawn(&mut self, uid: &str, object: &str, at: &str, offset: [f64; 3], shoot: Option<f64>) {
        let Some((lo, hi)) = self.rest_bounds(object) else { return };
        let Some(near) = self.now_bounds(at) else { return };
        let (from, mut to) = ((lo + hi) * 0.5, (near.0 + near.1) * 0.5 + DVec3::from(offset));
        let mut velocity = None;
        if let Some(speed) = shoot {
            let (eye, dir) = self.shots_aim(at);
            to = muzzle(eye.unwrap_or(to), dir, near, (hi - lo) * 0.5);
            velocity = Some((dir * speed).to_array());
        }
        let delta = to - from;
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
                if let Some(v) = velocity {
                    physics.launch(&id, v);
                }
            }
            play.copies.list.push(CopyPart { uid: uid.to_owned(), id, source, names, world, dead: false });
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

    /// 現在的外框，藏起來或這一幀剛刪掉的也算；原物件的名字不含它的複製品。
    fn now_bounds(&self, name: &str) -> Option<Bounds> {
        let play = self.interact.play()?;
        let pose = self.anim.interact_pose.as_ref();
        self.bounds_of(|leaf, names, rest| {
            if name.starts_with('@') {
                let mine = play.copies.list.iter().filter(|c| c.source == *leaf && c.names.iter().any(|n| n == name));
                return mine.map(|c| c.world).collect();
            }
            if !names.iter().any(|n| n == name) {
                return Vec::new();
            }
            let now = pose.and_then(|p| p.poses.world(&p.scene, leaf)).map(|m| DMat4::from_cols_array(&m));
            vec![now.unwrap_or(rest)]
        })
    }

    /// 一開始的外框，和現在在哪裡無關。
    fn rest_bounds(&self, name: &str) -> Option<Bounds> {
        self.bounds_of(|_, names, rest| if names.iter().any(|n| n == name) { vec![rest] } else { Vec::new() })
    }

    /// `places` 說每一塊要算在哪些位置。
    fn bounds_of(&self, places: impl Fn(&AnimTarget, &[String], DMat4) -> Vec<DMat4>) -> Option<Bounds> {
        let play = self.interact.play()?;
        let mut bounds = None;
        for flat in self.session.doc.flatten(false) {
            let Some(leaf) = leaf_target(&play.scene, flat.top_id, flat.id) else { continue };
            for world in places(&leaf, &chain(&play.scene, &leaf, None), flat.world) {
                self.grow(&mut bounds, &geom_key(&flat.geom), world);
            }
        }
        bounds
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
