//! 人物：讓身上有骨架的人物做自己的動作。

use crate::clips::{self, Graph};
use crate::parts::ModelReady;
use crate::scenes::{Enter, Scenes};
use crate::setup::SceneSetup;
use bevy::animation::AnimationTargetId;
use bevy::camera::visibility::{DynamicSkinnedMeshBounds, NoFrustumCulling};
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;

/// 人物的一段動作。
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub id: String,
    pub name: String,
}

/// 一個人物；`id` 和 [`Part`](crate::Part) 的一樣，要走動就移動那個物件。
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub id: String,
    pub name: String,
    pub motions: Vec<Motion>,
}

/// 現在這個場景的人物。
///
/// ```ignore
/// fn walk(mut figures: ResMut<Figures>) {
///     figures.play("工人", "走路");
/// }
/// ```
#[derive(Resource, Default)]
pub struct Figures {
    list: Vec<Figure>,
    now: Vec<Now>,
}

/// 一個人物正在做什麼。
#[derive(Clone, Default)]
struct Now {
    /// 每一段動作在 `scene.glb` 裡是第幾段。
    files: Vec<usize>,
    /// 一直重複的。
    keep: Option<usize>,
    /// 只做一次的，做完回到一直重複的。
    once: Option<usize>,
    /// 要從頭開始。
    fresh: bool,
}

impl Figures {
    pub fn list(&self) -> &[Figure] {
        &self.list
    }

    /// 一直重複一段動作；人物和動作都可以用名稱或 id。已經在做同一段時照常繼續。
    /// 沒有這個人物或這段動作時回傳 `false`。
    pub fn play(&mut self, figure: &str, motion: &str) -> bool {
        let Some((at, motion)) = self.find(figure, motion) else { return false };
        let now = &mut self.now[at];
        if now.keep != Some(motion) {
            now.keep = Some(motion);
            now.fresh |= now.once.is_none();
        }
        true
    }

    /// 從頭做一次，做完回到原來一直重複的動作；沒有就站好。
    pub fn once(&mut self, figure: &str, motion: &str) -> bool {
        let Some((at, motion)) = self.find(figure, motion) else { return false };
        (self.now[at].once, self.now[at].fresh) = (Some(motion), true);
        true
    }

    /// 停下來站好。
    pub fn stop(&mut self, figure: &str) {
        if let Some(at) = self.place(figure) {
            let now = &mut self.now[at];
            (now.keep, now.once, now.fresh) = (None, None, true);
        }
    }

    /// 正在做的動作；站著時是 `None`。
    pub fn playing(&self, figure: &str) -> Option<&Motion> {
        let at = self.place(figure)?;
        self.list[at].motions.get(self.now[at].motion()?)
    }

    fn place(&self, figure: &str) -> Option<usize> {
        self.list.iter().position(|f| f.id == figure || f.name == figure)
    }

    fn find(&self, figure: &str, motion: &str) -> Option<(usize, usize)> {
        let at = self.place(figure)?;
        let motions = &self.list[at].motions;
        Some((at, motions.iter().position(|m| m.id == motion || m.name == motion)?))
    }

    /// 換成這個場景的人物，都站好。
    fn enter(scene: &SceneSetup) -> Self {
        let motions = |f: &crate::setup::FigureSetup| f.motions.iter().map(|m| Motion { id: m.id.clone(), name: m.name.clone() }).collect();
        let files = |f: &crate::setup::FigureSetup| f.motions.iter().map(|m| m.file).collect();
        Self {
            list: scene.figures.iter().map(|f| Figure { id: f.id.clone(), name: f.name.clone(), motions: motions(f) }).collect(),
            now: scene.figures.iter().map(|f| Now { files: files(f), ..default() }).collect(),
        }
    }
}

impl Now {
    fn motion(&self) -> Option<usize> {
        self.once.or(self.keep)
    }
}

/// 第幾個人物的骨頭，以及站好時的位置。
#[derive(Component)]
struct Stand(usize, Transform);

pub(crate) fn add(app: &mut App, scene: &SceneSetup) {
    app.insert_resource(Figures::enter(scene))
        .add_observer(loosen)
        .add_observer(connect)
        .add_systems(Update, enter.run_if(resource_exists_and_changed::<Enter>).before(clips::apply))
        .add_systems(Update, apply.after(clips::apply).run_if(|scenes: Res<Scenes>| !scenes.touring()));
}

/// 人物會走出原來的範圍，所以一直都畫；範圍用站好的樣子算。
fn loosen(_: On<ModelReady>, skins: Query<Entity, With<SkinnedMesh>>, mut commands: Commands) {
    for skin in &skins {
        commands.entity(skin).remove::<DynamicSkinnedMeshBounds>().insert(NoFrustumCulling);
    }
}

fn enter(enter: Res<Enter>, scenes: Res<Scenes>, mut figures: ResMut<Figures>) {
    *figures = Figures::enter(scenes.setup(enter.scene));
}

/// 記下骨頭站好時的位置，從頭開始。
fn connect(
    _: On<ModelReady>,
    named: Query<(Entity, &Transform, &AnimationTargetId)>,
    graph: Res<Graph>,
    files: Res<Assets<AnimationClip>>,
    mut figures: ResMut<Figures>,
    mut commands: Commands,
) {
    for (at, now) in figures.now.iter_mut().enumerate() {
        for (entity, stand, target) in &named {
            if now.files.iter().filter_map(|i| files.get(graph.file(*i))).any(|f| f.curves_for_target(*target).is_some()) {
                commands.entity(entity).insert(Stand(at, *stand));
            }
        }
        now.fresh = true;
    }
}

fn apply(
    graph: Res<Graph>,
    mut figures: ResMut<Figures>,
    mut players: Query<&mut AnimationPlayer, With<AnimationGraphHandle>>,
    mut bones: Query<(&mut Transform, &Stand)>,
) {
    if players.is_empty() {
        return;
    }
    for at in 0..figures.now.len() {
        let once = figures.now[at].once.map(|i| graph.node(figures.now[at].files[i]));
        if !figures.now[at].fresh {
            let done = once.is_some_and(|n| players.iter().all(|p| p.animation(n).is_none_or(|a| a.is_finished())));
            if !done {
                continue;
            }
            figures.now[at].once = None;
        }
        let now = &mut figures.now[at];
        now.fresh = false;
        for (mut bone, stand) in &mut bones {
            if stand.0 == at {
                *bone = stand.1;
            }
        }
        for mut player in &mut players {
            for file in &now.files {
                player.stop(graph.node(*file));
            }
            let Some(motion) = now.motion() else { continue };
            let animation = player.start(graph.node(now.files[motion]));
            if now.once.is_none() {
                animation.repeat();
            }
        }
    }
}
