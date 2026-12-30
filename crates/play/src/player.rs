//! 執行匯出檔裡的互動：一幀的順序和桌面的 `app/blocks_play.rs` 相同。

use crate::camera::{Director, Stage};
use crate::copies::{Copies, CopyPart};
use crate::names::{chain, draggable, find, resolve};
use crate::physics::{Frame, PlayPhysics};
use crate::spawn::{Shape, Spawner};
use crate::zones::{Seen, ZoneWatch};
use geom::Vec3;
use geom::anim::eval::Poses;
use geom::anim::math::{self, M4};
use geom::anim::{AnimClip, AnimScene, AnimTarget};
use geom::interact::{
    AXES, CameraPose, CameraShot, Grab, InteractNode, InteractSetup, Locals, PlayData, Ray, Values, clip_pose, drag_to, draggable_node,
    evaluate_shifted, node_base_with, object_id,
};
use glam::{DMat4, DVec3};
use logic_run::{Event, Input, Output, Runner, Stick};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// 一個方框（最小, 最大）。
type Bounds = (Vec3, Vec3);

/// 場景現在的樣子；鏡頭要問。
struct World {
    scene: AnimScene,
    setup: InteractSetup,
    poses: Poses,
    /// 每個物件自己的形狀，在它自己的座標裡。
    shapes: HashMap<AnimTarget, Bounds>,
}

/// 執行中的一份互動。長度 mm、Z 朝上，物件用 `組裝編號/零件編號` 這種寫法稱呼。
pub struct Player {
    world: World,
    clips: Vec<AnimClip>,
    clickable: HashSet<String>,
    logic: Option<Runner>,
    values: Values,
    /// 改照動畫段落走的物件。
    fixed: Locals,
    held: Option<(Grab, M4)>,
    /// 正在拖的物件，放開時的事件要用。
    dragging: Vec<String>,
    events: Vec<Event>,
    out: Output,
    copies: Copies,
    physics: Option<PlayPhysics>,
    /// 遊戲自己移動的物件，在上一層座標裡。
    outside: Locals,
    camera: Director,
    pad: Pad,
    zones: ZoneWatch,
}

/// 畫面上要放的搖桿與按鈕。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pad {
    pub stick: bool,
    pub buttons: Vec<String>,
    /// 第一人稱時正中央要不要準星。
    pub aim: bool,
}

impl Pad {
    /// `logic` 是 `Doc::logic_setup` 的結果。
    pub fn new(logic: &Value) -> Self {
        let pad = &logic["pad"];
        let names = pad["buttons"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let on = |key: &str| pad[key] == Value::Bool(true);
        Self { stick: on("stick"), aim: on("aim"), buttons: names.map(str::to_owned).collect() }
    }
}

impl Player {
    pub fn new(data: &PlayData) -> Result<Self, String> {
        Ok(Self {
            world: World {
                scene: data.scene(),
                setup: data.setup.clone(),
                poses: Poses::default(),
                shapes: HashMap::new(),
            },
            clips: data.clips.clone(),
            clickable: data.clickable.iter().cloned().collect(),
            logic: data.logic.as_ref().map(Runner::new).transpose()?,
            values: Values::new(),
            fixed: Locals::new(),
            held: None,
            dragging: Vec::new(),
            events: Vec::new(),
            out: Output::default(),
            copies: Copies::default(),
            physics: None,
            outside: Locals::new(),
            camera: Director::new(&data.setup.camera),
            pad: data.logic.as_ref().map(Pad::new).unwrap_or_default(),
            zones: data.logic.as_ref().map(ZoneWatch::new).unwrap_or_default(),
        })
    }

    /// 開始前交給它，見 [`crate::physics_data`]。
    pub fn set_physics(&mut self, physics: PlayPhysics) {
        self.physics = Some(physics);
    }

    /// 告訴它物件的形狀有多大（物件自己的座標），鏡頭看著與跟著物件時用。
    pub fn set_shape(&mut self, object: &str, bounds: Bounds) {
        if let Some(t) = find(&self.world.scene, object).cloned() {
            self.world.shapes.insert(t, bounds);
        }
    }

    // ---------- 使用者做的事 ----------

    fn node_of(&self, leaf: &AnimTarget) -> Option<&InteractNode> {
        draggable_node(&self.world.scene, &self.world.setup, leaf)
    }

    /// 點到的物件在積木裡的寫法，以及現在能不能拖。
    fn touched(&self, object: &str) -> (Vec<String>, bool) {
        if let Some(c) = self.copies.get(object) {
            return (c.names.clone(), false);
        }
        let Some(leaf) = find(&self.world.scene, object) else { return (Vec::new(), false) };
        let node = self.node_of(leaf);
        let objects = chain(&self.world.scene, leaf, node.map(|n| &n.target));
        let movable = node.is_some() && draggable(&self.out.drag, &objects);
        (objects, movable)
    }

    pub fn movable(&self, object: &str) -> bool {
        self.touched(object).1
    }

