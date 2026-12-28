//! 動畫段落：用名稱播放，一次一段。

use crate::parts::{ModelReady, SCENE};
use crate::setup::ClipSetup;
use bevy::animation::AnimationTargetId;
use bevy::gltf::GltfAssetLabel;
use bevy::prelude::*;

/// 一段動畫。
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    pub name: String,
    /// 播完從頭再來。
    pub repeat: bool,
}

/// 模型的動畫。
///
/// ```ignore
/// fn open(mut clips: ResMut<Clips>) {
///     clips.play("開門");
/// }
/// ```
#[derive(Resource, Default)]
pub struct Clips {
    list: Vec<Clip>,
    playing: Option<usize>,
    paused: bool,
    /// 換段或重播時加一。
    started: u32,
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

    fn begin(&mut self, clip: Option<usize>) {
        self.playing = clip;
        self.paused = false;
        self.started = self.started.wrapping_add(1);
    }
}

#[derive(Resource)]
struct Graph {
    graph: Handle<AnimationGraph>,
    nodes: Vec<AnimationNodeIndex>,
    files: Vec<Handle<AnimationClip>>,
}

/// 動畫會動到的物件原來的位置，換段時先放回去。
#[derive(Component)]
struct Rest(Transform);

pub(crate) fn add(app: &mut App, clips: Vec<ClipSetup>, autoplay: bool) {
    let list: Vec<Clip> = clips.into_iter().map(|c| Clip { id: c.id, name: c.name, repeat: c.repeat }).collect();
    let playing = (autoplay && !list.is_empty()).then_some(0);
    app.insert_resource(Clips { list, playing, ..default() })
        .add_systems(Startup, load)
        .add_observer(connect)
        .add_systems(Update, apply);
}

fn load(mut commands: Commands, assets: Res<AssetServer>, clips: Res<Clips>, mut graphs: ResMut<Assets<AnimationGraph>>) {
    let files: Vec<Handle<AnimationClip>> =
        (0..clips.list.len()).map(|i| assets.load(GltfAssetLabel::Animation(i).from_asset(SCENE))).collect();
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
        if graph.files.iter().filter_map(|f| files.get(f)).any(|f| f.curves_for_target(*target).is_some()) {
            commands.entity(entity).insert(Rest(*at));
        }
    }
    // 讓 `apply` 從這裡開始播
    clips.set_changed();
}

fn apply(
    clips: Res<Clips>,
    graph: Res<Graph>,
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
    for mut player in &mut players {
        if restart {
            player.stop_all();
            if let Some(i) = clips.playing {
                let clip = player.start(graph.nodes[i]);
                if clips.list[i].repeat {
                    clip.repeat();
                }
            }
        }
        if clips.paused {
            player.pause_all();
        } else {
            player.resume_all();
        }
    }
}
