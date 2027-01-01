//! 標記跟著物件走：轉成 GLB 時寫在節點名稱前面，讀回來再拿掉。

use std::collections::BTreeMap;

use openskp::{InstancedNode, InstancedScene};

use crate::Geom;
use crate::glb::GlbImport;

/// 夾住標記編號的字元；SketchUp 的名稱不會有控制字元。
const FENCE: char = '\u{1}';

/// 標記名稱與是否關著，依編號。
pub(super) type Tags = Vec<(String, bool)>;

/// 把每個擺放的標記寫進名稱。
pub(super) fn write(scene: &mut InstancedScene) -> Tags {
    let mut tags = Tags::new();
    let hidden = &scene.layer_hidden;
    for child in &mut scene.scene_hierarchy.children {
        write_node(child, None, hidden, &mut tags);
    }
    tags
}

fn write_node(node: &mut InstancedNode, above: Option<usize>, hidden: &BTreeMap<String, bool>, tags: &mut Tags) {
    // 沒有標記的跟著外層；外層的標記關著時，裡面全部看不到，所以用外層的
    let tag = match above {
        Some(i) if tags[i].1 => above,
        _ => index_of(&node.layer, hidden, tags).or(above),
    };
    if let Some(i) = tag {
        let name = if node.name.is_empty() { &node.definition_name } else { &node.name };
        node.name = format!("{FENCE}{i}{FENCE}{name}");
    }
    for child in &mut node.children {
        write_node(child, tag, hidden, tags);
    }
}

fn index_of(layer: &str, hidden: &BTreeMap<String, bool>, tags: &mut Tags) -> Option<usize> {
    // SketchUp 的「未標記」
    if matches!(layer, "" | "Layer0" | "Untagged") {
        return None;
    }
    Some(tags.iter().position(|(name, _)| name == layer).unwrap_or_else(|| {
        tags.push((layer.to_owned(), hidden.get(layer).copied().unwrap_or(false)));
        tags.len() - 1
    }))
}

/// 名稱裡的編號換回物件的標記。
pub(super) fn read(import: &mut GlbImport, tags: Tags) {
    for item in &mut import.items {
        let Some((tag, name)) = split(&item.name) else { continue };
        item.tag = Some(tag);
        item.name = name;
        if let Geom::Mesh { name, .. } = &mut item.geom {
            *name = Some(item.name.clone());
        }
    }
    import.tags = tags;
}

fn split(name: &str) -> Option<(usize, String)> {
    let (index, name) = name.strip_prefix(FENCE)?.split_once(FENCE)?;
    Some((index.parse().ok()?, name.to_owned()))
}
