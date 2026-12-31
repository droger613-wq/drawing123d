//! 執行節點與積木：把滑鼠、手指與鍵盤交給 [`Player`]，結果套到畫面。
//!
//! 怎麼動由 `crates/` 裡的程式計算，和 Drawing123D 試玩時用的是同一份。

mod look;
mod pad;
mod sounds;
mod words;

use crate::camera::{self, Hands, Measured, ModelCamera, looking};
use crate::clips::Clips;
use crate::parts::Model;
use crate::scenes::{self, Enter, Scenes};
use crate::space::{from_matrix, from_mm, to_direction, to_mm};
use crate::speaker::{self, Speaker};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use geom::Vec3 as Point;
use geom::anim::AnimTarget;
use geom::anim::math::M4;
use geom::interact::{CameraPose, PlayData, object_id};
use look::Objects;
use pad::Pad;
use play::Player;
use play::physics::PlayPhysics;
use play::physics_data::PhysicsData;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// 移動超過這麼多像素才算拖動，否則是點一下。
const DRAG: f32 = 6.0;
/// 畫面停頓過久時一幀最多走這麼多秒。
const MAX_DT: f64 = 0.1;

/// 執行中的互動；JavaScript 引擎只能留在主執行緒。
struct Game {
    player: Player,
    /// 物件原來的位置。
    rest: HashMap<String, Transform>,
    /// 還在準備的物理；好了才開始。
    physics: Option<Receiver<Result<PlayPhysics, String>>>,
    press: Option<Press>,
    /// 出錯停下來了，原因已經印出來。
    broken: bool,
}

/// 每個場景的節點與積木。
#[derive(Resource)]
struct Plays(Vec<PlayData>);

/// 按在畫面上的按鈕或面板時，不會碰到後面的模型。
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Tap {
    Nothing,
    Answer,
}

/// 這一幀按下的按鈕。
#[derive(Resource, Default)]
struct Taps(Vec<Tap>);

pub(crate) fn add(app: &mut App, start: usize) {
    let plays: Vec<Option<PlayData>> =
        serde_json::from_str(include_str!("play.json")).expect("play.json 的格式不正確，請重新匯出");
    let plays: Vec<PlayData> = plays.into_iter().map(Option::unwrap_or_default).collect();
    if plays.iter().any(|p| p.logic.as_ref().is_some_and(|l| l["sound"] == true)) {
        speaker::add(app);
    }
    app.insert_non_send(Game::new(&plays[start], None))
        .insert_resource(Plays(plays))
        .init_resource::<Taps>()
        .init_resource::<Pad>()
        .add_systems(Startup, (words::spawn, spawn_pad))
        .add_systems(Update, enter.run_if(resource_exists_and_changed::<Enter>))
        .add_systems(Update, look::find_objects.run_if(resource_exists::<Measured>))
        .add_systems(Update, (pad::touch, press, words::answer, words::keys).chain().before(camera::control).run_if(running))
        .add_systems(
            Update,
            (look::outside, step, (look::copies, look::pose, look::show, look::paint, words::show, pad::show).chain())
                .chain()
                .after(camera::control)
                .before(camera::project)
                .run_if(running),
        );
}

fn spawn_pad(game: NonSend<Game>, scenes: Res<Scenes>, mut commands: Commands) {
    if !scenes.touring() {
        pad::spawn(game.player.pad(), &mut commands);
    }
}

/// 找到物件了，而且不是正在換場景或解說。
fn running(objects: Option<Res<Objects>>, scenes: Res<Scenes>) -> bool {
    objects.is_some() && scenes::playing(&scenes)
}

/// 換場景：積木、物理、搖桿與聲音都重新開始。
fn enter(
    enter: Res<Enter>,
    plays: Res<Plays>,
    mut game: NonSendMut<Game>,
    mut pad: ResMut<Pad>,
    speaker: Option<ResMut<Speaker>>,
    scenes: Res<Scenes>,
    old: Query<Entity, With<pad::Shown>>,
    mut commands: Commands,
) {
    *game = Game::new(&plays.0[enter.scene], Some(&enter));
    *pad = Pad::default();
    old.iter().for_each(|e| commands.entity(e).despawn());
    // 解說時有自己的按鈕與聲音
    if !scenes.touring() {
        pad::spawn(game.player.pad(), &mut commands);
        if let Some(mut speaker) = speaker {
            speaker.reset();
        }
    }
    commands.remove_resource::<Objects>();
    commands.remove_resource::<Measured>();
}

