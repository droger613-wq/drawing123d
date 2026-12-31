//! 模型與裡面的物件。

use crate::scenes::{Enter, Scenes};
use bevy::gltf::{GltfAssetLabel, GltfExtras};
use bevy::prelude::*;
use bevy::world_serialization::{WorldAsset, WorldInstanceReady};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) const SCENE: &str = "embedded://drawing123d/scene.glb";

/// 整個模型的最上層；移動、旋轉或放大它就是整個一起動。換場景後是新的一個，位置照舊。
#[derive(Component)]
pub struct Model;

/// Drawing123D 裡的一個物件、群組或組裝零件。
///
/// 改模型後重新匯出，同一個物件的 `id` 不會變；`name` 是取的名稱，可能重複。
#[derive(Component, Clone, Debug, PartialEq, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    /// 在 Drawing123D 填的自訂屬性，值都是文字；用 [`Part::get`]、[`Part::number`] 讀。
    #[serde(default)]
    pub props: BTreeMap<String, String>,
}

impl Part {
    /// 自訂屬性的值；沒有這個屬性時是 `None`。
    pub fn get(&self, name: &str) -> Option<&str> {
        self.props.get(name).map(String::as_str)
    }

    /// 自訂屬性當成數字；沒有這個屬性或不是數字時是 `None`。
    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name)?.trim().parse().ok()
    }
}

/// 模型放好了，物件都找得到了；每次換場景都會再發一次。
#[derive(Event)]
pub struct ModelReady;

#[derive(Deserialize)]
struct Extras {
    d123: Part,
}

pub(crate) fn add(app: &mut App) {
    app.add_systems(Startup, load).add_systems(Update, enter.run_if(resource_exists_and_changed::<Enter>));
}

/// 每個場景的模型；一直留著，換場景時不用再讀檔。
#[derive(Resource)]
struct Files(Vec<Handle<WorldAsset>>);

fn load(mut commands: Commands, assets: Res<AssetServer>, scenes: Res<Scenes>) {
    let files: Vec<_> = (0..scenes.list().len()).map(|i| assets.load(GltfAssetLabel::Scene(i).from_asset(SCENE))).collect();
    commands.spawn((Model, WorldAssetRoot(files[scenes.current()].clone()))).observe(name_parts);
    commands.insert_resource(Files(files));
}

fn enter(enter: Res<Enter>, files: Res<Files>, old: Query<(Entity, &Transform), With<Model>>, mut commands: Commands) {
    let mut at = Transform::default();
    for (model, place) in &old {
        at = *place;
        commands.entity(model).despawn();
    }
    commands.spawn((Model, at, WorldAssetRoot(files.0[enter.scene].clone()))).observe(name_parts);
}

fn name_parts(
    ready: On<WorldInstanceReady>,
    children: Query<&Children>,
    extras: Query<&GltfExtras>,
    enter: Option<Res<Enter>>,
    mut commands: Commands,
) {
    for entity in children.iter_descendants(ready.entity) {
        let Ok(extras) = extras.get(entity) else { continue };
        if let Ok(Extras { d123 }) = serde_json::from_str(&extras.value) {
            if let Some(land) = enter.as_ref().and_then(|e| e.land.as_ref()).filter(|l| l.object == d123.id) {
                commands.entity(entity).insert(Transform::from_matrix(Mat4::from_cols_array(&land.place)));
            }
            commands.entity(entity).insert(d123);
        }
    }
    commands.trigger(ModelReady);
}
