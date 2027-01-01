//! 不同場景共用同一個模型。
//!
//! 每個場景記「物件 id → 共用編號」，編號相同就是同一個模型。形狀、名稱、顏色、
//! 材質、孔與自訂屬性改了，其他場景跟著變；位置、旋轉、縮放與顯示各場景自己決定。
//! 只連單一物件，群組是各場景自己的整理方式。

use super::{SceneContent, SceneSlot};
use crate::{AssemblyNode, Doc, InstanceNode, SceneNode, SketchNode, SolidNode, mat_to_t, new_id, t_to_mat};
use geom::Transform;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub(crate) type Links = BTreeMap<String, String>;

/// 指令執行前，共用模型在目前場景的擺放（共用編號 → 變換），見 `Doc::sync_models`。
pub struct ModelFrames(HashMap<String, Transform>);

fn each_leaf<'a>(nodes: &'a [SceneNode], f: &mut dyn FnMut(&'a SceneNode)) {
    for n in nodes {
        match n {
            SceneNode::Group(g) => each_leaf(&g.children, f),
            _ => f(n),
        }
    }
}

fn each_leaf_mut(nodes: &mut [SceneNode], f: &mut dyn FnMut(&mut SceneNode)) {
    for n in nodes {
        match n {
            SceneNode::Group(g) => each_leaf_mut(&mut g.children, f),
            _ => f(n),
        }
    }
}

/// 留下符合條件的物件；因此變空的群組一起拿掉。
fn retain_leaves(nodes: &mut Vec<SceneNode>, keep: &dyn Fn(&SceneNode) -> bool) {
    nodes.retain_mut(|n| match n {
        SceneNode::Group(g) if !g.children.is_empty() => {
            retain_leaves(&mut g.children, keep);
            !g.children.is_empty()
        }
        SceneNode::Group(_) => true,
        _ => keep(n),
    });
}

fn leaf_ids(nodes: &[SceneNode]) -> Vec<&str> {
    let mut out = Vec::new();
    each_leaf(nodes, &mut |n| out.push(n.id()));
    out
}

/// 節點與組裝實例的 id 有沒有落在 `taken`。
fn collides(n: &SceneNode, taken: &HashSet<String>) -> bool {
    taken.contains(n.id())
        || match n {
            SceneNode::Group(g) => g.children.iter().any(|c| collides(c, taken)),
            SceneNode::Assembly(a) => a.instances.iter().any(|i| taken.contains(&i.id)),
            _ => false,
        }
}

fn collect_ids(nodes: &[SceneNode], out: &mut HashSet<String>) {
    for n in nodes {
        out.insert(n.id().to_owned());
        match n {
            SceneNode::Group(g) => collect_ids(&g.children, out),
            SceneNode::Assembly(a) => out.extend(a.instances.iter().map(|i| i.id.clone())),
            _ => {}
        }
    }
}

/// 替還沒有共用編號的物件編號。
fn link_all(nodes: &[SceneNode], links: &mut Links) {
    each_leaf(nodes, &mut |n| {
        links.entry(n.id().to_owned()).or_insert_with(|| new_id("m"));
    });
}

fn same_assembly(a: &AssemblyNode, b: &AssemblyNode) -> bool {
    // 列出全部欄位：以後新增欄位時，編譯會提醒要決定是共用還是各場景自己的
    let AssemblyNode { mark: _, id: _, name, auto, t: _, source_name, source_hash, source_path, data, protos, instances, hidden: _, props } = a;
    (name, auto, source_name, source_hash, source_path) == (&b.name, &b.auto, &b.source_name, &b.source_hash, &b.source_path)
        && protos == &b.protos
        && instances.len() == b.instances.len()
        && instances.iter().zip(&b.instances).all(|(x, y)| {
            (x.proto_id, &x.name, &x.color, &x.part_id, &x.holes, &x.shared_holes)
                == (y.proto_id, &y.name, &y.color, &y.part_id, &y.holes, &y.shared_holes)
        })
        && data == &b.data
        && props == &b.props
}