impl Game {
    /// `enter` 是從別的場景走過來；一開始是 `None`。
    fn new(data: &PlayData, enter: Option<&Enter>) -> Self {
        let mut data = data.clone();
        let land = enter.and_then(|e| {
            let land = e.land.as_ref()?;
            let target = data.objects.iter().map(|o| &o.target).find(|t| object_id(t) == land.object)?;
            Some((target.clone(), land.by))
        });
        if let Some((target, by)) = &land {
            data.land(target, by);
        }
        if let (Some(e), Some(logic)) = (enter, &mut data.logic) {
            logic["carried"] = e.vars.clone().into();
        }
        let (player, broken) = match Player::new(&data) {
            Ok(player) => (player, false),
            Err(e) => {
                error!("積木無法執行：{e}");
                data.logic = None;
                (Player::new(&data).expect("play.json 的格式不正確，請重新匯出"), true)
            }
        };
        let rest = data.objects.iter().map(|o| (object_id(&o.target), from_matrix(&o.info.rest_local))).collect();
        Self { player, rest, physics: prepare(&data, land), press: None, broken }
    }
}

/// 凹的物件要拆解，可能要幾秒，放在背景做。`land` 是從入口出現的物件與移動。
fn prepare(data: &PlayData, land: Option<(AnimTarget, M4)>) -> Option<Receiver<Result<PlayPhysics, String>>> {
    let saved = data.physics.clone()?;
    let scene = data.scene();
    let (tx, done) = channel();
    let job = move || {
        let made = PhysicsData::read(&saved).and_then(|mut data| {
            if let Some((target, by)) = &land {
                data.land(&scene, target, by);
            }
            PlayPhysics::new(data, &scene)
        });
        // 遊戲先關掉時沒有人收
        let _ = tx.send(made);
    };
    if cfg!(target_arch = "wasm32") {
        job();
    } else {
        std::thread::spawn(job);
    }
    Some(done)
}

/// 按著的滑鼠或手指。
struct Press {
    /// 滑鼠是 `None`。
    finger: Option<u64>,
    start: Vec2,
    /// 按到的物件與位置（mm）。
    hit: Option<(String, Point)>,
    /// 鏡頭不要跟著轉。
    keep: bool,
    moved: bool,
}

/// 點選與拖動。
fn press(
    buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    window: Single<&Window>,
    solid: Query<(&ComputedNode, &UiGlobalTransform, &Tap)>,
    view: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    model: Single<&GlobalTransform, With<Model>>,
    objects: Res<Objects>,
    mut cast: MeshRayCast,
    mut game: NonSendMut<Game>,
    mut hands: ResMut<Hands>,
    mut taps: ResMut<Taps>,
    mut clips: ResMut<Clips>,
) {
    let Game { player, press, .. } = &mut *game;
    taps.0.clear();
    let ray = |at| view.iter().find(|(c, _)| c.is_active).and_then(|(c, from)| c.viewport_to_world(from, at).ok());
    let into = model.affine().inverse();
    if let Some(p) = press {
        let now = match p.finger {
            Some(id) => touches.get_pressed(id).map(|t| t.position()),
            None => window.cursor_position().filter(|_| buttons.pressed(MouseButton::Left)),
        };
        let two = touches.iter().filter(|t| !hands.fingers.contains(&t.id())).count() > 1;
        match now {
            // 滑鼠移出視窗時還按著，等它回來
            None if p.finger.is_none() && buttons.pressed(MouseButton::Left) => {}
            None => {
                if let Some((id, _)) = p.hit.as_ref().filter(|_| !p.moved) {
                    player.click(id);
                }
                player.release();
                *press = None;
            }
            Some(at) => {
                if !p.moved && (two || at.distance(p.start) > DRAG) {
                    p.moved = true;
                    if let Some((id, point)) = p.hit.as_ref().filter(|_| p.keep && !two)
                        && player.grab(id, *point)
                        && clips.playing().is_some()
                    {
                        clips.stop();
                    }
                }
                if let Some(ray) = ray(at).filter(|_| player.holding()) {
                    let dir = into.transform_vector3(*ray.direction);
                    player.drag(to_mm(into.transform_point3(ray.origin)), to_direction(dir));
                }
            }
        }
    } else {
        let touch = touches.iter_just_pressed().find(|t| !hands.fingers.contains(&t.id()));
        let mouse = window.cursor_position().filter(|_| buttons.just_pressed(MouseButton::Left) && !hands.mouse);
        if let Some(start) = touch.map(|t| t.position()).or(mouse) {
            let mut new = Press { finger: touch.map(|t| t.id()), start, hit: None, keep: false, moved: false };
            let point = start * window.scale_factor();
            let mut over = solid.iter().filter(|(node, at, _)| node.contains_point(**at, point)).peekable();
            if over.peek().is_some() {
                new.keep = true;
                taps.0.extend(over.map(|(.., tap)| *tap));
            } else if let Some(ray) = ray(start) {
                let mine = |e| objects.owner(e).is_some();
                let hits = cast.cast_ray(ray, &MeshRayCastSettings::default().with_filter(&mine));
                let hit = hits.first().and_then(|(e, hit)| Some((objects.owner(*e)?.to_owned(), hit.point)));
                new.keep = hit.as_ref().is_some_and(|(id, _)| player.movable(id));
                new.hit = hit.map(|(id, at)| (id, to_mm(into.transform_point3(at))));
            }
            *press = Some(new);
        }
    }
    hands.busy = press.as_ref().is_some_and(|p| p.keep);
}

