//! GLB 裡的骨架與動作。
//!
//! 會動的節點、骨頭和它們上面每一層都變成 [`Bone`]。網格畫成綁定時的姿勢（多半是張開雙手），
//! 骨頭的矩陣跟著換到同樣的座標，所以播放時和原檔完全一樣。

use super::import::{get_arr, get_name, get_usize, mat_mul, node_matrix, read_accessor_f32};
use crate::Transform;
use crate::figure::{Bone, Channel, MAX_BONES, Motion, Rig, Skin, Track, VERTEX_BONES, VertexBones, Weights, short};
use glam::DMat4;
use serde_json::Value;
use std::collections::HashMap;

const MM: f64 = 1000.0;
/// 曲線動作改成直線時，每秒取幾點。
const CURVE_FPS: f32 = 30.0;
/// 差這麼少就當成沒有變。
const SAME: f32 = 1e-5;

/// 場景裡的階層：每個節點的上一層，以及由上往下的順序。
struct Tree {
    parent: HashMap<usize, Option<usize>>,
    order: Vec<usize>,
}

impl Tree {
    fn new(root: &Value, roots: &[usize]) -> Self {
        let nodes = get_arr(root, "nodes");
        let mut tree = Self { parent: HashMap::new(), order: Vec::new() };
        let mut todo: Vec<(usize, Option<usize>)> = roots.iter().rev().map(|r| (*r, None)).collect();
        while let Some((i, up)) = todo.pop() {
            let Some(node) = nodes.get(i).filter(|_| !tree.parent.contains_key(&i)) else { continue };
            tree.parent.insert(i, up);
            tree.order.push(i);
            let children = get_arr(node, "children").iter().rev().filter_map(Value::as_u64);
            todo.extend(children.map(|c| (c as usize, Some(i))));
        }
        tree
    }

    /// 自己和上面每一層。
    fn line(&self, from: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(from), |i| self.parent.get(i).copied().flatten())
    }
}

/// 讀進來的骨架，以及節點和骨頭的對照。
pub(super) struct Figure {
    pub(super) rig: Rig,
    /// 節點 → 第幾根骨頭。
    bones: HashMap<usize, u16>,
    /// 每根骨頭在畫好的形狀裡的位置（原檔座標）。
    shown: Vec<DMat4>,
    /// 每組綁定資料：骨頭的節點、綁定矩陣，以及網格要換到的座標。
    skins: Vec<Option<Bound>>,
}

struct Bound {
    joints: Vec<usize>,
    binds: Vec<DMat4>,
    place: DMat4,
}

fn matrix(m: &[f64; 16]) -> DMat4 {
    DMat4::from_cols_array(m)
}

/// 公尺、Y 朝上 → 毫米、Z 朝上。
fn to_mm() -> DMat4 {
    DMat4::from_cols_array(&[MM, 0.0, 0.0, 0.0, 0.0, 0.0, MM, 0.0, 0.0, -MM, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0])
}

/// 同一個轉換，換成我們的座標來寫。
fn ours(m: DMat4) -> DMat4 {
    to_mm() * m * to_mm().inverse()
}

fn usable(m: &DMat4) -> bool {
    m.is_finite() && m.determinant().abs() > 1e-12
}

fn rest_pose(node: &Value) -> Transform {
    let (s, q, p) = ours(matrix(&node_matrix(node))).to_scale_rotation_translation();
    Transform { p: p.to_array(), q: q.to_array(), s: s.to_array() }
}

fn channel_node(channel: &Value) -> Option<(usize, Channel)> {
    let target = channel.get("target")?;
    let kind = match target.get("path")?.as_str()? {
        "translation" => Channel::Move,
        "rotation" => Channel::Turn,
        "scale" => Channel::Scale,
        _ => return None,
    };
    Some((get_usize(target, "node")?, kind))
}

fn joints(skin: &Value) -> Vec<usize> {
    get_arr(skin, "joints").iter().filter_map(Value::as_u64).map(|j| j as usize).collect()
}

