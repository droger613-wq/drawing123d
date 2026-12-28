//! 模型與裡面的物件。

use bevy::gltf::{GltfAssetLabel, GltfExtras};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use serde::Deserialize;

pub(crate) const SCENE: &str = "embedded://drawing123d/scene.glb";

/// 整個模型的最上層；移動、旋轉或放大它就是整個一起動。
#[derive(Component)]
pub struct Model;

/// Drawing123D 裡的一個物件、群組或組裝零件。
///
/// 改模型後重新匯出，同一個物件的 `id` 不會變；`name` 是取的名稱，可能重複。
#[derive(Component, Clone, Debug, PartialEq, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
}

/// 模型放好了，物件都找得到了。
#[derive(Event)]
pub struct ModelReady;

#[derive(Deserialize)]
struct Extras {
    d123: Part,
}

pub(crate) fn add(app: &mut App) {
    app.add_systems(Startup, load);
}

fn load(mut commands: Commands, assets: Res<AssetServer>) {
    let scene = assets.load(GltfAssetLabel::Scene(0).from_asset(SCENE));
    commands.spawn((Model, WorldAssetRoot(scene))).observe(name_parts);
}

fn name_parts(
    ready: On<WorldInstanceReady>,
    children: Query<&Children>,
    extras: Query<&GltfExtras>,
    mut commands: Commands,
) {
    for entity in children.iter_descendants(ready.entity) {
        let Ok(extras) = extras.get(entity) else { continue };
        if let Ok(Extras { d123 }) = serde_json::from_str(&extras.value) {
            commands.entity(entity).insert(d123);
        }
    }
    commands.trigger(ModelReady);
}