    /// 能點或能拖。
    pub fn reacts(&self, object: &str) -> bool {
        let (objects, movable) = self.touched(object);
        movable || objects.iter().any(|id| self.clickable.contains(id))
    }

    pub fn click(&mut self, object: &str) {
        let (objects, _) = self.touched(object);
        if !objects.is_empty() {
            self.events.push(Event::Click { objects });
        }
    }

    /// 從 `point` 抓住物件；不能拖時回 `false`。
    pub fn grab(&mut self, object: &str, point: Vec3) -> bool {
        let (objects, movable) = self.touched(object);
        let Some(leaf) = find(&self.world.scene, object).filter(|_| movable) else { return false };
        let World { scene, setup, .. } = &self.world;
        let Some(node) = draggable_node(scene, setup, leaf) else { return false };
        let base = node_base_with(scene, setup, &self.values, node, &self.fixed, self.camera.shifts());
        let held = base.and_then(|base| Some((Grab::new(node, &base, &self.value(node), point)?, base)));
        if held.is_none() {
            return false;
        }
        let taken = node.target.clone();
        self.outside.remove(&taken);
        self.held = held;
        self.events.push(Event::DragStart { objects: objects.clone() });
        self.dragging = objects;
        true
    }

    /// 抓住的點跟著射線走。
    pub fn drag(&mut self, orig: Vec3, dir: Vec3) {
        let (Some((grab, base)), Some(dir)) = (&self.held, math::normalize(dir)) else { return };
        let Some(node) = self.world.setup.node(&grab.node_id) else { return };
        let value = drag_to(node, base, grab, &Ray { orig, dir }, self.value(node));
        self.values.insert(node.id.clone(), value);
    }