impl Figure {
    /// 沒有骨架也沒有動作時是 `None`。
    pub(super) fn read(root: &Value, bin: &[u8], roots: &[usize], name: &str) -> Result<Option<Self>, String> {
        let tree = Tree::new(root, roots);
        let moving = get_arr(root, "animations").iter().flat_map(|a| get_arr(a, "channels")).filter_map(channel_node);
        let used = get_arr(root, "skins").iter().flat_map(joints).chain(moving.map(|(n, _)| n));
        let named: std::collections::HashSet<usize> =
            used.filter(|n| tree.parent.contains_key(n)).flat_map(|n| tree.line(n)).collect();
        if named.is_empty() {
            return Ok(None);
        }
        if named.len() > MAX_BONES {
            return Err(format!("人物的骨頭超過 {MAX_BONES} 根，無法匯入"));
        }
        let nodes = get_arr(root, "nodes");
        let mut out = Self { rig: Rig { name: name.into(), ..Default::default() }, bones: HashMap::new(), shown: vec![], skins: vec![] };
        for i in tree.order.iter().filter(|i| named.contains(*i)) {
            let parent = tree.parent[i].map(|p| out.bones[&p]);
            let name = get_name(&nodes[*i]).unwrap_or_else(|| format!("骨頭 {}", out.rig.bones.len() + 1));
            out.bones.insert(*i, out.rig.bones.len() as u16);
            out.rig.bones.push(Bone { name, parent, rest: rest_pose(&nodes[*i]), ..Default::default() });
        }
        out.rig.validate()?;
        out.bind(root, bin, &tree)?;
        out.read_motions(root, bin)?;
        Ok(Some(out))
    }

    /// 找出網格綁定時每根骨頭在哪裡。
    fn bind(&mut self, root: &Value, bin: &[u8], tree: &Tree) -> Result<(), String> {
        let nodes = get_arr(root, "nodes");
        let mut rest: HashMap<usize, DMat4> = HashMap::new();
        for i in tree.order.iter().filter(|i| self.bones.contains_key(*i)) {
            let up = tree.parent[i].map_or(DMat4::IDENTITY, |p| rest[&p]);
            rest.insert(*i, up * matrix(&node_matrix(&nodes[*i])));
        }
        let mut bound: HashMap<usize, DMat4> = HashMap::new();
        for skin in get_arr(root, "skins") {
            let read = Bound::read(root, bin, skin, &rest)?;
            if let Some(b) = &read {
                for (j, m) in b.joints.iter().zip(&b.binds) {
                    bound.entry(*j).or_insert(b.place * m.inverse());
                }
            }
            self.skins.push(read);
        }
        let mut shown: HashMap<usize, DMat4> = HashMap::new();
        for i in tree.order.iter().filter(|i| self.bones.contains_key(*i)) {
            let up = tree.parent[i].map_or(DMat4::IDENTITY, |p| shown[&p]);
            let at = bound.get(i).copied().unwrap_or(up * matrix(&node_matrix(&nodes[*i])));
            shown.insert(*i, at);
            self.shown.push(at);
        }
        Ok(())
    }

    fn read_motions(&mut self, root: &Value, bin: &[u8]) -> Result<(), String> {
        for (n, a) in get_arr(root, "animations").iter().enumerate() {
            let samplers = get_arr(a, "samplers");
            let mut tracks = Vec::new();
            let mut secs = 0.0_f32;
            for c in get_arr(a, "channels") {
                let Some((node, channel)) = channel_node(c) else { continue };
                let (Some(bone), Some(s)) = (self.bones.get(&node), get_usize(c, "sampler").and_then(|s| samplers.get(s))) else {
                    continue;
                };
                let Some(track) = read_track(root, bin, s, *bone, channel)? else { continue };
                secs = track.times.last().copied().unwrap_or(0.0).max(secs);
                tracks.extend(self.needed(track));
            }
            let name = get_name(a).unwrap_or_else(|| format!("動作 {}", n + 1));
            let motion = Motion::new(self.rig.next_motion_id(), name, secs.into(), &tracks);
            self.rig.motions.push(motion);
        }
        Ok(())
    }