/// 共用的部分一不一樣；位置、顯示與爆炸方向不算。
fn same_model(a: &SceneNode, b: &SceneNode) -> bool {
    match (a, b) {
        (SceneNode::Solid(a), SceneNode::Solid(b)) => {
            let SolidNode { mark: _, id: _, name, auto, t: _, geom, color, mat, paints, hidden: _, holes, shared_holes, skin, props, build } = a;
            (name, auto, color, mat) == (&b.name, &b.auto, &b.color, &b.mat)
                && (holes, shared_holes) == (&b.holes, &b.shared_holes)
                && geom == &b.geom
                && paints == &b.paints
                && (skin, props, build) == (&b.skin, &b.props, &b.build)
        }
        (SceneNode::Sketch(a), SceneNode::Sketch(b)) => {
            let SketchNode { mark: _, id: _, name, auto, t: _, entities, constraints, face_contours, host_id: _, split, on_face, fills, hidden: _ } = a;
            (name, auto, entities, constraints, face_contours) == (&b.name, &b.auto, &b.entities, &b.constraints, &b.face_contours)
                && (split, on_face, fills) == (&b.split, &b.on_face, &b.fills)
        }
        (SceneNode::Instance(a), SceneNode::Instance(b)) => {
            let InstanceNode {
                mark: _,
                id: _, name, auto, t: _, part_id, color, hidden: _, holes, shared_holes, explode_dir: _, explode_dist: _,
                props,
            } = a;
            (name, auto, part_id, color, holes, shared_holes, props)
                == (&b.name, &b.auto, &b.part_id, &b.color, &b.holes, &b.shared_holes, &b.props)
        }
        (SceneNode::Assembly(a), SceneNode::Assembly(b)) => same_assembly(a, b),
        _ => false,
    }
}

/// 外形一不一樣；外形和位置同時改變時，其他場景的位置要補上同樣的位移。
fn same_shape(a: &SceneNode, b: &SceneNode) -> bool {
    match (a, b) {
        (SceneNode::Solid(a), SceneNode::Solid(b)) => a.geom == b.geom,
        (SceneNode::Sketch(a), SceneNode::Sketch(b)) => a.entities == b.entities,
        (SceneNode::Instance(a), SceneNode::Instance(b)) => a.part_id == b.part_id,
        (SceneNode::Assembly(a), SceneNode::Assembly(b)) => a.source_hash == b.source_hash,
        _ => false,
    }
}

/// 目前場景從 `old` 變成 `new`（例如改尺寸時原點移動），換算到放在 `at` 的同一個模型。
fn carried(at: &Transform, old: &Transform, new: &Transform) -> Transform {
    if old == new {
        return at.clone();
    }
    if at == old {
        return new.clone();
    }
    let m = t_to_mat(at) * t_to_mat(old).inverse() * t_to_mat(new);
    if m.is_finite() { mat_to_t(m) } else { at.clone() }
}

/// 模型照 `model`，只屬於這個場景的部分留用 `own` 的。
fn merged(model: &SceneNode, own: &SceneNode) -> SceneNode {
    let mut out = model.clone();
    *out.transform_mut() = own.transform().clone();
    match (&mut out, own) {
        (SceneNode::Instance(o), SceneNode::Instance(w)) => {
            (o.explode_dir, o.explode_dist) = (w.explode_dir, w.explode_dist);
        }
        (SceneNode::Sketch(o), SceneNode::Sketch(w)) => o.host_id = w.host_id.clone(),
        (SceneNode::Assembly(o), SceneNode::Assembly(w)) => {
            // 數量沒變就照順序對應：放進場景時撞號的組裝，實例 id 會不同
            let by_order = o.instances.len() == w.instances.len();
            for (k, i) in o.instances.iter_mut().enumerate() {
                let own = if by_order { w.instances.get(k) } else { w.instances.iter().find(|x| x.id == i.id) };
                if let Some(x) = own {
                    (i.id, i.parent) = (x.id.clone(), x.parent.clone());
                    (i.matrix, i.hidden) = (x.matrix, x.hidden);
                    (i.explode_dir, i.explode_dist) = (x.explode_dir, x.explode_dist);
                }
            }
        }
        _ => {}
    }
    out.set_hidden(own.hidden_itself());
    *out.mark_mut() = own.mark().clone();
    out.set_id(own.id().to_owned());
    out
}

impl SceneContent {
    /// 移出這些共用編號的物件；回傳移出幾個。
    fn remove_models(&mut self, keys: &HashSet<String>) -> usize {
        let gone: HashSet<String> =
            self.links.iter().filter(|(_, key)| keys.contains(*key)).map(|(id, _)| id.clone()).collect();
        self.links.retain(|id, _| !gone.contains(id));
        retain_leaves(&mut self.nodes, &|n| !gone.contains(n.id()));
        gone.len()
    }

