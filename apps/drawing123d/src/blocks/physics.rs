//! 試玩中的物理：照積木的指令開始、推動、放回，並回報碰撞與速度。
//!
//! 節點、動畫與手拖決定「帶著走的位置」；那個位置在變的物件由它帶著走，
//! 不變時交給物理。物件已經被撞開時，之後的移動接在目前的位置上，不會跳回去。

use automation::physics::live::{Live, LiveDoc, PhysBodyKind, Touch, live_doc, may_move};
use doc::Doc;
use geom::anim::eval::Poses;
use geom::anim::math::{self, M4};
use geom::anim::{AnimScene, AnimTarget};
use logic_run::{Event, Physics, Sensed};
use play::copies::called;
use play::names::chain;
use serde_json::Value;
use std::collections::HashSet;

/// 地球重力（mm/s²）。
const EARTH: f64 = 9810.0;
/// 差這麼多以內算沒移動。
const STILL: f64 = 1e-7;
/// 回原位途中停住這麼多秒就不再等；節點可能被別的積木接手。
const HOME_WAIT: f64 = 0.2;

struct Body {
    target: AnimTarget,
    /// 物件與它外層的群組在積木裡的寫法。
    names: Vec<String>,
    /// 模型裡的位置。
    rest: M4,
    /// 物理只有位置、方向與縮放；物件有斜切時用這個補回來。
    shear: M4,
    /// 節點、動畫與手拖決定的位置。
    driven: M4,
    carry: Option<Carry>,
    hidden: bool,
    /// 複製品記著照哪一塊做的。
    copy: Option<AnimTarget>,
    /// 刪掉的複製品，位置留給下一個同款的用。
    free: bool,
}

/// 正被帶著走。
struct Carry {
    /// 接在被撞開後的位置上：帶著走的位置 × 這個 ＝ 物件的位置。
    offset: M4,
    /// 正在回到原位，到了之後不留下速度。
    homing: bool,
    /// 停住多久了。
    still: f64,
}

pub(crate) struct PlayPhysics {
    live: Live,
    bodies: Vec<Body>,
    running: bool,
    speeds: Vec<String>,
    touching: Vec<(String, String)>,
}

/// 這一幀畫面的狀況。
pub(crate) struct Frame<'a> {
    pub(crate) dt: f64,
    pub(crate) scene: &'a AnimScene,
    /// 還沒算物理的姿態。
    pub(crate) poses: &'a Poses,
    /// 手正抓著的節點帶動的物件。
    pub(crate) held: Option<&'a AnimTarget>,
    pub(crate) hidden: &'a HashSet<String>,
}

impl PlayPhysics {
    /// `setup` 是 `Doc::logic_setup` 的 `physics`。凹的物件要拆解，可能要幾秒，桌面在背景做。
    pub(crate) fn new(doc: &Doc, setup: &Value) -> Result<Self, String> {
        let mut api = automation::Api::new(automation::Paths::unrestricted());
        let LiveDoc { mut live, targets } = live_doc(doc, &mut api.kernel).map_err(|e| e.message)?;
        let scene = &doc.anim_scene();
        let list = |key: &str| serde_json::from_value::<Vec<String>>(setup[key].clone()).unwrap_or_default();
        for (i, moves) in may_move(doc, scene, &targets, &list("moves")).into_iter().enumerate() {
            if moves {
                live.prepare(i);
            }
        }
        let bodies = targets
            .into_iter()
            .enumerate()
            .map(|(i, target)| {
                let start = live.world(i);
                let rest = scene.rest_world(&target).unwrap_or(start);
                let shear = math::inverse(&start).map_or(math::IDENTITY, |inv| math::mul(&inv, &rest));
                let names = chain(scene, &target, None);
                Body { target, names, rest, shear, driven: rest, carry: None, hidden: false, copy: None, free: false }
            })
            .collect();
        let touching = serde_json::from_value(setup["touching"].clone()).unwrap_or_default();
        Ok(Self { live, bodies, running: false, speeds: list("speeds"), touching })
    }