    /// 從頭到尾不變的軌道只留一點；和靜止姿勢一樣的整條不留。
    fn needed(&self, mut t: Track) -> Option<Track> {
        let first: Vec<f32> = t.values[..t.channel.width()].to_vec();
        let same = |a: &[f32]| a.iter().zip(&first).all(|(a, b)| (a - b).abs() <= SAME * b.abs().max(1.0));
        if !t.values.chunks_exact(first.len()).all(same) {
            return Some(t);
        }
        let rest = &self.rig.bones[usize::from(t.bone)].rest;
        let rest: Vec<f32> = match t.channel {
            Channel::Move => rest.p.map(|v| v as f32).to_vec(),
            Channel::Turn => rest.q.map(|v| v as f32).to_vec(),
            Channel::Scale => rest.s.map(|v| v as f32).to_vec(),
        };
        if same(&rest) {
            return None;
        }
        t.times.truncate(1);
        t.values = first;
        Some(t)
    }
}

impl Bound {
    fn read(root: &Value, bin: &[u8], skin: &Value, rest: &HashMap<usize, DMat4>) -> Result<Option<Self>, String> {
        let joints = joints(skin);
        let binds: Vec<DMat4> = match get_usize(skin, "inverseBindMatrices") {
            Some(acc) => read_accessor_f32(root, bin, acc, 16)?
                .chunks_exact(16)
                .map(|m| DMat4::from_cols_array(&std::array::from_fn(|i| m[i].into())))
                .collect(),
            None => vec![DMat4::IDENTITY; joints.len()],
        };
        let known = joints.first().and_then(|j| rest.get(j)).zip(binds.first()).map(|(at, bind)| *at * *bind);
        let Some(place) = known.filter(usable) else { return Ok(None) };
        let all = binds.len() >= joints.len() && binds.iter().all(usable) && joints.iter().all(|j| rest.contains_key(j));
        Ok(all.then_some(Self { joints, binds, place }))
    }
}

fn read_track(root: &Value, bin: &[u8], sampler: &Value, bone: u16, channel: Channel) -> Result<Option<Track>, String> {
    let (Some(input), Some(output)) = (get_usize(sampler, "input"), get_usize(sampler, "output")) else { return Ok(None) };
    let mut times = read_accessor_f32(root, bin, input, 1)?;
    let mut values = read_accessor_f32(root, bin, output, channel.width())?;
    let kind = sampler.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR");
    let per = channel.width() * if kind == "CUBICSPLINE" { 3 } else { 1 };
    let ordered = times.windows(2).all(|w| w[0] < w[1]);
    if times.is_empty() || values.len() != times.len() * per || !ordered || times.iter().chain(&values).any(|v| !v.is_finite()) {
        return Ok(None);
    }
    if kind == "CUBICSPLINE" {
        (times, values) = straighten(&times, &values, channel.width());
    }
    for v in values.chunks_exact_mut(channel.width()) {
        let (x, y, z) = (v[0], v[1], v[2]);
        let mm = MM as f32;
        v[..3].copy_from_slice(&match channel {
            Channel::Move => [x * mm, -z * mm, y * mm],
            Channel::Turn => [x, -z, y],
            Channel::Scale => [x, z, y],
        });
    }
    Ok(Some(Track { bone, channel, step: kind == "STEP", times, values }))
}

/// 曲線（每個時間點有進、值、出三組數字）改成取樣夠密的直線。
fn straighten(times: &[f32], values: &[f32], width: usize) -> (Vec<f32>, Vec<f32>) {
    let part = |key: usize, slot: usize| &values[(key * 3 + slot) * width..][..width];
    let (mut at, mut out) = (vec![times[0]], part(0, 1).to_vec());
    for (k, pair) in times.windows(2).enumerate() {
        let gap = pair[1] - pair[0];
        let steps = (gap * CURVE_FPS).ceil().clamp(1.0, 10_000.0) as usize;
        for s in 1..=steps {
            let f = s as f32 / steps as f32;
            let (f2, f3) = (f * f, f * f * f);
            let mix = [2.0 * f3 - 3.0 * f2 + 1.0, gap * (f3 - 2.0 * f2 + f), 3.0 * f2 - 2.0 * f3, gap * (f3 - f2)];
            let from = [part(k, 1), part(k, 2), part(k + 1, 1), part(k + 1, 0)];
            let next = pair[0] + gap * f;
            if at.last().is_some_and(|t| *t < next) {
                at.push(next);
                out.extend((0..width).map(|i| (0..4).map(|m| mix[m] * from[m][i]).sum::<f32>()));
            }
        }
    }
    (at, out)
}

