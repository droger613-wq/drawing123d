//! 解說裡人物的演出。每一步的每一種演法在匯出時就算好，這裡只挑該演哪一種、放到第幾秒。

use super::script::{Step, Take};
use super::{Begin, Guide};
use crate::clips::{self, Graph};
use crate::parts::ModelReady;
use crate::scenes::Enter;
use bevy::camera::visibility::{DynamicSkinnedMeshBounds, NoFrustumCulling};
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;

/// 和這一步的動畫動到同一個物件時，照人物的。
const HEAVY: f32 = 1e6;

/// 正在演的：在 `scene.glb` 裡的第幾段，以及重複的那一段時間。
#[derive(Resource, Default)]
struct Acting(Vec<super::script::Reel>);

pub(super) fn add(app: &mut App) {
    app.init_resource::<Acting>()
        .add_observer(loosen)
        .add_observer(begin)
        .add_systems(Update, (|mut now: ResMut<Acting>| now.0.clear()).run_if(resource_exists_and_changed::<Enter>).before(play))
        .add_systems(Update, play.after(clips::apply).run_if(|guide: Res<Guide>| guide.on));
}

/// 人物會走出原來的範圍，所以一直都畫；範圍用站好的樣子算。
fn loosen(_: On<ModelReady>, skins: Query<Entity, With<SkinnedMesh>>, mut commands: Commands) {
    for skin in &skins {
        commands.entity(skin).remove::<DynamicSkinnedMeshBounds>().insert(NoFrustumCulling);
    }
}

fn begin(_: On<Begin>, mut guide: ResMut<Guide>, mut now: ResMut<Acting>) {
    let takes = &guide.script.acts[guide.now().scene];
    let take = take_for(takes, &guide.script.steps, &guide.run.trail, guide.run.at);
    now.0 = take.map(|t| t.reels.clone()).unwrap_or_default();
    let cue = take.map_or(0.0, |t| t.cue);
    guide.cue = cue;
}

/// 播第 `at` 步時演哪一種；`trail` 是走過的步驟。
fn take_for<'a>(takes: &'a [Take], steps: &[Step], trail: &[usize], at: usize) -> Option<&'a Take> {
    let (mut from, mut take) = (None, None);
    // 離開過這個場景
    let mut away = false;
    for step in trail.iter().copied().chain([at]) {
        if steps[step].scene != steps[at].scene {
            away = from.is_some();
            continue;
        }
        let mut same = takes.iter().enumerate().filter(|(_, t)| t.step == step);
        // 演法太多時沒有全部放進檔案，用同一步的第一種
        let first = same.clone().next();
        take = same.find(|(_, t)| t.from.contains(&(from, away))).or(first);
        if let Some((i, _)) = take {
            (from, away) = (Some(i), false);
        }
    }
    take.map(|(_, t)| t)
}

/// 演完之後一直重複最後一段。
fn act_time(t: f32, (start, end): (f32, f32)) -> f32 {
    if t <= end || end <= start { t.min(end) } else { start + (t - start) % (end - start) }
}

/// 疊在這一步的動畫上。
fn play(guide: Res<Guide>, now: Res<Acting>, graph: Res<Graph>, mut players: Query<&mut AnimationPlayer, With<AnimationGraphHandle>>) {
    let secs = (guide.run.secs - guide.run.lead).max(0.0);
    for mut player in &mut players {
        for reel in &now.0 {
            let node = graph.node(reel.file);
            // 換步驟時 `clips::apply` 會全部停掉，再重新開始
            if !player.is_playing_animation(node) {
                player.start(node).set_weight(HEAVY).pause();
            }
            if let Some(act) = player.animation_mut(node) {
                act.set_seek_time(act_time(secs, reel.again));
            }
        }
    }
}
