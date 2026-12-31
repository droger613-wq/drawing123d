//! 動畫段落：用名稱播放，一次一段。

use crate::parts::{ModelReady, SCENE};
use crate::scenes::{Enter, Scenes};
use crate::setup::SceneSetup;
use bevy::animation::AnimationTargetId;
use bevy::gltf::GltfAssetLabel;
use bevy::prelude::*;
use std::ops::Range;

/// 一段動畫。
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    pub name: String,
    /// 播完從頭再來。
    pub repeat: bool,
}

/// 現在這個場景的動畫。
///
/// ```ignore
/// fn open(mut clips: ResMut<Clips>) {
///     clips.play("開門");
/// }
/// ```
#[derive(Resource, Default)]
pub struct Clips {
    list: Vec<Clip>,
    /// 每一段在 `scene.glb` 裡是第幾段。
    files: Vec<usize>,
    playing: Option<usize>,
    paused: bool,
    /// 換段或重播時加一。
    started: u32,
    /// 解說播的：只播一次；`ended` 是停在播完的樣子。
    cued: bool,
    ended: bool,
    /// 這個場景裡人物演出的動畫，在 `scene.glb` 裡是哪幾段。
    acts: Range<usize>,
}

impl Clips {
    pub fn list(&self) -> &[Clip] {
        &self.list
    }

    /// 從頭播放；`clip` 是名稱或 id。沒有這一段時回傳 `false`，照舊播原來的。
    pub fn play(&mut self, clip: &str) -> bool {
        let found = self.list.iter().position(|c| c.id == clip || c.name == clip);
        if found.is_some() {
            self.begin(found);
        }
        found.is_some()
    }

    /// 停止並回到原來的位置。
    pub fn stop(&mut self) {
        self.begin(None);
    }

    /// 暫停或繼續。
    pub fn pause(&mut self, on: bool) {
        self.paused = on;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// 正在播的（包括暫停和播完停在最後的）。
    pub fn playing(&self) -> Option<&Clip> {
        self.list.get(self.playing?)
    }

    /// 換成這個場景的動畫。
    fn enter(&mut self, scene: &SceneSetup, auto: bool) {
        self.list = scene.clips.iter().map(|c| Clip { id: c.id.clone(), name: c.name.clone(), repeat: c.repeat }).collect();
        self.files = scene.clips.iter().map(|c| c.file).collect();
        self.acts = scene.acts.clone();
        self.begin((auto && !self.list.is_empty()).then_some(0));
    }

    /// 解說換了一步：停在 `clip` 的開頭，`end` 時停在播完的樣子。
    pub(crate) fn cue(&mut self, clip: Option<&str>, end: bool) {
        self.begin(clip.and_then(|id| self.list.iter().position(|c| c.id == id)));
        (self.cued, self.paused, self.ended) = (true, true, end);
    }

    fn begin(&mut self, clip: Option<usize>) {
        self.playing = clip;
        self.paused = false;
        (self.cued, self.ended) = (false, false);
        self.started = self.started.wrapping_add(1);
    }
}

/// 進場景時要不要自己播。
#[derive(Resource, Clone, Copy)]
pub(crate) struct Auto {
    pub(crate) on: bool,
    /// 有執行積木；有積木的場景由積木決定。
    pub(crate) play: bool,
}

impl Auto {
    /// 這個場景要不要自己播；解說時由解說決定。
    fn plays(self, scene: &SceneSetup, touring: bool) -> bool {
        self.on && !touring && !(self.play && scene.logic)
    }
}

/// 全部場景的動畫。
#[derive(Resource)]
pub(crate) struct Graph {
    graph: Handle<AnimationGraph>,
    nodes: Vec<AnimationNodeIndex>,
    files: Vec<Handle<AnimationClip>>,
}

impl Graph {
    /// `scene.glb` 的第 `file` 段。
    pub(crate) fn node(&self, file: usize) -> AnimationNodeIndex {
        self.nodes[file]
    }