/// 推進一幀，鏡頭照積木說的移動。
fn step(
    time: Res<Time>,
    model: Single<&GlobalTransform, With<Model>>,
    keys: Res<ButtonInput<KeyCode>>,
    pad: Res<Pad>,
    typing: words::Typing,
    mut game: NonSendMut<Game>,
    mut speaker: Option<ResMut<Speaker>>,
    mut scenes: ResMut<Scenes>,
    mut cameras: Query<(&mut Transform, &mut ModelCamera), Without<Model>>,
) {
    if game.broken {
        return;
    }
    match game.physics.as_ref().map(Receiver::try_recv) {
        None => {}
        Some(Ok(Ok(physics))) => {
            game.player.set_physics(physics);
            game.physics = None;
        }
        Some(Err(TryRecvError::Empty)) => return,
        Some(Ok(Err(e))) => {
            error!("物理無法開始：{e}");
            game.broken = true;
            return;
        }
        Some(Err(TryRecvError::Disconnected)) => {
            error!("物理無法開始");
            game.broken = true;
            return;
        }
    }
    let (out, into) = (model.affine(), model.affine().inverse());
    let mut camera = cameras.iter_mut().next();
    let now = camera.as_ref().map(|(at, c)| CameraPose {
        pos: to_mm(into.transform_point3(at.translation)),
        target: to_mm(into.transform_point3(c.target)),
        fov: f64::from(c.fov),
        flat: c.flat,
        roll: f64::from(c.roll),
    });
    let view = now.unwrap_or(CameraPose { pos: [0.0, -1000.0, 0.0], target: [0.0; 3], fov: 40.0, flat: false, roll: 0.0 });
    let locks = |game: &Game| (game.player.camera().lock_turn, game.player.camera().lock_zoom);
    let before = locks(&game);
    let walk = game.player.camera().walking() && !typing.now();
    let stick = pad.value(walk.then_some(&*keys));
    let to = match game.player.step(time.delta_secs_f64().min(MAX_DT), stick, view) {
        Ok(to) => to,
        Err(e) => {
            error!("積木停下來了：{e}");
            game.broken = true;
            return;
        }
    };
    for fault in &game.player.out().errors {
        warn!("積木 {} 出錯：{}", fault.block, fault.message);
    }
    if let Some(speaker) = &mut speaker {
        sounds::run(speaker, &game.player.out().sounds);
    }
    if let Some(go) = &game.player.out().scene
        && !scenes.travel(&go.entry, go.secs as f32, go.vars.clone())
    {
        warn!("匯出的內容沒有積木要去的場景：{}", go.entry);
    }
    let Some((at, camera)) = &mut camera else { return };
    if locks(&game) != before {
        (camera.turn, camera.zoom) = (!game.player.camera().lock_turn, !game.player.camera().lock_zoom);
    }
    if to != view {
        let place = |p| out.transform_point3(from_mm(p));
        (camera.target, camera.fov, camera.flat, camera.roll) = (place(to.target), to.fov as f32, to.flat, to.roll as f32);
        **at = looking(place(to.pos), camera.target, camera.roll);
    }
}
