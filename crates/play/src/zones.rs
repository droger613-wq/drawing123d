//! 物件進入與離開觸發區。匯出的 HTML 對應 `tools/glb-viewer/src/zones.js`，算法要一致。

use crate::copies::{Copies, called};
use crate::names::chain;
use geom::Vec3;
use geom::anim::eval::Poses;
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::Zone;
use logic_run::Event;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;

/// 積木留意的一組物件與觸發區。
#[derive(Clone, Debug, Deserialize)]
struct Watched {
    object: String,
    zone: Zone,
}

/// 記得誰在裡面，才知道什麼時候進去、什麼時候出來。
#[derive(Clone, Debug, Default)]
pub struct ZoneWatch {
    list: Vec<Watched>,
    /// 在裡面的（第幾組, 複製品編號；原物件是空白）；還沒看過第一眼是 `None`。
    inside: Option<BTreeSet<(usize, String)>>,
}

/// 這一幀的物件在哪裡。
pub struct Seen<'a> {
    pub scene: &'a AnimScene,
    pub poses: Option<&'a Poses>,
    pub copies: &'a Copies,
    /// 沒藏起來的物件與它自己座標裡的外框。
    pub shapes: Vec<(&'a AnimTarget, (Vec3, Vec3))>,
}

impl ZoneWatch {
    /// `logic` 是 `Doc::logic_setup` 的結果。
    pub fn new(logic: &Value) -> Self {
        let list = logic.get("zones").and_then(|v| Vec::deserialize(v).ok()).unwrap_or_default();
        Self { list, inside: None }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// 看一眼，回傳剛發生的進入與離開。第一眼只記下誰在裡面，一開始就在裡面的不算進入。
    pub fn look(&mut self, seen: &Seen) -> Vec<Event> {
        if self.is_empty() {
            return Vec::new();
        }
        let (mut here, mut inside) = (BTreeSet::new(), BTreeSet::new());
        for (target, bounds) in &seen.shapes {
            let names = chain(seen.scene, target, None);
            for (i, w) in self.list.iter().enumerate().filter(|(_, w)| called(&names, &w.object)) {
                let world = seen.poses.and_then(|p| p.world(seen.scene, target)).or_else(|| seen.scene.rest_world(target));
                if let Some(world) = world.filter(|_| !seen.copies.gone.contains(*target)) {
                    here.insert((i, String::new()));
                    if w.zone.touches(&world, *bounds) {
                        inside.insert((i, String::new()));
                    }
                }
                for c in seen.copies.list.iter().filter(|c| c.source == **target) {
                    here.insert((i, c.uid.clone()));
                    if w.zone.touches(&c.world.to_cols_array(), *bounds) {
                        inside.insert((i, c.uid.clone()));
                    }
                }
            }
        }
        let Some(before) = self.inside.replace(inside.clone()) else { return Vec::new() };
        let event = |(i, uid): &(usize, String), inside| {
            let w = &self.list[*i];
            let copy = (!uid.is_empty()).then(|| uid.clone());
            Event::Zone { objects: copy.into_iter().chain([w.object.clone()]).collect(), zone: w.zone.id.clone(), inside }
        };
        // 藏起來或刪掉的不算離開
        let left = before.difference(&inside).filter(|k| here.contains(k)).map(|k| event(k, false));
        left.chain(inside.difference(&before).map(|k| event(k, true))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copies::CopyPart;
    use geom::anim::SceneNodeInfo;
    use geom::anim::math::translation;
    use glam::{DMat4, DVec3};
    use serde_json::json;

    // 同樣的數字也在 tools/glb-viewer/test/zones.mjs
    #[test]
    fn entering_and_leaving_are_told_once() {
        let (group, me) = (AnimTarget::node("g"), AnimTarget::node("me"));
        let mut scene = AnimScene::default();
        let info = |parent| SceneNodeInfo { parent, rest_local: translation([0.0; 3]), name: String::new() };
        scene.nodes.insert(group.clone(), info(None));
        scene.nodes.insert(me.clone(), info(Some(group)));
        let zone = json!({ "id": "z", "name": "門", "at": [100, 0, 0], "size": [40, 40, 40] });
        let mut watch = ZoneWatch::new(&json!({ "zones": [{ "object": "g", "zone": zone }] }));
        let mut copies = Copies::default();
        let mut look = |x: f64, copies: &Copies, shown: bool| {
            let poses = Poses { local: [(me.clone(), translation([x, 0.0, 5.0]))].into() };
            let shapes = if shown { vec![(&me, ([-5.0; 3], [5.0; 3]))] } else { Vec::new() };
            watch.look(&Seen { scene: &scene, poses: Some(&poses), copies, shapes })
        };
        let told = |objects: &[&str], inside| {
            let objects = objects.iter().map(|s| (*s).to_owned()).collect();
            vec![Event::Zone { objects, zone: "z".into(), inside }]
        };
        assert!(look(100.0, &copies, true).is_empty(), "一開始就在裡面");
        assert_eq!(look(0.0, &copies, true), told(&["g"], false));
        assert_eq!(look(76.0, &copies, true), told(&["g"], true));
        assert!(look(80.0, &copies, true).is_empty());
        assert!(look(80.0, &copies, false).is_empty(), "藏起來不算離開");
        assert_eq!(look(0.0, &copies, true), []);
        copies.list.push(CopyPart {
            uid: "@1".into(),
            id: "@1".into(),
            source: me.clone(),
            names: vec!["@1".into(), "me".into(), "g".into()],
            world: DMat4::from_translation(DVec3::new(100.0, 0.0, 5.0)),
            dead: false,
        });
        assert_eq!(look(0.0, &copies, true), told(&["@1", "g"], true));
        copies.list.clear();
        assert!(look(0.0, &copies, true).is_empty(), "拿掉不算離開");
    }
}