    pub fn release(&mut self) {
        if self.held.take().is_some() {
            self.events.push(Event::DragEnd { objects: std::mem::take(&mut self.dragging) });
        }
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// 按下的鍵：`ArrowUp`、`A`、`1`、`Space`、`Enter` 這種寫法。
    pub fn key(&mut self, key: impl Into<String>) {
        self.events.push(Event::Key { key: key.into() });
    }

    /// 按了畫面上的按鈕。
    pub fn button(&mut self, name: impl Into<String>) {
        self.events.push(Event::Button { name: name.into() });
    }

    /// 遊戲自己把物件移到這裡（上一層座標裡的矩陣）；之後照這裡算碰撞，抓起它或積木動它為止。
    pub fn moved_outside(&mut self, object: &str, local: M4) {
        if let Some(t) = find(&self.world.scene, object) {
            self.outside.insert(t.clone(), local);
        }
    }

    /// 回答積木的問題。
    pub fn answer(&mut self, id: u64, value: String) {
        self.events.push(Event::Answer { id, value });
    }

    // ---------- 每一幀 ----------

    /// 節點目前的值：平移 mm、旋轉度。
    fn value(&self, node: &InteractNode) -> [f64; AXES] {
        self.values.get(&node.id).copied().unwrap_or(node.value)
    }

    /// 走一幀。`stick` 是搖桿往右、往上推多少（-1 到 1），`view` 是現在的視角，含玩家剛做的轉動；回傳新的視角。
    pub fn step(&mut self, dt: f64, stick: [f64; 2], view: CameraPose) -> Result<CameraPose, String> {
        let [x, y] = Director::ground(&view, stick);
        let stick = self.pad.stick.then_some(Stick { right: stick[0], up: stick[1], x, y });
        self.run_logic(dt, stick)?;
        self.run_spawns(&view);
        let World { scene, setup, .. } = &self.world;
        let mut fixed = self.outside.clone();
        fixed.extend(self.fixed.clone());
        let mut poses = evaluate_shifted(scene, setup, &self.values, &fixed, self.camera.carry(scene, dt));
        let hidden = self.not_shown().iter().map(|t| t.leaf_id().to_owned()).collect();
        if let Some(physics) = &mut self.physics {
            let held = self.held.as_ref().and_then(|(grab, _)| setup.node(&grab.node_id)).map(|n| &n.target);
            let frame = Frame { dt, scene, poses: &poses, held, hidden: &hidden };
            self.events.extend(physics.step(&self.out.physics, &frame));
            physics.overlay(scene, &mut poses);
            self.copies.follow(physics);
        }
        self.world.poses = poses;
        self.look_at_zones();
        Ok(self.camera.run(view, &self.out.camera, dt, &self.world))
    }

    fn look_at_zones(&mut self) {
        if self.zones.is_empty() {
            return;
        }
        let hidden = self.not_shown();
        let World { scene, poses, shapes, .. } = &self.world;
        let shapes = shapes.iter().filter(|(t, _)| !hidden.contains(*t)).map(|(t, b)| (t, *b)).collect();
        self.events.extend(self.zones.look(&Seen { scene, poses: Some(poses), copies: &self.copies, shapes }));
    }

    fn run_spawns(&mut self, view: &CameraPose) {
        if self.out.objects.is_empty() {
            return;
        }
        let World { scene, poses, shapes, .. } = &self.world;
        let mut list: Vec<Shape> = Vec::new();
        for (target, (lo, hi)) in shapes {
            let Some(rest) = scene.rest_world(target) else { continue };
            let bounds = Some((DVec3::from(*lo), DVec3::from(*hi)));
            list.push(Shape { target: target.clone(), rest: DMat4::from_cols_array(&rest), bounds });
        }
        list.sort_by(|a, b| a.target.cmp(&b.target));
        let (copies, physics) = (&mut self.copies, self.physics.as_mut());
        let camera = &self.camera;
        Spawner { scene, shapes: &list, poses: Some(poses), copies, physics }.run(&self.out.objects, |at| camera.aim(view, at));
    }

    fn run_logic(&mut self, dt: f64, stick: Option<Stick>) -> Result<(), String> {
        let events = std::mem::take(&mut self.events);
        let Some(logic) = &mut self.logic else { return Ok(()) };
        let mut input = Input { dt, stick, events, ..Input::default() };
        input.physics = self.physics.as_ref().map(PlayPhysics::sensed);
        if let Some((grab, _)) = &self.held {
            input.held = Some(grab.node_id.clone());
            input.values.extend(self.values.get(&grab.node_id).map(|v| (grab.node_id.clone(), *v)));
        }
        self.out = logic.step(input)?;
        let before = std::mem::replace(&mut self.values, self.out.values.clone());
        for node in self.world.setup.nodes.iter().filter(|n| before.get(&n.id).is_some_and(|v| self.values.get(&n.id) != Some(v))) {
            self.outside.remove(&node.target);
        }
        let clip = self.out.clip.as_ref().and_then(|c| Some((c, self.clips.iter().find(|clip| clip.id == c.id)?)));
        self.fixed = clip.map_or_else(Locals::new, |(c, clip)| {
            clip_pose(&self.world.scene, &self.world.setup, clip, c.time, &c.released)
        });
        Ok(())
    }

    /// 離開原來位置的物件，在上一層座標裡的矩陣；沒列到的在原位。
    pub fn poses(&self) -> impl Iterator<Item = (String, &M4)> {
        self.world.poses.local.iter().map(|(t, m)| (object_id(t), m))
    }

    /// 複製出來的物件，位置是整個模型座標裡的 mm；樣子照 `source`。
    pub fn copies(&self) -> &[CopyPart] {
        &self.copies.list
    }

    /// 積木藏起來或刪掉的。
    fn not_shown(&self) -> HashSet<AnimTarget> {
        let shown = resolve(&self.world.scene, &self.out.show, &self.copies);
        shown.into_iter().filter(|(_, on)| !on).map(|(t, _)| t).chain(self.copies.gone.iter().cloned()).collect()
    }

    /// 現在不畫的物件，包括第一人稱時的自己。
    pub fn hidden(&self) -> HashSet<String> {
        let mut out: HashSet<String> = self.not_shown().iter().map(object_id).collect();
        if let Some(me) = self.camera.me() {
            let mine = self.world.scene.nodes.keys().filter(|t| self.world.scene.is_ancestor_or_self(me, t));
            out.extend(mine.map(object_id));
        }
        out
    }

    /// 換過顏色的物件（`#rrggbb`）。
    pub fn colors(&self) -> HashMap<String, String> {
        resolve(&self.world.scene, &self.out.color, &self.copies).into_iter().map(|(t, c)| (object_id(&t), c)).collect()
    }

    /// 這一幀的結果：文字、問題、聲音與錯誤。
    pub fn out(&self) -> &Output {
        &self.out
    }

    pub fn camera(&self) -> &Director {
        &self.camera
    }

    pub fn pad(&self) -> &Pad {
        &self.pad
    }

    pub fn has_physics(&self) -> bool {
        self.physics.is_some()
    }

    pub fn has_logic(&self) -> bool {
        self.logic.is_some()
    }
}

impl Stage for World {
    fn scene(&self) -> &AnimScene {
        &self.scene
    }

    fn shot(&self, id: &str) -> Option<&CameraShot> {
        self.setup.camera.shot(id)
    }

    fn bounds(&self, target: &AnimTarget) -> Bounds {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for (t, shape) in self.shapes.iter().filter(|(t, _)| self.scene.is_ancestor_or_self(target, t)) {
            let Some(world) = self.world(t) else { continue };
            for i in 0..8 {
                let p = math::transform_point(&world, std::array::from_fn(|k| if i >> k & 1 == 0 { shape.0[k] } else { shape.1[k] }));
                lo = std::array::from_fn(|k| lo[k].min(p[k]));
                hi = std::array::from_fn(|k| hi[k].max(p[k]));
            }
        }
        if lo[0] <= hi[0] {
            return (lo, hi);
        }
        let at = self.world(target).map_or([0.0; 3], |m| math::origin(&m));
        (at, at)
    }

    fn world(&self, target: &AnimTarget) -> Option<M4> {
        self.poses.world(&self.scene, target)
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
