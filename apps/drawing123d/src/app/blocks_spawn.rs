//! 積木在試玩中複製與刪除物件；怎麼做在 `play::spawn`。

use super::interact_ui::leaf_target;
use super::state::App;
use geom::geom_key;
use logic_run::Spawn;
use play::spawn::{Shape, Spawner};
use play::zones::Seen;

impl App {
    /// 做完這一幀的複製與刪除。
    pub(super) fn play_spawns(&mut self, orders: &[Spawn]) {
        if orders.is_empty() {
            return;
        }
        let shapes = self.play_shapes();
        let Some(mut play) = self.interact.preview.as_mut().and_then(|p| p.play.take()) else { return };
        let poses = self.anim.interact_pose.as_ref().map(|p| &*p.poses);
        let (copies, physics) = (&mut play.copies, play.physics.as_mut());
        Spawner { scene: &play.scene, shapes: &shapes, poses, copies, physics }.run(orders, |at| self.shots_aim(at));
        play.relook();
        if let Some(preview) = &mut self.interact.preview {
            preview.play = Some(play);
        }
    }

    fn play_shapes(&self) -> Vec<Shape> {
        let Some(play) = self.interact.play() else { return Vec::new() };
        let flats = self.session.doc.flatten(false);
        let shape = |flat: &doc::FlatSolid| {
            let bbox = self.meshes.get(&geom_key(&flat.geom)).map(|m| m.bbox);
            let bounds = bbox.map(|b| (b.min.into(), b.max.into()));
            Some(Shape { target: leaf_target(&play.scene, flat.top_id, flat.id)?, rest: flat.world, bounds })
        };
        flats.iter().filter_map(shape).collect()
    }

    /// 誰剛進入或離開觸發區；下一幀交給積木。
    pub(super) fn play_zones(&mut self) {
        if self.interact.play().is_none_or(|play| play.zones.is_empty()) {
            return;
        }
        let shapes = self.play_shapes();
        let poses = self.anim.interact_pose.as_ref().map(|p| &*p.poses);
        let Some(play) = self.interact.preview.as_mut().and_then(|p| p.play.as_mut()) else { return };
        let shown = shapes.iter().filter(|s| !play.look.hidden.contains(s.target.leaf_id()));
        let shapes = shown.filter_map(|s| s.bounds.map(|(lo, hi)| (&s.target, (lo.into(), hi.into())))).collect();
        let events = play.zones.look(&Seen { scene: &play.scene, poses, copies: &play.copies, shapes });
        play.events.extend(events);
    }

    /// 物理走完一步後，複製品跟到新的位置。
    pub(super) fn play_copies_moved(&mut self) {
        let Some(play) = self.interact.play_mut() else { return };
        if let Some(physics) = play.physics.as_ref().filter(|_| !play.copies.list.is_empty()) {
            play.copies.follow(physics);
            play.relook();
        }
    }
}

#[cfg(test)]
#[path = "blocks_spawn_tests.rs"]
mod tests;
