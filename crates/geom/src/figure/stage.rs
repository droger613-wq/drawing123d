//! 人物在解說的一步裡、某一秒的樣子：站在哪裡、每根骨頭的姿勢、手上的東西在哪裡。
//!
//! 前面的步驟決定一開始站在哪裡、手上有什麼。只看輸入與時間，畫面、影片與匯出共用。

use super::act::{BACK, Beats, FigureAct, Grip, Hold, OUT, TURN, walk_secs};
use super::gait::{Clip, Stature, blend};
use super::limb::{Arm, Limbs, spin};
use super::{Rig, mat};
use crate::anim::AnimTarget;
use crate::{Transform, Vec3};
use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot};
use std::collections::HashMap;
use std::sync::Arc;

/// 兩個姿勢之間換過去要幾秒。
const EASE: f64 = 0.25;

/// 外框：世界座標、模型沒有動時。
pub type Bounds = (Vec3, Vec3);

/// 一個人物固定的資料。
struct Actor {
    id: String,
    rig: Arc<Rig>,
    /// 模型裡的位置（世界座標）。
    base: DMat4,
    body: Stature,
    idle: Clip,
    walk: Clip,
    stride: f64,
    limbs: Limbs,
}

/// 一步開始時的人物。
#[derive(Clone)]
struct Stance {
    /// 腳踩的位置，以及從模型的方向繞 Z 轉多少（弧度）。
    at: DVec3,
    turn: f64,
    /// 左右手拿的東西。
    held: [Option<Grip>; 2],
    /// 上一步做完停住的動作，例如坐著。
    stay: Option<String>,
    /// 上一步結束時的姿勢，用來接過來。
    from: Option<Vec<Transform>>,
}

/// 換手中的工具：從哪裡到哪裡。
struct Swap {
    grip: Grip,
    side: usize,
    /// 拿起來是真，放回去是假。
    take: bool,
    at: f64,
}

/// 一個人物在這一步要做的事，位置都已經算好。
struct Part {
    stance: Stance,
    beats: Beats,
    side: usize,
    /// 走到哪裡、最後朝哪邊。
    to: DVec3,
    turn: f64,
    swap: Option<Swap>,
    /// 伸手碰的物件與那一點（模型沒有動時）。
    reach: Option<(AnimTarget, DVec3)>,
    motion: Option<Clip>,
    stay: Option<Clip>,
}

pub struct Stage {
    actors: Vec<Actor>,
    parts: Vec<Part>,
    /// 用到的工具：模型裡的位置與外框。
    tools: HashMap<AnimTarget, (DMat4, Bounds)>,
}

/// 某一秒的樣子（世界座標）。
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub figures: Vec<ShownFigure>,
    pub tools: Vec<(AnimTarget, DMat4)>,
}

#[derive(Clone, Debug)]
pub struct ShownFigure {
    pub id: String,
    pub world: DMat4,
    pub pose: Vec<Transform>,
}

/// 建立 [`Stage`] 需要從文件查的東西。
pub trait World {
    /// 人物的骨架與它在世界的位置。
    fn figure(&self, id: &str) -> Option<(Arc<Rig>, DMat4)>;
    /// 定點的位置，以及從模型的方向繞 Z 轉幾度。
    fn spot(&self, id: &str) -> Option<(Vec3, f64)>;
    /// 物件在世界的位置與外框；沒有形狀的是 `None`。
    fn object(&self, target: &AnimTarget) -> Option<(DMat4, Bounds)>;
}

