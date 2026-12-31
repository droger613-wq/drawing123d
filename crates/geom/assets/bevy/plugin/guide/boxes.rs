//! 物件現在的範圍。

use crate::camera::grow;
use crate::parts::Model;
use bevy::camera::primitives::Aabb;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

#[derive(SystemParam)]
pub(super) struct Boxes<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    meshes: Query<'w, 's, &'static Aabb, With<Mesh3d>>,
    model: Query<'w, 's, Entity, With<Model>>,
    places: TransformHelper<'w, 's>,
}

impl Boxes<'_, '_> {
    /// 現在的位置，這一幀剛改過的也算。
    fn place(&self, entity: Entity) -> Option<GlobalTransform> {
        self.places.compute_global_transform(entity).ok()
    }

    /// 模型的位置。
    pub(super) fn model(&self) -> Option<GlobalTransform> {
        self.place(self.model.iter().next()?)
    }

    /// 模型座標裡最低與最高的角；裡面沒有形狀時是 `None`。
    pub(super) fn of(&self, entity: Entity) -> Option<(Vec3, Vec3)> {
        let into = self.model()?.affine().inverse();
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for part in std::iter::once(entity).chain(self.children.iter_descendants(entity)) {
            if let (Ok(bounds), Some(at)) = (self.meshes.get(part), self.place(part)) {
                grow(&mut low, &mut high, bounds, &(into * at.affine()));
            }
        }
        (low.x <= high.x).then_some((low, high))
    }

    /// 模型座標的移動換成 `entity` 上一層的。
    pub(super) fn slide(&self, entity: Entity, by: Vec3) -> Option<Vec3> {
        let parent = self.place(self.parents.get(entity).ok()?.parent())?;
        Some(parent.affine().inverse().transform_vector3(self.model()?.affine().transform_vector3(by)))
    }
}