    /// 照 `source` 再放一個，位置是它一開始的位置加上 `delta`（mm）。
    pub(crate) fn spawn(&mut self, id: &str, source: &AnimTarget, names: Vec<String>, delta: [f64; 3]) {
        let Some(from) = self.bodies.iter().position(|b| b.copy.is_none() && b.target == *source) else { return };
        let slot = self.bodies.iter().position(|b| b.free && b.copy.as_ref() == Some(source));
        // 形狀原本就建得起來，複製不會失敗
        let Ok(i) = self.live.spawn(from, delta, slot) else { return };
        let mut rest = self.bodies[from].rest;
        (0..3).for_each(|k| rest[12 + k] += delta[k]);
        let body = Body {
            target: AnimTarget::node(id),
            names,
            rest,
            shear: self.bodies[from].shear,
            driven: rest,
            carry: None,
            hidden: false,
            copy: Some(source.clone()),
            free: false,
        };
        match self.bodies.get_mut(i) {
            Some(b) => *b = body,
            None => self.bodies.push(body),
        }
    }

    /// 把剛複製出來的射出去，速度是 mm/s。
    pub(crate) fn launch(&mut self, id: &str, velocity: [f64; 3]) {
        for i in self.named(id) {
            // 凹到拆不出形狀的不會動，留在原處
            let _ = self.live.launch(i, velocity);
        }
    }

    pub(crate) fn remove(&mut self, id: &str) {
        let mine = |b: &Body| b.copy.is_some() && !b.free && b.target.leaf_id() == id;
        let Some(i) = self.bodies.iter().position(mine) else { return };
        self.live.set_present(i, false);
        self.bodies[i].free = true;
        self.bodies[i].names.clear();
    }

    /// 複製品現在的位置。
    pub(crate) fn copy_world(&self, id: &str) -> Option<M4> {
        let mine = |b: &Body| b.copy.is_some() && !b.free && b.target.leaf_id() == id;
        self.bodies.iter().position(mine).map(|i| self.world(i))
    }

    /// 物理目前的位置。
    fn world(&self, i: usize) -> M4 {
        math::mul(&self.live.world(i), &self.bodies[i].shear)
    }

    /// 先做積木的指令，再推進一幀；回傳途中碰到的。
    pub(crate) fn step(&mut self, commands: &[Physics], frame: &Frame) -> Vec<Event> {
        let before: Vec<M4> = self.bodies.iter().map(|b| b.driven).collect();
        for b in &mut self.bodies {
            b.driven = frame.poses.world(frame.scene, &b.target).unwrap_or(b.rest);
        }
        for c in commands {
            self.command(c);
        }
        for (i, old) in before.iter().enumerate() {
            if self.bodies[i].free {
                continue;
            }
            let hidden = frame.hidden.contains(self.bodies[i].target.leaf_id());
            if self.bodies[i].hidden != hidden {
                self.bodies[i].hidden = hidden;
                self.live.set_present(i, !hidden);
            }
            let held = frame.held.is_some_and(|h| frame.scene.is_ancestor_or_self(h, &self.bodies[i].target));
            let moving = held || math::max_abs_diff(old, &self.bodies[i].driven) > STILL;
            if moving { self.carry(i, old) } else { self.let_go(i, frame.dt) }
        }
        if !self.running {
            return Vec::new();
        }
        let hits = self.live.advance(frame.dt);
        hits.into_iter().map(|(i, other)| self.event(i, other)).collect()
    }

    fn event(&self, i: usize, other: Touch) -> Event {
        let objects = self.bodies[i].names.clone();
        match other {
            Touch::Ground => Event::Ground { objects },
            Touch::Body(j) => Event::Hit { objects, others: self.bodies[j].names.clone() },
        }
    }

    /// 不再被帶著走，交還給物理。
    fn let_go(&mut self, i: usize, dt: f64) {
        let b = &mut self.bodies[i];
        let Some(c) = &mut b.carry else { return };
        c.still += dt;
        let home = math::max_abs_diff(&b.driven, &b.rest) <= STILL;
        if c.homing && !home && c.still < HOME_WAIT {
            return;
        }
        let homing = c.homing;
        b.carry = None;
        self.live.release(i);
        if homing && home {
            self.live.put_back(i);
        }
    }