    fn has_model(&self, key: &str) -> bool {
        self.links.values().any(|k| k == key)
    }
}

impl Doc {
    /// 沒在編輯的場景。
    fn parked_mut(&mut self) -> impl Iterator<Item = &mut Arc<SceneContent>> {
        self.scenes.list.iter_mut().filter_map(|s| s.content.as_mut())
    }

    /// 最上層物件出現在哪些場景（場景 id，依清單順序）；一定包含目前的場景。
    pub fn model_scenes(&self, id: &str) -> Vec<&str> {
        let mut keys = Vec::new();
        if let Some(n) = self.get(id) {
            each_leaf(std::slice::from_ref(n), &mut |leaf| keys.push(self.links.get(leaf.id())));
        }
        let here = |s: &&SceneSlot| match &s.content {
            Some(c) => !keys.is_empty() && keys.iter().all(|k| k.is_some_and(|k| c.has_model(k))),
            None => true,
        };
        self.scenes.list.iter().filter(here).map(|s| s.id.as_str()).collect()
    }

    /// 目前場景裡和其他場景共用的物件 id（不含群組）。
    pub fn shared_models(&self) -> HashSet<String> {
        let elsewhere: HashSet<&String> = self.scenes.parked().flat_map(|c| c.links.values()).collect();
        self.links.iter().filter(|(_, key)| elsewhere.contains(key)).map(|(id, _)| id.clone()).collect()
    }

    /// 複製場景用的內容；`share` 為真時兩邊的物件從此共用模型，否則各自獨立。
    pub(super) fn copied_content(&mut self, from: usize, share: bool) -> Arc<SceneContent> {
        if share {
            match &mut self.scenes.list[from].content {
                Some(c) => {
                    let c = Arc::make_mut(c);
                    link_all(&c.nodes, &mut c.links);
                }
                None => link_all(&self.nodes, &mut self.links),
            }
        }
        let mut content = match &self.scenes.list[from].content {
            Some(c) => c.clone(),
            None => Arc::new(self.scene_content()),
        };
        if !share && !content.links.is_empty() {
            Arc::make_mut(&mut content).links.clear();
        }
        content
    }

    fn parked_index(&self, scene: &str) -> Result<usize, String> {
        let at = self.scenes.index(scene)?;
        if self.scenes.active == scene {
            return Err("只能選目前以外的場景".into());
        }
        Ok(at)
    }

    /// 把目前場景的最上層物件也放進 `scene`，兩邊共用模型，位置先和這裡一樣。
    /// 已經在那裡的不重複放；回傳有沒有放進新的物件。
    pub fn place_in_scene(&mut self, ids: &[String], scene: &str) -> Result<bool, String> {
        let at = self.parked_index(scene)?;
        let src = self.copy_nodes(ids);
        if leaf_ids(&src).is_empty() {
            return Err("請先選取要放進場景的物件".into());
        }
        let mut here = self.links.clone();
        link_all(&src, &mut here);
        let Some(slot) = &mut self.scenes.list[at].content else {
            return Err("找不到這個場景".into());
        };
        let mut there: HashMap<String, String> = slot.links.iter().map(|(id, key)| (key.clone(), id.clone())).collect();
        let mut taken = HashSet::new();
        collect_ids(&slot.nodes, &mut taken);
        let mut fresh = src;
        retain_leaves(&mut fresh, &|n| here.get(n.id()).is_none_or(|key| !there.contains_key(key)));
        fresh.retain(|n| !leaf_ids(std::slice::from_ref(n)).is_empty());
        if fresh.is_empty() {
            return Ok(false);
        }
        let content = Arc::make_mut(slot);
        let mut placed = HashSet::new();
        let first_new = content.nodes.len();
        for mut n in fresh {
            let mut renamed = HashMap::new();
            let keys: Vec<(String, String)> =
                leaf_ids(std::slice::from_ref(&n)).iter().map(|id| ((*id).to_owned(), here[*id].clone())).collect();
            if collides(&n, &taken) {
                crate::edit::reid(&mut n, &mut renamed);
            }
            for (id, key) in keys {
                let id = renamed.get(&id).cloned().unwrap_or(id);
                there.insert(key.clone(), id.clone());
                placed.insert(id.clone());
                content.links.insert(id, key);
            }
            collect_ids(std::slice::from_ref(&n), &mut taken);
            n.set_hidden(false);
            content.nodes.push(n);
        }
        // 草圖改掛到那個場景裡的同一個主體；主體不在那裡就不掛
        each_leaf_mut(&mut content.nodes, &mut |n| {
            if let SceneNode::Sketch(sk) = n
                && placed.contains(&sk.id)
            {
                sk.host_id = sk.host_id.take().and_then(|h| there.get(here.get(&h)?).cloned());
            }
        });
        for n in &mut content.nodes[first_new..] {
            crate::build::rehost_openings(n, &|h| there.get(here.get(h)?).cloned());
        }
        self.links = here;
        Ok(true)
    }

