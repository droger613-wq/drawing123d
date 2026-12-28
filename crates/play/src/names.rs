//! 積木怎麼稱呼物件：自己與外層群組的編號都算。

use crate::copies::{Copies, called};
use geom::anim::{AnimScene, AnimTarget};
use geom::interact::object_id;
use std::collections::HashMap;

/// 物件與它外層的群組在積木裡的寫法；`carried_by` 是拖它時真正在動的物件。
pub fn chain(scene: &AnimScene, leaf: &AnimTarget, carried_by: Option<&AnimTarget>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in std::iter::once(leaf).chain(carried_by) {
        for t in std::iter::once(t.clone()).chain(scene.ancestors(t)) {
            let id = object_id(&t);
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// 積木說的物件。
pub fn find<'a>(scene: &'a AnimScene, object: &str) -> Option<&'a AnimTarget> {
    scene.nodes.keys().find(|t| object_id(t) == object)
}

/// 群組的設定套到裡面每個物件；清單照設定的先後，後面的蓋過前面的。
pub fn resolve<T: Clone>(scene: &AnimScene, list: &[(String, T)], copies: &Copies) -> HashMap<AnimTarget, T> {
    let mut out = HashMap::new();
    for (id, value) in list {
        for c in copies.list.iter().filter(|c| called(&c.names, id)) {
            out.insert(AnimTarget::node(&c.id), value.clone());
        }
        let Some(group) = find(scene, id.strip_suffix('!').unwrap_or(id)) else { continue };
        for t in scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(group, t)) {
            out.insert(t.clone(), value.clone());
        }
    }
    out
}

/// 積木有沒有關掉這些物件的拖動；後來設定的優先。
pub fn draggable(list: &[(String, bool)], objects: &[String]) -> bool {
    list.iter().rev().find(|(id, _)| objects.contains(id)).is_none_or(|(_, on)| *on)
}
