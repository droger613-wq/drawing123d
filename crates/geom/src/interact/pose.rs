//! 由節點的目前值算出每個物件的姿態。

use super::model::{AXES, InteractNode, InteractSetup, Values};
use crate::Vec3;
use crate::anim::eval::Poses;
use crate::anim::math::{self, IDENTITY, M4};
use crate::anim::{AnimScene, AnimTarget};
use std::collections::HashMap;

/// 承載關係最多走幾層，避免壞資料繞圈。
const MAX_CHAIN: usize = 256;

const UNIT: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// 物件 → 在上一層座標裡的局部矩陣。
pub type Locals = HashMap<AnimTarget, M4>;

/// 物件 → 照其他設定算好之後，再整個平移多少（世界座標，mm）。
pub type Shifts = HashMap<AnimTarget, Vec3>;

fn rotation(axis: usize, deg: f64) -> M4 {
    math::quat_to_mat(math::quat_from_axis_angle(UNIT[axis], deg.to_radians()))
}

/// 自由度的值對應的位移與旋轉：先平移，再依 X、Y、Z 旋轉。
pub fn joint(v: &[f64; AXES]) -> M4 {
    let rot = math::mul3(&rotation(0, v[3]), &rotation(1, v[4]), &rotation(2, v[5]));
    math::mul(&math::translation([v[0], v[1], v[2]]), &rot)
}

/// 第 `axis` 個自由度在世界座標的（通過的點, 單位方向），`base` 是節點歸零時的座標系。
pub fn joint_axis(base: &M4, v: &[f64; AXES], axis: usize) -> (Vec3, Vec3) {
    let origin = math::transform_point(base, [v[0], v[1], v[2]]);
    let dir = match axis {
        0..=3 => UNIT[axis % 3],
        4 => math::transform_vector(&rotation(0, v[3]), UNIT[1]),
        _ => math::transform_vector(&math::mul(&rotation(0, v[3]), &rotation(1, v[4])), UNIT[2]),
    };
    (origin, math::transform_vector(base, dir))
}

fn value_of(node: &InteractNode, values: &Values) -> [f64; AXES] {
    values.get(&node.id).copied().unwrap_or(node.value)
}

/// 節點座標系在模型目前位置的世界矩陣。
fn rest_frame(scene: &AnimScene, node: &InteractNode) -> Option<M4> {
    let world = scene.rest_world(&node.target)?;
    let mut out = math::mul(&math::rigid_frame(&world), &math::quat_to_mat(math::quat_normalize(node.q)));
    let p = math::transform_point(&world, node.p);
    out[12..15].copy_from_slice(&p);
    Some(out)
}

/// 節點歸零時的世界座標系，承載的物件在模型位置。
fn rest_base(scene: &AnimScene, node: &InteractNode) -> Option<M4> {
    if node.track.is_some() {
        return match &node.attach {
            Some(source) => Some(math::rigid_frame(&scene.rest_world(source)?)),
            None => Some(IDENTITY),
        };
    }
    Some(math::mul(&rest_frame(scene, node)?, &math::inverse(&joint(&node.value))?))
}

impl InteractNode {
    /// 值對應的位移與旋轉，相對於節點歸零時的座標系。
    pub fn joint(&self, v: &[f64; AXES]) -> M4 {
        self.track.as_ref().map_or_else(|| joint(v), |t| t.joint(v))
    }
}

/// 把節點放到世界座標系 `frame`（正交、不含縮放）；物件不存在或壓扁時回 `false`。
pub fn place(scene: &AnimScene, node: &mut InteractNode, frame: &M4) -> bool {
    let Some(world) = scene.rest_world(&node.target) else { return false };
    let Some(inv) = math::inverse(&world) else { return false };
    let body = math::mat_to_quat(&math::rigid_frame(&world));
    node.p = math::transform_point(&inv, math::origin(frame));
    node.q = math::quat_normalize(math::quat_mul(math::quat_conj(body), math::mat_to_quat(frame)));
    true
}

/// `target` 直接跟著哪個物件動：有節點且指定了「接在」就用它，否則是場景的上一層。
fn carrier(scene: &AnimScene, setup: &InteractSetup, target: &AnimTarget) -> Option<AnimTarget> {
    let attach = setup.node_for(target).and_then(|n| n.attach.clone());
    match attach {
        Some(a) if scene.nodes.contains_key(&a) => Some(a),
        _ => scene.nodes.get(target).and_then(|n| n.parent.clone()),
    }
}

struct Solver<'a> {
    scene: &'a AnimScene,
    setup: &'a InteractSetup,
    values: &'a Values,
    fixed: &'a Locals,
    shifts: &'a Shifts,
    memo: HashMap<AnimTarget, Option<M4>>,
}

impl<'a> Solver<'a> {
    fn new(scene: &'a AnimScene, setup: &'a InteractSetup, values: &'a Values, fixed: &'a Locals, shifts: &'a Shifts) -> Self {
        Self { scene, setup, values, fixed, shifts, memo: HashMap::new() }
    }

    fn world(&mut self, target: &AnimTarget, depth: usize) -> Option<M4> {
        if let Some(done) = self.memo.get(target) {
            return *done;
        }
        if depth > MAX_CHAIN {
            return None;
        }
        let out = self.compute(target, depth).map(|w| self.shifted(target, w));
        self.memo.insert(target.clone(), out);
        out
    }

    fn shifted(&self, target: &AnimTarget, world: M4) -> M4 {
        self.shifts.get(target).map_or(world, |by| math::mul(&math::translation(*by), &world))
    }