    /// 把和目前場景共用的物件從 `scene` 移出；回傳有沒有移出東西。
    pub fn remove_from_scene(&mut self, ids: &[String], scene: &str) -> Result<bool, String> {
        let at = self.parked_index(scene)?;
        let nodes = self.copy_nodes(ids);
        let keys: HashSet<String> = leaf_ids(&nodes).iter().filter_map(|id| self.links.get(*id).cloned()).collect();
        match &mut self.scenes.list[at].content {
            Some(c) if c.links.values().any(|k| keys.contains(k)) => {
                Ok(Arc::make_mut(c).remove_models(&keys) > 0)
            }
            _ => Ok(false),
        }
    }

    /// 目前場景的這些物件不再和其他場景共用；回傳有沒有改變。
    pub fn unshare_models(&mut self, ids: &[String]) -> bool {
        let shared = self.shared_models();
        let nodes = self.copy_nodes(ids);
        let mut changed = false;
        for id in leaf_ids(&nodes) {
            self.links.remove(id);
            changed |= shared.contains(id);
        }
        changed
    }

    /// 布林合併：結果接手第一個物件的共用編號。其他場景也有第一個物件時，
    /// 那裡被併進來的物件一起拿掉，才不會和合併後的形狀重疊。
    pub(crate) fn absorb_models(&mut self, ids: &[String]) -> Option<String> {
        let (target, rest) = ids.split_first()?;
        let key = self.links.remove(target)?;
        let nodes = self.copy_nodes(rest);
        let gone: HashSet<String> = leaf_ids(&nodes).iter().filter_map(|id| self.links.get(*id).cloned()).collect();
        for c in self.parked_mut() {
            if c.has_model(&key) && gone.iter().any(|k| c.has_model(k)) {
                Arc::make_mut(c).remove_models(&gone);
            }
        }
        Some(key)
    }

    pub fn model_frames(&self) -> ModelFrames {
        let mut out = HashMap::new();
        if !self.links.is_empty() {
            each_leaf(&self.nodes, &mut |n| {
                if let Some(key) = self.links.get(n.id()) {
                    out.insert(key.clone(), n.transform().clone());
                }
            });
        }
        ModelFrames(out)
    }

    /// 指令改了目前場景的共用模型之後，其他場景跟著改。只動真的不一樣的場景，
    /// 其他場景繼續和復原紀錄共用。
    pub fn sync_models(&mut self, before: &ModelFrames) {
        if self.links.is_empty() {
            return;
        }
        let alive: HashSet<&str> = leaf_ids(&self.nodes).into_iter().collect();
        self.links.retain(|id, _| alive.contains(id.as_str()));
        let nodes = std::mem::take(&mut self.nodes);
        let mut models: HashMap<&str, &SceneNode> = HashMap::new();
        each_leaf(&nodes, &mut |n| {
            if let Some(key) = self.links.get(n.id()) {
                models.insert(key, n);
            }
        });
        for content in self.scenes.list.iter_mut().filter_map(|s| s.content.as_mut()) {
            let links = &content.links;
            let model = |id: &str| links.get(id).and_then(|key| models.get(key.as_str())).copied();
            let mut stale = false;
            each_leaf(&content.nodes, &mut |n| stale |= model(n.id()).is_some_and(|m| !same_model(m, n)));
            if !stale {
                continue;
            }
            let SceneContent { nodes, links, .. } = Arc::make_mut(content);
            each_leaf_mut(nodes, &mut |n| {
                let Some(key) = links.get(n.id()) else { return };
                let Some(model) = models.get(key.as_str()) else { return };
                if same_model(model, n) {
                    return;
                }
                let mut next = merged(model, n);
                if let Some(old) = before.0.get(key).filter(|_| !same_shape(model, n)) {
                    *next.transform_mut() = carried(n.transform(), old, model.transform());
                }
                *n = next;
            });
        }
        self.nodes = nodes;
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
