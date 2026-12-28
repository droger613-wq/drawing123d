//! 邊跑邊算的物理：每幀推進一小段，途中可以推、拖、改重力或換成固定。
//!
//! 每一步的計算和 [`simulate`](super::simulate) 共用同一段，中途不介入時兩邊結果相同。
//! 步長固定、與畫面更新率無關；不滿一步的時間留到下一幀。
//! 介面用 mm、秒與世界矩陣，物件以建立時的順序編號。

use super::{
    MM, PhysBody, PhysBodyKind, PhysJoint, PhysSettings, Scene, SimWorld, body_density, normalized_bounce_dirs, pose_m,
    validate_settings, vec_m,
};
use crate::{ShapeMode, decompose, parry_quat};
use glam::DVec3;
use rapier3d_f64::dynamics::{IntegrationParameters, RigidBody, RigidBodyActivation, RigidBodyType};
use rapier3d_f64::geometry::{ActiveCollisionTypes, ColliderBuilder, ColliderHandle, ContactPair, SharedShape};
use rapier3d_f64::math::{Pose, Vector};
use std::collections::{BTreeMap, HashMap};

/// 一次最多推進這麼多秒；畫面停頓過久時不追趕，免得越跑越慢。
const MAX_ADVANCE: f64 = 0.1;
/// 離開這麼多秒才算分開；彈跳與滾動時接觸會斷斷續續。
const APART_SECS: f64 = 0.05;

/// 碰到的對象。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Touch {
    Ground,
    Body(usize),
}

pub struct Live {
    pub(super) scene: Scene,
    pub(super) bodies: Vec<PhysBody>,
    /// 一開始的角色；放開或還原時用。
    first_kinds: Vec<PhysBodyKind>,
    index: HashMap<ColliderHandle, usize>,
    /// 還沒走到的目標姿態。
    targets: Vec<Option<[f64; 16]>>,
    /// 接觸中的一對（編號小的在前）與最後一次碰到的步數。
    touching: BTreeMap<(usize, Touch), u64>,
    /// 到這一步為止的接觸是擺放造成的，不算碰到。
    placed: Vec<u64>,
    params: IntegrationParameters,
    gravity: Vector,
    rest: f64,
    step: u64,
}