fn smooth(f: f64) -> f64 {
    let f = f.clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

/// 從 `start` 起 `secs` 秒內由 0 到 1。
fn ramp(t: f64, start: f64, secs: f64) -> f64 {
    smooth((t - start) / secs)
}

fn turned(from: f64, to: f64, f: f64) -> f64 {
    let by = (to - from + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    from + by * f
}

fn middle((lo, hi): Bounds) -> DVec3 {
    (DVec3::from(lo) + DVec3::from(hi)) * 0.5
}

/// 外框的三個邊由長到短。
fn sides((lo, hi): Bounds) -> [(DVec3, f64); 3] {
    let size = DVec3::from(hi) - DVec3::from(lo);
    let mut out = [(DVec3::X, size.x), (DVec3::Y, size.y), (DVec3::Z, size.z)];
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

impl Grip {
    /// 手握住的那一點與工具的另一端（模型裡的世界座標）。
    fn points(&self, bounds: Bounds) -> (DVec3, DVec3) {
        let (axis, long) = sides(bounds)[0];
        let end = if self.along <= 0.5 { 0.5 } else { -0.5 };
        (middle(bounds) + axis * long * (self.along - 0.5), middle(bounds) + axis * long * end)
    }

    /// 工具從模型裡的位置換到手的座標要轉多少。
    fn facing(&self, arm: &Arm, bounds: Bounds) -> DQuat {
        let [(long, _), (wide, _), _] = sides(bounds);
        let from = DMat3::from_cols(long, wide, long.cross(wide));
        let [a, b, c] = arm.axes();
        let [x, y, z] = self.turn.map(f64::to_radians);
        let twist = DQuat::from_euler(EulerRot::ZYX, z, y, x);
        DQuat::from_mat3(&DMat3::from_cols(a, b, c)) * twist * DQuat::from_mat3(&from).inverse()
    }

    /// 工具的另一端在手的座標的位置，伸手時用它去碰東西。
    fn tip(&self, arm: &Arm, bounds: Bounds, scale: f64) -> DVec3 {
        let (hold, end) = self.points(bounds);
        arm.palm() + self.facing(arm, bounds) * (end - hold) / scale.max(1e-9)
    }
}

impl Actor {
    fn new(id: &str, (rig, base): (Arc<Rig>, DMat4)) -> Self {
        let body = Stature::of(&rig);
        let (idle, walk) = (Clip::idle(&rig), Clip::walk(&rig));
        let (stride, limbs) = (walk.stride(&rig, body), Limbs::of(&rig));
        Self { id: id.to_owned(), rig, base, body, idle, walk, stride, limbs }
    }

    fn scale(&self) -> f64 {
        self.base.transform_vector3(DVec3::Z).length().max(1e-9)
    }

    /// 站在 `at`、轉了 `turn` 時，人物群組在世界的位置。
    fn world(&self, at: DVec3, turn: f64) -> DMat4 {
        let linear = DMat4::from_mat3(DMat3::from_mat4(self.base));
        DMat4::from_translation(at) * DMat4::from_rotation_z(turn) * linear * DMat4::from_translation(-self.body.foot)
    }

    /// 要轉多少才會面向 `to`；就在腳下時不轉。
    fn facing(&self, at: DVec3, to: DVec3, turn: f64) -> f64 {
        let front = self.base.transform_vector3(DVec3::NEG_Y);
        let way = to - at;
        if way.truncate().length() < self.body.height * self.scale() * 0.05 {
            return turn;
        }
        way.y.atan2(way.x) - front.y.atan2(front.x)
    }

    fn stance(&self) -> Stance {
        let at = self.base.transform_point3(self.body.foot);
        Stance { at, turn: 0.0, held: [None, None], stay: None, from: None }
    }

    fn arm(&self, side: usize) -> Option<&Arm> {
        self.limbs.arms[side].as_ref()
    }

    /// 手上的東西在世界的位置。
    fn carry(&self, side: usize, grip: &Grip, (rest, bounds): (DMat4, Bounds), world: DMat4, pose: &[Transform]) -> Option<DMat4> {
        let arm = self.arm(side)?;
        let hand = world * self.rig.placed(pose)[arm.hand()];
        let turn = spin(&hand) * grip.facing(arm, bounds);
        let hold = grip.points(bounds).0;
        Some(DMat4::from_rotation_translation(turn, hand.transform_point3(arm.palm())) * DMat4::from_translation(-hold) * rest)
    }
}

impl Part {
    fn new(actor: &Actor, stance: Stance, act: Option<&FigureAct>, world: &dyn World) -> Self {
        let still = Self {
            beats: Beats::default(),
            side: 1,
            to: stance.at,
            turn: stance.turn,
            swap: None,
            reach: None,
            motion: None,
            stay: stance.stay.as_ref().and_then(|id| Clip::of(&actor.rig, id)),
            stance,
        };
        let Some(act) = act else { return still };
        let spot = act.go.as_ref().and_then(|id| world.spot(id));
        let to = spot.map_or(still.to, |(at, _)| at.into());
        let motion = act.motion.as_ref().and_then(|id| Clip::of(&actor.rig, id));
        let side = act.side();
        let held = still.stance.held[side].clone();
        // 找不到的東西就不做；放回去要先有東西
        let swap = match &act.hold {
            Hold::Take(grip) if world.object(&grip.tool).is_some() => Some((grip.clone(), true)),
            Hold::Back => held.map(|g| (g, false)),
            _ => None,
        };
        let shoulder = to + DVec3::Z * actor.body.height * actor.scale() * 0.75;
        let near = |(_, (lo, hi)): (DMat4, Bounds)| shoulder.clamp(DVec3::from(lo).min(hi.into()), hi.into());
        let reach = act.reach.as_ref().and_then(|t| Some((t.clone(), near(world.object(t)?))));
        let doing = FigureAct {
            go: act.go.clone().filter(|_| spot.is_some()),
            hold: swap.as_ref().map_or(Hold::Keep, |_| act.hold.clone()),
            reach: reach.as_ref().map(|(t, _)| t.clone()),
            ..act.clone()
        };
        let walk = walk_secs(still.to.to_array(), to.to_array(), actor.body.height * actor.scale());
        let beats = Beats::new(&doing, walk, motion.as_ref().map(|m| m.secs));
        let swap = swap.zip(beats.grab).map(|((grip, take), at)| Swap { grip, side, take, at });
        let turn = spot.map_or(still.turn, |(_, deg)| deg.to_radians());
        let stay = still.stay.filter(|_| doing.is_idle());
        Self { beats, side, to, turn, swap, reach, motion, stay, ..still }
    }

    /// 做完之後，下一步從這裡開始。
    fn settle(self, act: Option<&FigureAct>, turn: f64, from: Option<Vec<Transform>>) -> Stance {
        let mut held = self.stance.held;
        if let Some(s) = self.swap {
            held[s.side] = s.take.then_some(s.grip);
        }
        let stay = match act.filter(|a| !a.is_idle()) {
            Some(a) => a.motion.clone().filter(|_| self.motion.is_some_and(|m| !m.cycles)),
            None => self.stance.stay,
        };
        Stance { at: self.to, turn, held, stay, from }
    }
}

impl Stage {
    /// `before` 是同一個場景裡這一步之前的步驟（由前到後），`cast` 是這個場景的解說裡會做事的人物。
    pub fn new(world: &dyn World, cast: &[String], before: &[&[FigureAct]], now: &[FigureAct]) -> Self {
        let actors: Vec<Actor> = cast.iter().filter_map(|id| Some(Actor::new(id, world.figure(id)?))).collect();
        let mut tools = HashMap::new();
        for act in before.iter().copied().flatten().chain(now) {
            if let Hold::Take(g) = &act.hold
                && let Some(object) = world.object(&g.tool)
            {
                tools.insert(g.tool.clone(), object);
            }
        }
        let mut stances: Vec<Stance> = actors.iter().map(Actor::stance).collect();
        let mut out = Self { actors, parts: Vec::new(), tools };
        for (i, acts) in before.iter().enumerate() {
            out.parts = out.cast_parts(&stances, acts, world);
            // 只有緊接在前面的那一步要接得上姿勢
            let last = (i + 1 == before.len()).then(|| out.at(out.end(), &|_| DMat4::IDENTITY));
            let parts = std::mem::take(&mut out.parts);
            let ending = |(k, part): (usize, Part)| {
                let turn = part.turn_at(&out.actors[k], &out.tools, f64::INFINITY);
                let from = last.as_ref().map(|s| s.figures[k].pose.clone());
                part.settle(acts.iter().find(|a| a.figure == out.actors[k].id), turn, from)
            };
            stances = parts.into_iter().enumerate().map(ending).collect();
        }
        out.parts = out.cast_parts(&stances, now, world);
        out
    }

    fn cast_parts(&self, stances: &[Stance], acts: &[FigureAct], world: &dyn World) -> Vec<Part> {
        let mut stances = stances.to_vec();
        // 別人拿走的工具，原來的人手上就沒有了
        for act in acts {
            let Hold::Take(grip) = &act.hold else { continue };
            for held in stances.iter_mut().flat_map(|s| &mut s.held) {
                held.take_if(|h| h.tool == grip.tool);
            }
        }
        let part = |(actor, stance)| Part::new(actor, stance, acts.iter().find(|a| a.figure == actor.id), world);
        self.actors.iter().zip(stances).map(part).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.actors.is_empty()
    }

    /// 這一步的動畫從第幾秒開始。
    pub fn cue(&self) -> f64 {
        Beats::cue(&self.parts.iter().map(|p| p.beats).collect::<Vec<_>>())
    }

    /// 全部做完的時間。
    pub fn end(&self) -> f64 {
        self.parts.iter().map(|p| p.beats.end).fold(0.0, f64::max)
    }

    /// 從這時候起只剩重複的動作。
    pub(super) fn settled(&self) -> f64 {
        self.end() + EASE
    }

    /// 第 `k` 個人物做完之後，每隔幾秒重複一次；停著不動是 0。
    pub(super) fn cycle(&self, k: usize) -> f64 {
        let part = &self.parts[k];
        let clip = part.motion.as_ref().or(part.stay.as_ref()).unwrap_or(&self.actors[k].idle);
        if clip.cycles { clip.secs } else { 0.0 }
    }

    /// 第 `k` 個人物這一步拿過的工具。
    pub(super) fn carries(&self, k: usize) -> Vec<&AnimTarget> {
        let part = &self.parts[k];
        let grips = part.stance.held.iter().flatten().chain(part.swap.as_ref().map(|s| &s.grip));
        let mut out: Vec<&AnimTarget> = grips.map(|g| &g.tool).filter(|t| self.tools.contains_key(t)).collect();
        out.dedup();
        out
    }

    /// 開始時的樣子；從不同的路走到這一步，樣子相同的話演出也一樣。
    pub(super) fn start_key(&self) -> String {
        let round = |v: f64| (v * 1e3).round() as i64;
        let bone = |t: &Transform| {
            // q 和 -q 是同一個角度
            let side = if t.q[3] < 0.0 { -1.0 } else { 1.0 };
            (t.p.map(round), t.q.map(|v| round(v * side)), t.s.map(round))
        };
        let one = |p: &Part| {
            let s = &p.stance;
            let from: Option<Vec<_>> = s.from.as_ref().map(|pose| pose.iter().map(bone).collect());
            format!("{:?}", (s.at.to_array().map(round), [s.turn.cos(), s.turn.sin()].map(round), &s.held, &s.stay, from))
        };
        self.parts.iter().map(one).collect()
    }

    /// 第 `t` 秒的樣子。`moved` 是物件被這一步的動畫帶到哪裡：從模型裡的位置再怎麼移動。
    pub fn at(&self, t: f64, moved: &dyn Fn(&AnimTarget) -> DMat4) -> Shown {
        let mut out = Shown::default();
        let mut tools: HashMap<&AnimTarget, DMat4> = HashMap::new();
        for (actor, part) in self.actors.iter().zip(&self.parts) {
            let world = actor.world(part.at(t), part.turn_at(actor, &self.tools, t));
            let pose = self.pose(actor, part, t, world, moved);
            for (side, grip) in part.stance.held.iter().enumerate() {
                let Some(grip) = grip.as_ref().filter(|_| part.swap.as_ref().is_none_or(|s| s.side != side || t < s.at)) else { continue };
                let at = self.tools.get(&grip.tool).and_then(|tool| actor.carry(side, grip, *tool, world, &pose));
                tools.extend(at.map(|m| (&grip.tool, m)));
            }
            if let Some(s) = part.swap.as_ref().filter(|s| t >= s.at)
                && let Some(tool) = self.tools.get(&s.grip.tool)
                && let Some(hand) = actor.carry(s.side, &s.grip, *tool, world, &pose)
            {
                let home = moved(&s.grip.tool) * tool.0;
                let (from, to) = if s.take { (home, hand) } else { (hand, home) };
                tools.insert(&s.grip.tool, between(from, to, ramp(t, s.at, EASE)));
            }
            out.figures.push(ShownFigure { id: actor.id.clone(), world, pose });
        }
        out.tools = tools.into_iter().map(|(k, m)| (k.clone(), m)).collect();
        out
    }

    fn pose(&self, actor: &Actor, part: &Part, t: f64, world: DMat4, moved: &dyn Fn(&AnimTarget) -> DMat4) -> Vec<Transform> {
        let (rig, beats) = (&*actor.rig, &part.beats);
        let mut pose = part.stay.as_ref().map_or_else(|| actor.idle.play(rig, t), |c| c.play(rig, c.secs));
        let (start, stop) = beats.walk;
        if t > start - EASE && t < stop + EASE && stop > start {
            let gone = ((t - start) / (stop - start)).clamp(0.0, 1.0) * part.stance.at.distance(part.to);
            let step = actor.walk.stroll(rig, gone / (actor.stride * actor.scale()));
            pose = blend(&pose, &step, ramp(t, start - EASE, EASE).min(1.0 - ramp(t, stop, EASE)));
        }
        if let Some(motion) = part.motion.as_ref().filter(|_| t >= beats.motion) {
            pose = blend(&pose, &motion.play(rig, t - beats.motion), ramp(t, beats.motion, EASE));
        }
        if let Some(from) = part.stance.from.as_ref().filter(|_| t < EASE) {
            pose = blend(from, &pose, ramp(t, 0.0, EASE));
        }
        let back = world.inverse();
        if let Some(s) = &part.swap
            && let (Some(arm), Some(tool)) = (actor.arm(s.side), self.tools.get(&s.grip.tool))
        {
            let goal = moved(&s.grip.tool).transform_point3(s.grip.points(tool.1).0);
            let much = ramp(t, s.at - OUT, OUT).min(1.0 - ramp(t, s.at, BACK));
            pose = stretch(actor, arm, pose, arm.palm(), back.transform_point3(goal), much);
        }
        if let (Some(at), Some((target, point)), Some(arm)) = (beats.reach, &part.reach, actor.arm(part.side)) {
            let grip = match &part.swap {
                Some(s) if s.side == part.side => Some(&s.grip).filter(|_| s.take),
                _ => part.stance.held[part.side].as_ref(),
            };
            let tool = grip.and_then(|g| Some(g.tip(arm, self.tools.get(&g.tool)?.1, actor.scale())));
            let goal = moved(target).transform_point3(*point);
            pose = stretch(actor, arm, pose, tool.unwrap_or(arm.touch()), back.transform_point3(goal), ramp(t, at - OUT, OUT));
        }
        pose
    }

    /// 伸手碰不到的人物：站得太遠，或這套骨架找不到手臂。
    pub fn short(&self) -> Vec<&str> {
        let miss = |(actor, part): &(&Actor, &Part)| {
            let world = actor.world(part.to, part.turn_at(actor, &self.tools, f64::INFINITY));
            let back = world.inverse();
            let idle = actor.idle.play(&actor.rig, 0.0);
            let far = |side: usize, goal: DVec3| {
                actor.arm(side).is_none_or(|a| !actor.limbs.reach(&actor.rig, &idle, a, a.touch(), back.transform_point3(goal)).1)
            };
            let tool = |s: &Swap| self.tools.get(&s.grip.tool).is_some_and(|t| far(s.side, s.grip.points(t.1).0));
            part.swap.as_ref().is_some_and(tool) || part.reach.as_ref().is_some_and(|(_, p)| far(part.side, *p))
        };
        self.actors.iter().zip(&self.parts).filter(miss).map(|(a, _)| a.id.as_str()).collect()
    }
}

/// 手伸過去 `much` 成的姿勢。
fn stretch(actor: &Actor, arm: &Arm, pose: Vec<Transform>, touch: DVec3, goal: DVec3, much: f64) -> Vec<Transform> {
    if much <= 0.0 {
        return pose;
    }
    let (reached, _) = actor.limbs.reach(&actor.rig, &pose, arm, touch, goal);
    blend(&pose, &reached, much)
}

fn between(a: DMat4, b: DMat4, f: f64) -> DMat4 {
    if f >= 1.0 {
        return b;
    }
    let part = |m: DMat4| {
        let (s, q, p) = m.to_scale_rotation_translation();
        Transform { p: p.to_array(), q: q.to_array(), s: s.to_array() }
    };
    mat(&blend(&[part(a)], &[part(b)], f)[0])
}

impl Part {
    fn at(&self, t: f64) -> DVec3 {
        let (start, stop) = self.beats.walk;
        if stop <= start {
            return if t < self.beats.faced { self.stance.at.lerp(self.to, ramp(t, 0.0, TURN)) } else { self.to };
        }
        self.stance.at.lerp(self.to, ((t - start) / (stop - start)).clamp(0.0, 1.0))
    }

    /// 走路時朝前進的方向，拿東西、伸手時朝那個東西，其他時候照定點。
    fn turn_at(&self, actor: &Actor, tools: &HashMap<AnimTarget, (DMat4, Bounds)>, t: f64) -> f64 {
        let mut now = self.stance.turn;
        let (start, stop) = self.beats.walk;
        if stop > start {
            now = turned(now, actor.facing(self.stance.at, self.to, now), ramp(t, 0.0, TURN));
        }
        now = turned(now, self.turn, ramp(t, stop, TURN));
        let mut face = |touch: f64, to: DVec3| now = turned(now, actor.facing(self.to, to, now), ramp(t, touch - OUT - TURN, TURN));
        if let Some(s) = &self.swap
            && let Some(tool) = tools.get(&s.grip.tool)
        {
            face(s.at, s.grip.points(tool.1).0);
        }
        if let (Some(at), Some((_, point))) = (self.beats.reach, &self.reach) {
            face(at, *point);
        }
        now
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