    fn compute(&mut self, target: &AnimTarget, depth: usize) -> Option<M4> {
        if let Some(local) = self.fixed.get(target) {
            return match &self.scene.nodes.get(target)?.parent {
                Some(p) => Some(math::mul(&self.world(p, depth + 1)?, local)),
                None => Some(*local),
            };
        }
        let rest = self.scene.rest_world(target)?;
        let moved = self.carrier_delta(target, depth)?;
        let Some(node) = self.setup.node_for(target) else {
            return Some(math::mul(&moved, &rest));
        };
        let base = rest_base(self.scene, node)?;
        let now = math::mul(&base, &node.joint(&value_of(node, self.values)));
        let before = math::mul(&base, &node.joint(&node.value));
        let own = math::mul(&now, &math::inverse(&before)?);
        Some(math::mul3(&moved, &own, &rest))
    }

    /// 承載的物件從模型位置移動了多少（世界座標）。
    fn carrier_delta(&mut self, target: &AnimTarget, depth: usize) -> Option<M4> {
        let Some(c) = carrier(self.scene, self.setup, target) else {
            return Some(IDENTITY);
        };
        let posed = self.world(&c, depth + 1)?;
        let rest = self.scene.rest_world(&c)?;
        if posed == rest {
            return Some(IDENTITY);
        }
        Some(math::mul(&posed, &math::inverse(&rest)?))
    }
}

/// 各節點在 `values` 下的姿態；沒動到的物件不列入。
pub fn evaluate(scene: &AnimScene, setup: &InteractSetup, values: &Values) -> Poses {
    evaluate_with(scene, setup, values, &Locals::new())
}

/// 同 [`evaluate`]，`fixed` 裡的物件改照指定的姿態（例如動畫段落），接在它們上面的跟著動。
pub fn evaluate_with(scene: &AnimScene, setup: &InteractSetup, values: &Values, fixed: &Locals) -> Poses {
    evaluate_shifted(scene, setup, values, fixed, &Shifts::new())
}

/// 同 [`evaluate_with`]，`shifts` 裡的物件再平移一段，接在它們上面的跟著動。
pub fn evaluate_shifted(scene: &AnimScene, setup: &InteractSetup, values: &Values, fixed: &Locals, shifts: &Shifts) -> Poses {
    let mut solver = Solver::new(scene, setup, values, fixed, shifts);
    let mut out = Poses { local: fixed.clone() };
    let nodes = setup.nodes.iter().map(|n| &n.target).filter(|t| !fixed.contains_key(*t) && !shifts.contains_key(*t));
    for target in nodes.chain(shifts.keys()) {
        let Some(info) = scene.nodes.get(target) else { continue };
        let Some(world) = solver.world(target, 0) else { continue };
        let parent = match &info.parent {
            Some(p) => solver.world(p, 0).and_then(|w| math::inverse(&w)),
            None => Some(IDENTITY),
        };
        let Some(parent) = parent else { continue };
        let local = math::mul(&parent, &world);
        if math::is_finite(&local) && (shifts.contains_key(target) || math::max_abs_diff(&local, &info.rest_local) > 1e-9) {
            out.local.insert(target.clone(), local);
        }
    }
    out
}

/// 節點歸零時的世界座標系（已跟著承載的物件移動）。
pub fn node_base(scene: &AnimScene, setup: &InteractSetup, values: &Values, node: &InteractNode) -> Option<M4> {
    node_base_with(scene, setup, values, node, &Locals::new(), &Shifts::new())
}

/// 同 [`node_base`]，承載的物件可能照 `fixed` 的姿態，或照 `shifts` 平移過。
pub fn node_base_with(
    scene: &AnimScene,
    setup: &InteractSetup,
    values: &Values,
    node: &InteractNode,
    fixed: &Locals,
    shifts: &Shifts,
) -> Option<M4> {
    let mut solver = Solver::new(scene, setup, values, fixed, shifts);
    let moved = solver.carrier_delta(&node.target, 0)?;
    Some(solver.shifted(&node.target, math::mul(&moved, &rest_base(scene, node)?)))
}

/// 節點目前的世界座標系。
pub fn node_frame(scene: &AnimScene, setup: &InteractSetup, values: &Values, node: &InteractNode) -> Option<M4> {
    Some(math::mul(&node_base(scene, setup, values, node)?, &node.joint(&value_of(node, values))))
}

/// 拖 `leaf` 時會動的節點：由自己往承載的物件找，第一個有開放自由度的。
/// 門把固定在門上時，拖門把就會開門。
pub fn draggable_node<'a>(scene: &AnimScene, setup: &'a InteractSetup, leaf: &AnimTarget) -> Option<&'a InteractNode> {
    let mut cur = Some(leaf.clone());
    for _ in 0..MAX_CHAIN {
        let t = cur?;
        if let Some(n) = setup.node_for(&t).filter(|n| n.movable()) {
            return Some(n);
        }
        cur = carrier(scene, setup, &t);
    }
    None
}

impl InteractSetup {
    /// 「接在」的物件必須存在，而且不能繞一圈接回自己。
    pub fn check_attach(&self, scene: &AnimScene) -> Result<(), String> {
        for n in &self.nodes {
            if n.attach.as_ref().is_some_and(|a| !scene.nodes.contains_key(a)) {
                return Err("找不到要接上的物件".into());
            }
            let mut cur = carrier(scene, self, &n.target);
            for _ in 0..MAX_CHAIN {
                match cur {
                    None => break,
                    Some(c) if c == n.target => {
                        return Err("不能接在會跟著自己動的物件上".into());
                    }
                    Some(c) => cur = carrier(scene, self, &c),
                }
            }
        }
        Ok(())
    }
}