    pub(crate) fn file(&self, file: usize) -> &Handle<AnimationClip> {
        &self.files[file]
    }
}

/// 動畫會動到的物件原來的位置，換段時先放回去。
#[derive(Component)]
pub(crate) struct Rest(Transform);

pub(crate) fn add(app: &mut App, scene: &SceneSetup, auto: Auto, touring: bool) {
    let mut clips = Clips::default();
    clips.enter(scene, auto.plays(scene, touring));
    app.insert_resource(clips)
        .insert_resource(auto)
        .add_systems(Startup, load)
        .add_observer(connect)
        .add_systems(Update, (enter.run_if(resource_exists_and_changed::<Enter>), apply).chain());
}

fn enter(enter: Res<Enter>, scenes: Res<Scenes>, auto: Res<Auto>, mut clips: ResMut<Clips>) {
    let scene = scenes.setup(enter.scene);
    clips.enter(scene, auto.plays(scene, scenes.touring()));
}

fn load(mut commands: Commands, assets: Res<AssetServer>, scenes: Res<Scenes>, mut graphs: ResMut<Assets<AnimationGraph>>) {
    let files: Vec<Handle<AnimationClip>> =
        (0..scenes.animations()).map(|i| assets.load(GltfAssetLabel::Animation(i).from_asset(SCENE))).collect();
    let (graph, nodes) = AnimationGraph::from_clips(files.iter().cloned());
    commands.insert_resource(Graph { graph: graphs.add(graph), nodes, files });
}

fn connect(
    _: On<ModelReady>,
    players: Query<Entity, With<AnimationPlayer>>,
    named: Query<(Entity, &Transform, &AnimationTargetId)>,
    graph: Res<Graph>,
    files: Res<Assets<AnimationClip>>,
    mut clips: ResMut<Clips>,
    mut commands: Commands,
) {
    for player in &players {
        commands.entity(player).insert(AnimationGraphHandle(graph.graph.clone()));
    }
    // 只記真的有動畫的，其他物件讓遊戲自己移動
    for (entity, at, target) in &named {
        let own = clips.files.iter().copied().chain(clips.acts.clone());
        if own.filter_map(|i| files.get(graph.files.get(i)?)).any(|f| f.curves_for_target(*target).is_some()) {
            commands.entity(entity).insert(Rest(*at));
        }
    }
    // 讓 `apply` 從這裡開始播
    clips.started = clips.started.wrapping_add(1);
}

pub(crate) fn apply(
    clips: Res<Clips>,
    graph: Res<Graph>,
    files: Res<Assets<AnimationClip>>,
    mut started: Local<Option<u32>>,
    mut players: Query<&mut AnimationPlayer, With<AnimationGraphHandle>>,
    mut moved: Query<(&mut Transform, &Rest)>,
) {
    if !clips.is_changed() || players.is_empty() {
        return;
    }
    let restart = *started != Some(clips.started);
    *started = Some(clips.started);
    if restart {
        for (mut at, rest) in &mut moved {
            *at = rest.0;
        }
    }
    let file = clips.playing.map(|i| clips.files[i]);
    for mut player in &mut players {
        if restart {
            // 人物自己的動作不歸這裡管
            for file in clips.files.iter().copied().chain(clips.acts.clone()) {
                player.stop(graph.nodes[file]);
            }
        }
        let (Some(i), Some(file)) = (clips.playing, file) else { continue };
        let node = graph.nodes[file];
        if restart {
            let clip = player.start(node);
            if clips.ended {
                clip.seek_to(files.get(&graph.files[file]).map_or(0.0, AnimationClip::duration));
            } else if clips.list[i].repeat && !clips.cued {
                clip.repeat();
            }
        }
        if let Some(clip) = player.animation_mut(node) {
            if clips.paused { clip.pause() } else { clip.resume() };
        }
    }
}