    fn carry(&mut self, i: usize, before: &M4) {
        let now = self.world(i);
        let b = &mut self.bodies[i];
        let carry = b.carry.get_or_insert_with(|| {
            let same = math::max_abs_diff(before, &now) < 1e-6;
            let offset = if same { None } else { math::inverse(before).map(|inv| math::mul(&inv, &now)) };
            Carry { offset: offset.unwrap_or(math::IDENTITY), homing: false, still: 0.0 }
        });
        carry.still = 0.0;
        let to = math::mul(&b.driven, &carry.offset);
        // 隱藏中的直接放過去，重新顯示時才不會從舊位置一路撞過來
        if self.running && !self.bodies[i].hidden { self.live.carry(i, &to) } else { self.live.place(i, &to) }
    }

    fn command(&mut self, c: &Physics) {
        match c {
            Physics::Run { on } => self.running = *on,
            Physics::Gravity { percent } => self.live.set_gravity([0.0, 0.0, -EARTH * percent / 100.0]),
            Physics::Push { object, by } => {
                for i in self.named(object) {
                    self.live.push(i, *by);
                }
            }
            Physics::Velocity { object, axis, value } => {
                for i in self.named(object) {
                    let mut v = self.live.velocity(i);
                    if let Some(x) = v.get_mut(*axis) {
                        *x = *value;
                    }
                    self.live.set_velocity(i, v);
                }
            }
            Physics::Body { object, moves } => {
                let kind = if *moves { PhysBodyKind::Dynamic } else { PhysBodyKind::Fixed };
                for i in self.named(object) {
                    // 密度一定有值；凹到拆不出形狀的留在原來的角色
                    let _ = self.live.set_kind(i, kind);
                }
            }
            Physics::Walk { object } => self.named(object).into_iter().for_each(|i| self.live.walk(i)),
            Physics::Back { object } => {
                for i in self.named(object) {
                    self.bodies[i].carry = None;
                    self.live.put_back(i);
                }
            }
            Physics::Home => (0..self.bodies.len()).for_each(|i| self.go_home(i)),
        }
    }

    /// 節點還要一點時間才回到原位的，跟著它走到底。
    fn go_home(&mut self, i: usize) {
        self.live.put_back(i);
        let b = &mut self.bodies[i];
        let away = math::max_abs_diff(&b.driven, &b.rest) > STILL;
        b.carry = away.then_some(Carry { offset: math::IDENTITY, homing: true, still: 0.0 });
        if away {
            let at = b.driven;
            self.live.place(i, &at);
        }
    }

    fn named(&self, object: &str) -> Vec<usize> {
        let mine = |b: &Body| called(&b.names, object);
        self.bodies.iter().enumerate().filter(|(_, b)| mine(b)).map(|(i, _)| i).collect()
    }

    /// 積木會問到的速度與接觸；群組的速度取平均。
    pub(crate) fn sensed(&self) -> Sensed {
        let speed = |object: &String| {
            let list = self.named(object);
            let mut sum = [0.0; 3];
            for v in list.iter().filter(|_| self.running).map(|i| self.live.velocity(*i)) {
                (0..3).for_each(|k| sum[k] += v[k] / list.len() as f64);
            }
            (object.clone(), sum)
        };
        let touch = |(a, b): &&(String, String)| {
            let others = self.named(b);
            self.named(a).into_iter().any(|i| {
                if b.is_empty() {
                    return self.live.touching(i, Touch::Ground);
                }
                others.iter().any(|j| *j != i && self.live.touching(i, Touch::Body(*j)))
            })
        };
        Sensed {
            speeds: self.speeds.iter().map(speed).collect(),
            touching: self.touching.iter().filter(touch).cloned().collect(),
        }
    }

    /// 把物理算出的位置蓋在姿態上；物理沒動到的不改。
    pub(crate) fn overlay(&self, scene: &AnimScene, poses: &mut Poses) {
        for (i, b) in self.bodies.iter().enumerate() {
            let world = self.world(i);
            let Some(info) = scene.nodes.get(&b.target) else { continue };
            if math::max_abs_diff(&world, &b.driven) < 1e-6 {
                continue;
            }
            let parent = info.parent.as_ref().and_then(|p| poses.world(scene, p)).unwrap_or(math::IDENTITY);
            if let Some(inv) = math::inverse(&parent) {
                poses.local.insert(b.target.clone(), math::mul(&inv, &world));
            }
        }
    }
}

#[cfg(test)]
#[path = "physics_tests.rs"]
mod tests;
