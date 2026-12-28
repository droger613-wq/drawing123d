//! 做完積木的複製、發射與刪除。匯出的 HTML 對應 `tools/glb-viewer/src/copies.js`，算法要一致。

use crate::copies::{Copies, CopyPart, called, muzzle};
use crate::names::chain;
use crate::physics::PlayPhysics;
use geom::anim::eval::Poses;
use geom::anim::{AnimScene, AnimTarget};
use glam::{DMat4, DVec3};
use logic_run::Spawn;

/// 一個方框（最小, 最大）。
type Bounds = (DVec3, DVec3);

/// 物件的一塊形狀。
pub struct Shape {
    pub target: AnimTarget,
    /// 一開始的位置。
    pub rest: DMat4,
    /// 在它自己座標裡的外框；還不知道時是 `None`。
    pub bounds: Option<Bounds>,
}

/// 要複製或刪除的場景。
pub struct Spawner<'a> {
    pub scene: &'a AnimScene,
    pub shapes: &'a [Shape],
    /// 上一幀畫出來的姿態。
    pub poses: Option<&'a Poses>,
    pub copies: &'a mut Copies,
    pub physics: Option<&'a mut PlayPhysics>,
}

struct Order<'a> {
    uid: &'a str,
    object: &'a str,
    at: &'a str,
    offset: [f64; 3],
    shoot: Option<f64>,
}

impl Spawner<'_> {
    /// `aim` 是從某個物件往鏡頭方向射時的（眼睛, 方向），見 `Director::aim`。
    pub fn run(&mut self, orders: &[Spawn], aim: impl Fn(&str) -> (Option<DVec3>, DVec3)) {
        for order in orders {
            match order {
                Spawn::Spawn { id, object, at, offset, shoot } => {
                    self.spawn(&Order { uid: id, object, at, offset: *offset, shoot: *shoot }, &aim);
                }
                Spawn::Delete { object } => self.delete(object),
            }
        }
        self.copies.list.retain(|c| !c.dead);
    }

    fn spawn(&mut self, order: &Order, aim: &impl Fn(&str) -> (Option<DVec3>, DVec3)) {
        let Some((lo, hi)) = self.rest_bounds(order.object) else { return };
        let Some(near) = self.now_bounds(order.at) else { return };
        let (from, mut to) = ((lo + hi) * 0.5, (near.0 + near.1) * 0.5 + DVec3::from(order.offset));
        let mut velocity = None;
        if let Some(speed) = order.shoot {
            let (eye, dir) = aim(order.at);
            to = muzzle(eye.unwrap_or(to), dir, near, (hi - lo) * 0.5);
            velocity = Some((dir * speed).to_array());
        }
        let delta = to - from;
        let named = self.shapes.iter().map(|s| (s, chain(self.scene, &s.target, None)));
        let parts: Vec<_> = named.filter(|(_, names)| names.iter().any(|n| n == order.object)).collect();
        let many = parts.len() > 1;
        for (k, (shape, chained)) in parts.into_iter().enumerate() {
            let id = if many { format!("{}/{k}", order.uid) } else { order.uid.to_owned() };
            let mut names = vec![id.clone()];
            if many {
                names.push(order.uid.to_owned());
            }
            names.extend(chained);
            if let Some(physics) = &mut self.physics {
                physics.spawn(&id, &shape.target, names.clone(), delta.to_array());
                if let Some(v) = velocity {
                    physics.launch(&id, v);
                }
            }
            let world = DMat4::from_translation(delta) * shape.rest;
            let source = shape.target.clone();
            self.copies.list.push(CopyPart { uid: order.uid.to_owned(), id, source, names, world, dead: false });
        }
    }

    /// 拿掉叫這個名字的複製品與原物件。
    fn delete(&mut self, object: &str) {
        for c in self.copies.list.iter_mut().filter(|c| c.uid == object || called(&c.names, object)) {
            c.dead = true;
            if let Some(physics) = &mut self.physics {
                physics.remove(&c.id);
            }
        }
        let mine = |t: &&AnimTarget| called(&chain(self.scene, t, None), object);
        self.copies.gone.extend(self.scene.nodes.keys().filter(mine).cloned());
    }

    /// 現在的外框，藏起來或這一幀剛刪掉的也算；原物件的名字不含它的複製品。
    fn now_bounds(&self, name: &str) -> Option<Bounds> {
        self.bounds_of(|shape, names| {
            if name.starts_with('@') {
                let mine = self.copies.list.iter().filter(|c| c.source == shape.target && c.names.iter().any(|n| n == name));
                return mine.map(|c| c.world).collect();
            }
            if !called(names, name) {
                return Vec::new();
            }
            let now = self.poses.and_then(|p| p.world(self.scene, &shape.target));
            vec![now.map_or(shape.rest, |m| DMat4::from_cols_array(&m))]
        })
    }

    /// 一開始的外框，和現在在哪裡無關。
    fn rest_bounds(&self, name: &str) -> Option<Bounds> {
        self.bounds_of(|shape, names| if names.iter().any(|n| n == name) { vec![shape.rest] } else { Vec::new() })
    }

    /// `places` 說每一塊要算在哪些位置。
    fn bounds_of(&self, places: impl Fn(&Shape, &[String]) -> Vec<DMat4>) -> Option<Bounds> {
        let mut out = None;
        for shape in self.shapes {
            for world in places(shape, &chain(self.scene, &shape.target, None)) {
                grow(&mut out, shape.bounds, world);
            }
        }
        out
    }
}

fn grow(out: &mut Option<Bounds>, bounds: Option<Bounds>, world: DMat4) {
    let Some((min, max)) = bounds else { return };
    for i in 0..8 {
        let c = |k: usize| if i >> k & 1 == 0 { min[k] } else { max[k] };
        let p = world.transform_point3(DVec3::new(c(0), c(1), c(2)));
        let (lo, hi) = out.get_or_insert((p, p));
        (*lo, *hi) = (lo.min(p), hi.max(p));
    }
}

impl Copies {
    /// 物理走完一步後，跟到新的位置。
    pub fn follow(&mut self, physics: &PlayPhysics) {
        for c in &mut self.list {
            if let Some(world) = physics.copy_world(&c.id) {
                c.world = DMat4::from_cols_array(&world);
            }
        }
    }
}