impl Live {
    /// `settings` 只用重力、步長與地面；時長與取樣間隔不影響。
    pub fn new(bodies: Vec<PhysBody>, joints: &[PhysJoint], settings: &PhysSettings) -> Result<Self, String> {
        validate_settings(&bodies, settings)?;
        let mut scene = Scene::build(&bodies, joints, settings.ground_height_mm)?;
        // 預設不算「被帶著走的」與固定物件的接觸，門碰到牆才偵測得到
        let kinds = ActiveCollisionTypes::default()
            | ActiveCollisionTypes::KINEMATIC_FIXED
            | ActiveCollisionTypes::KINEMATIC_KINEMATIC;
        for h in &scene.colliders {
            scene.world.collider_set[*h].set_active_collision_types(kinds);
        }
        Ok(Self {
            first_kinds: bodies.iter().map(|b| b.kind).collect(),
            index: scene.colliders.iter().enumerate().map(|(i, h)| (*h, i)).collect(),
            targets: vec![None; bodies.len()],
            touching: BTreeMap::new(),
            placed: vec![1; bodies.len()],
            params: IntegrationParameters { dt: settings.dt, ..Default::default() },
            gravity: vec_m(settings.gravity_mm_s2),
            rest: 0.0,
            step: 0,
            scene,
            bodies,
        })
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// 推進 `dt` 秒，回傳途中剛碰到的每一對。一開始就靠在一起的不算。
    pub fn advance(&mut self, dt: f64) -> Vec<(usize, Touch)> {
        self.rest += if dt.is_finite() { dt.clamp(0.0, MAX_ADVANCE) } else { 0.0 };
        // 容許誤差：每幀剛好一步時不能因為捨入少走
        let steps = (self.rest / self.params.dt + 1e-6).floor() as usize;
        self.rest = (self.rest - steps as f64 * self.params.dt).max(0.0);
        if steps == 0 {
            return Vec::new();
        }
        let moves = self.moves();
        let mut hits = Vec::new();
        for k in 1..=steps {
            for (i, from, to) in &moves {
                let pose = if k == steps { *to } else { between(from, to, k as f64 / steps as f64) };
                self.body_mut(*i).set_next_kinematic_position(pose);
            }
            self.scene.tick(&self.bodies, self.gravity, &self.params);
            self.step += 1;
            self.collect(&mut hits);
        }
        hits
    }

    /// 這一幀要移動的物件：編號、目前姿態、目標姿態。
    fn moves(&mut self) -> Vec<(usize, Pose, Pose)> {
        let targets = self.targets.iter_mut().enumerate();
        let taken: Vec<_> = targets.filter_map(|(i, t)| t.take().map(|t| (i, t))).collect();
        taken.into_iter().map(|(i, t)| (i, *self.body(i).position(), pose_m(&t).0)).collect()
    }

    fn collect(&mut self, hits: &mut Vec<(usize, Touch)>) {
        let apart = (APART_SECS / self.params.dt).ceil() as u64;
        let pairs = self.scene.world.narrow_phase.contact_pairs();
        let real: Vec<_> = pairs.filter(|p| self.scene.world.really_touching(p, self.params.dt)).filter_map(|p| self.key(p)).collect();
        for key in real {
            let last = self.touching.insert(key, self.step);
            let placed = |i: usize| self.step <= self.placed[i];
            let old = placed(key.0) || matches!(key.1, Touch::Body(j) if placed(j));
            if last.is_none() && !old {
                hits.push(key);
            }
        }
        let now = self.step;
        self.touching.retain(|_, last| now - *last <= apart);
    }

    fn key(&self, pair: &ContactPair) -> Option<(usize, Touch)> {
        match (self.index.get(&pair.collider1), self.index.get(&pair.collider2)) {
            (Some(a), Some(b)) => Some((*a.min(b), Touch::Body(*a.max(b)))),
            (Some(a), None) | (None, Some(a)) => Some((*a, Touch::Ground)),
            (None, None) => None,
        }
    }

    pub fn touching(&self, i: usize, other: Touch) -> bool {
        let key = match other {
            Touch::Body(j) => (i.min(j), Touch::Body(i.max(j))),
            Touch::Ground => (i, other),
        };
        self.touching.contains_key(&key)
    }

    /// 目前的世界矩陣（mm，含原本的縮放）。
    pub fn world(&self, i: usize) -> [f64; 16] {
        super::world_mm(self.body(i).position(), self.scene.scales[i])
    }

    /// 速度（mm/s，世界座標）。
    pub fn velocity(&self, i: usize) -> [f64; 3] {
        let v = self.body(i).linvel();
        [v.x / MM, v.y / MM, v.z / MM]
    }

    pub fn kind(&self, i: usize) -> PhysBodyKind {
        self.bodies[i].kind
    }

    /// 改由外面移動（手拖、節點、動畫）：下一次推進時走到 `world`，沿路推開碰到的物件。
    pub fn carry(&mut self, i: usize, world: &[f64; 16]) {
        if self.bodies[i].kind != PhysBodyKind::Kinematic {
            // 換不成凸形時照用原來的網格，只是偵測不到碰牆
            let _ = self.make_convex(i);
            self.apply_kind(i, PhysBodyKind::Kinematic);
        }
        self.targets[i] = Some(*world);
    }

    /// 直接放到 `world`，不經過中間；物理停著時移動物件用。
    pub fn place(&mut self, i: usize, world: &[f64; 16]) {
        self.carry(i, world);
        self.targets[i] = None;
        self.placed[i] = self.step + 1;
        self.body_mut(i).set_position(pose_m(world).0, true);
    }

    /// 之後可能會動的固定物件先備好形狀；凹的要拆解，途中才做畫面會停頓。
    pub fn prepare(&mut self, i: usize) {
        let shape = self.bodies[i].shape.clone();
        if shape.mode == ShapeMode::Mesh {
            // 做不出來時照舊，真的要動時再回報
            let _ = self.scene.world.shapes.get(&shape.with_mode(ShapeMode::Convex), self.scene.scales[i] * MM);
        }
    }

    /// 隱藏的物件不和其他東西相碰，也停在原處。
    pub fn set_present(&mut self, i: usize, on: bool) {
        self.body_mut(i).set_enabled(on);
        self.placed[i] = self.step + 1;
        self.touching.retain(|(a, b), _| *a != i && *b != Touch::Body(i));
    }

    /// 放開，回到原來的角色；會掉落的物件帶著放開當下的速度。
    pub fn release(&mut self, i: usize) {
        if self.bodies[i].kind == PhysBodyKind::Kinematic {
            self.targets[i] = None;
            self.apply_kind(i, self.first_kinds[i]);
        }
    }

    /// 換成固定或會動。改成會動時需要密度或質量。
    pub fn set_kind(&mut self, i: usize, kind: PhysBodyKind) -> Result<(), String> {
        let density = body_density(i, &PhysBody { kind, ..self.bodies[i].clone() }, self.scene.scales[i])?;
        if matches!(kind, PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit) {
            self.make_convex(i)?;
            let handle = self.scene.colliders[i];
            let collider = &mut self.scene.world.collider_set[handle];
            match &self.scene.wheels[i] {
                Some(fit) => fit.weigh(collider, density),
                None => collider.set_density(density),
            }
        }
        self.targets[i] = None;
        self.first_kinds[i] = kind;
        self.apply_kind(i, kind);
        self.scene.bounce_dirs[i] = normalized_bounce_dirs(std::slice::from_ref(&self.bodies[i]))?.remove(0);
        Ok(())
    }

    /// 照 `src` 現在的角色與形狀再放一個，位置是它一開始的位置加上 `offset`（mm）。
    /// `slot` 是之前拿掉的同款物件，拿來重用。回傳編號。
    pub fn spawn(&mut self, src: usize, offset: [f64; 3], slot: Option<usize>) -> Result<usize, String> {
        let mut body = self.bodies[src].clone();
        body.kind = self.first_kinds[src];
        (0..3).for_each(|k| body.world[12 + k] += offset[k]);
        let i = match slot {
            Some(i) => {
                self.first_kinds[i] = body.kind;
                self.bodies[i] = body;
                i
            }
            None => self.add(body, src)?,
        };
        let shape = self.scene.world.collider_set[self.scene.colliders[src]].shared_shape().clone();
        let density = body_density(i, &self.bodies[i], self.scene.scales[i])?;
        self.reshape(i, shape);
        let world = &mut self.scene.world;
        let collider = &mut world.collider_set[self.scene.colliders[i]];
        if matches!(self.bodies[i].kind, PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit) {
            match &self.scene.wheels[i] {
                Some(fit) => fit.weigh(collider, density),
                None => collider.set_density(density),
            }
            world.rb_set[self.scene.handles[i]].recompute_mass_properties_from_colliders(&world.collider_set);
        }
        self.put_back(i);
        self.set_present(i, true);
        Ok(i)
    }

    fn add(&mut self, body: PhysBody, src: usize) -> Result<usize, String> {
        let i = self.bodies.len();
        let (handle, collider, scale) = self.scene.world.add_body(i, &body)?;
        let kinds = ActiveCollisionTypes::default()
            | ActiveCollisionTypes::KINEMATIC_FIXED
            | ActiveCollisionTypes::KINEMATIC_KINEMATIC;
        self.scene.world.collider_set[collider].set_active_collision_types(kinds);
        self.scene.handles.push(handle);
        self.scene.colliders.push(collider);
        self.scene.scales.push(scale);
        self.scene.bounce_dirs.push(self.scene.bounce_dirs[src]);
        self.scene.wheels.push(self.scene.wheels[src].clone());
        self.scene.awake.push(false);
        self.scene.ground_contact.push(false);
        self.index.insert(collider, i);
        self.targets.push(None);
        self.placed.push(self.step + 1);
        self.first_kinds.push(body.kind);
        self.bodies.push(body);
        Ok(i)
    }

    /// 射出去：一定會動，而且一出來就碰到的也算碰到。
    pub fn launch(&mut self, i: usize, v: [f64; 3]) -> Result<(), String> {
        self.set_kind(i, PhysBodyKind::Dynamic)?;
        self.set_velocity(i, v);
        self.placed[i] = 0;
        Ok(())
    }

    /// 用來走路：永遠站直，也不會被牆或地面的摩擦力黏住。
    pub fn walk(&mut self, i: usize) {
        let handle = self.scene.colliders[i];
        self.scene.world.collider_set[handle].set_friction(0.0);
        let rb = self.body_mut(i);
        rb.lock_rotations(true, true);
        rb.set_angvel(Vector::ZERO, true);
    }

    /// 加上一個速度（mm/s），和物件多重無關。固定或正被帶著走的推不動，回 `false`。
    pub fn push(&mut self, i: usize, by: [f64; 3]) -> bool {
        let v = self.velocity(i);
        self.set_velocity(i, [v[0] + by[0], v[1] + by[1], v[2] + by[2]])
    }

    pub fn set_velocity(&mut self, i: usize, v: [f64; 3]) -> bool {
        let movable = matches!(self.bodies[i].kind, PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit);
        if !movable || !v.iter().all(|x| x.is_finite()) {
            return false;
        }
        self.scene.awake[i] = true;
        let rb = self.body_mut(i);
        rb.set_gravity_scale(1.0, true);
        rb.set_linvel(vec_m(v), true);
        true
    }

    /// 重力（mm/s²）。靜止睡著的物件也會叫醒。
    pub fn set_gravity(&mut self, g: [f64; 3]) {
        if !g.iter().all(|x| x.is_finite()) {
            return;
        }
        self.gravity = vec_m(g);
        for (_, rb) in self.scene.world.rb_set.iter_mut().filter(|(_, rb)| rb.is_dynamic()) {
            rb.wake_up(true);
        }
    }

    /// 放回一開始的位置與角色，速度也還原。`set_kind` 改過的角色保留。
    pub fn put_back(&mut self, i: usize) {
        self.targets[i] = None;
        let pose = pose_m(&self.bodies[i].world).0;
        self.apply_kind(i, self.first_kinds[i]);
        let (kind, linvel, w) = (self.bodies[i].kind, self.bodies[i].linvel, self.bodies[i].angvel);
        self.scene.awake[i] = false;
        self.scene.ground_contact[i] = false;
        // 等著被碰的物件，速度要到被碰到時才加上
        let moving = kind == PhysBodyKind::Dynamic;
        let rb = self.body_mut(i);
        rb.set_gravity_scale(if kind == PhysBodyKind::WakeOnHit { 0.0 } else { 1.0 }, true);
        rb.set_position(pose, true);
        rb.set_linvel(if moving { vec_m(linvel) } else { Vector::ZERO }, true);
        rb.set_angvel(if moving { Vector::new(w[0], w[1], w[2]) } else { Vector::ZERO }, true);
        self.placed[i] = self.step + 1;
        self.touching.retain(|(a, b), _| *a != i && *b != Touch::Body(i));
    }

    fn body(&self, i: usize) -> &RigidBody {
        &self.scene.world.rb_set[self.scene.handles[i]]
    }

    fn body_mut(&mut self, i: usize) -> &mut RigidBody {
        &mut self.scene.world.rb_set[self.scene.handles[i]]
    }

    fn apply_kind(&mut self, i: usize, kind: PhysBodyKind) {
        self.bodies[i].kind = kind;
        let asleep = kind == PhysBodyKind::WakeOnHit && !self.scene.awake[i];
        let rb = self.body_mut(i);
        let status = match kind {
            PhysBodyKind::Fixed => RigidBodyType::Fixed,
            PhysBodyKind::Kinematic => RigidBodyType::KinematicPositionBased,
            PhysBodyKind::Dynamic | PhysBodyKind::WakeOnHit => RigidBodyType::Dynamic,
        };
        rb.set_body_type(status, true);
        rb.enable_ccd(status == RigidBodyType::Dynamic);
        rb.set_gravity_scale(if asleep { 0.0 } else { 1.0 }, true);
        // 等著被碰的物件不能睡，否則漏掉輕碰
        let wait = kind == PhysBodyKind::WakeOnHit;
        *rb.activation_mut() = if wait { RigidBodyActivation::cannot_sleep() } else { RigidBodyActivation::active() };
    }

    /// 固定物件用三角網格，沒有體積，也測不到兩個網格相碰；第一次要動時換成凸形。
    fn make_convex(&mut self, i: usize) -> Result<(), String> {
        if self.bodies[i].shape.mode != ShapeMode::Mesh {
            return Ok(());
        }
        // 一開始就會動的，建立時已經是凸形
        if self.bodies[i].kind == PhysBodyKind::Fixed {
            let shape = self.bodies[i].shape.clone().with_mode(ShapeMode::Convex);
            let made = match &self.scene.wheels[i] {
                Some(fit) => fit.shape.clone(),
                None => self.scene.world.shapes.get(&shape, self.scene.scales[i] * MM).map_err(|e| format!("物件 {i} 碰撞形狀建立失敗：{e}"))?,
            };
            self.reshape(i, made);
            let world = &mut self.scene.world;
            // 網格沒有體積，重心要現在就更新，下一步才不會算錯
            world.rb_set[self.scene.handles[i]].recompute_mass_properties_from_colliders(&world.collider_set);
        }
        self.bodies[i].shape.mode = ShapeMode::Convex;
        Ok(())
    }

    /// 換形狀。引擎只在接上碰撞體時算防穿牆要用的厚度，所以整個重做，不能只換形狀。
    fn reshape(&mut self, i: usize, shape: SharedShape) {
        let world = &mut self.scene.world;
        let SimWorld { collider_set, islands, rb_set, soft_bodies, .. } = world;
        let Some(old) = collider_set.remove(self.scene.colliders[i], islands, rb_set, soft_bodies, false) else { return };
        let mut new = ColliderBuilder::new(shape)
            .friction(old.friction())
            .restitution(old.restitution())
            .density(old.density())
            .active_hooks(old.active_hooks())
            .active_collision_types(old.active_collision_types());
        if let Some(at) = old.position_wrt_parent() {
            new = new.position(*at);
        }
        let handle = world.collider_set.insert_with_parent(new.build(), self.scene.handles[i], &mut world.rb_set);
        let rb = &mut world.rb_set[self.scene.handles[i]];
        if !rb.is_enabled() {
            // 隱藏中的再關一次，新的碰撞體才會跟著關掉
            rb.set_enabled(true);
            rb.set_enabled(false);
        }
        self.index.remove(&self.scene.colliders[i]);
        self.index.insert(handle, i);
        self.scene.colliders[i] = handle;
    }
}

/// 兩個姿態之間：位置直線、方向轉最近的一邊。
fn between(a: &Pose, b: &Pose, u: f64) -> Pose {
    let at = |p: &Pose| super::world_mm(p, DVec3::ONE);
    let ((pa, qa, _), (pb, qb, _)) = (decompose(&at(a)), decompose(&at(b)));
    let p = pa.lerp(pb, u) * MM;
    Pose::from_parts(Vector::new(p.x, p.y, p.z), parry_quat(qa.slerp(qb, u).normalize()))
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