/// 目前走到的節點：畫在哪裡、跟著哪根骨頭。
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub(super) world: [f64; 16],
    pub(super) bone: Option<u16>,
}

impl Spot {
    pub(super) fn root() -> Self {
        Self { world: DMat4::IDENTITY.to_cols_array(), bone: None }
    }

    pub(super) fn below(&self, figure: Option<&Figure>, index: usize, node: &Value) -> Self {
        let bone = figure.and_then(|f| f.bones.get(&index).copied());
        match (figure, bone) {
            (Some(f), Some(b)) => Self { world: f.shown[usize::from(b)].to_cols_array(), bone },
            _ => Self { world: mat_mul(&self.world, &node_matrix(node)), bone: self.bone },
        }
    }
}

/// 一個網格怎麼跟著骨架動。
pub(super) struct Worn {
    /// 頂點要用哪個矩陣換座標。
    pub(super) place: [f64; 16],
    skin: Skin,
    vertices: Option<Vec<VertexBones>>,
}

impl Worn {
    /// 比重要寫明是哪一份網格的。
    pub(super) fn skin(self, mesh: &str) -> Skin {
        let weights = self.vertices.map(|v| Weights::new(mesh.into(), &v));
        Skin { weights, ..self.skin }
    }
}

impl Figure {
    /// 這個網格跟著哪些骨頭；上面沒有骨頭時是 `None`。
    pub(super) fn skin(
        &self,
        (root, bin): (&Value, &[u8]),
        node: &Value,
        attrs: &Value,
        spot: &Spot,
        count: usize,
    ) -> Result<Option<Worn>, String> {
        let bound = get_usize(node, "skin").and_then(|s| self.skins.get(s)?.as_ref());
        let Some((bound, vertices)) = bound.zip(read_weights(root, bin, attrs, count)?) else {
            let rigid = |b: u16| Skin::rigid(b, ours(self.shown[usize::from(b)].inverse()));
            return Ok(spot.bone.map(|b| Worn { place: spot.world, skin: rigid(b), vertices: None }));
        };
        if vertices.iter().flatten().any(|(j, _)| usize::from(*j) >= bound.joints.len()) {
            return Err("GLB 的骨頭編號超出範圍".into());
        }
        let back = bound.place.inverse();
        let bones = bound.joints.iter().zip(&bound.binds).map(|(j, m)| (self.bones[j], short(ours(*m * back)))).collect();
        Ok(Some(Worn { place: bound.place.to_cols_array(), skin: Skin { bones, weights: None }, vertices: Some(vertices) }))
    }
}

/// 每個頂點比重最大的幾根骨頭；沒有這份資料時是 `None`。
fn read_weights(root: &Value, bin: &[u8], attrs: &Value, count: usize) -> Result<Option<Vec<VertexBones>>, String> {
    let mut all: Vec<Vec<(u16, f32)>> = vec![Vec::new(); count];
    for set in 0.. {
        let read = |name: &str| get_usize(attrs, &format!("{name}_{set}")).map(|a| read_accessor_f32(root, bin, a, 4)).transpose();
        let (Some(joints), Some(weights)) = (read("JOINTS")?, read("WEIGHTS")?) else { break };
        if joints.len() != count * 4 || weights.len() != count * 4 {
            return Err("GLB 的骨頭比重和頂點數量不符".into());
        }
        let pairs = joints.chunks_exact(4).zip(weights.chunks_exact(4));
        for (vertex, (j, w)) in all.iter_mut().zip(pairs) {
            vertex.extend(j.iter().zip(w).filter(|(_, w)| **w > 0.0).map(|(j, w)| (*j as u16, *w)));
        }
    }
    if all.iter().all(Vec::is_empty) {
        return Ok(None);
    }
    Ok(Some(all.into_iter().map(strongest).collect()))
}

fn strongest(mut all: Vec<(u16, f32)>) -> VertexBones {
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.truncate(VERTEX_BONES);
    let sum: f32 = all.iter().map(|(_, w)| w).sum();
    // 沒有比重的頂點跟著第一根，才不會縮到原點
    std::array::from_fn(|k| match all.get(k) {
        Some((j, w)) => (*j, w / sum),
        None => (0, if k == 0 { 1.0 } else { 0.0 }),
    })
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
