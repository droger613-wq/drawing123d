//! 物件在畫面上的樣子：位置、顯示與顏色。只改積木或節點動過的，其他留給遊戲自己動。

use super::{Game, Measured};
use crate::parts::{Model, Part};
use crate::space::{from_matrix, to_matrix, to_mm};
use bevy::camera::primitives::Aabb;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use geom::Vec3 as Point;
use geom::interact::object_id;
use std::collections::{HashMap, HashSet};

/// 模型裡的物件。
#[derive(Resource, Default)]
pub(super) struct Objects {
    list: HashMap<String, Object>,
    /// 畫出來的形狀屬於哪個物件。
    owner: HashMap<Entity, String>,
    /// 上一次寫的位置；和現在不同就是遊戲自己移動了它。
    written: HashMap<String, Transform>,
    /// 現在藏起來的與換過顏色的。
    hidden: HashSet<String>,
    colors: HashMap<String, String>,
}

struct Object {
    entity: Entity,
    /// 模型裡原來的位置。
    rest: Transform,
    /// 自己的形狀；不含裡面其他物件的。
    shapes: Vec<Shape>,
}

#[derive(Clone)]
struct Shape {
    entity: Entity,
    /// 給複製品用的。
    mesh: Handle<Mesh>,
    /// 原來的材質。
    material: Handle<StandardMaterial>,
    /// 在物件裡的位置。
    at: Transform,
}

/// 積木複製出來的物件。
#[derive(Component)]
pub(super) struct Copied;

impl Objects {
    pub(super) fn owner(&self, shape: Entity) -> Option<&str> {
        self.owner.get(&shape).map(String::as_str)
    }
}

type Drawn<'a> = (&'a Aabb, &'a GlobalTransform, &'a Mesh3d, &'a MeshMaterial3d<StandardMaterial>, Has<SkinnedMesh>);

/// 模型放好、量得到大小之後做一次。
pub(super) fn find_objects(
    parts: Query<(Entity, &Part, &GlobalTransform)>,
    children: Query<&Children>,
    shapes: Query<Drawn>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut game: NonSendMut<Game>,
    mut commands: Commands,
) {
    let mut out = Objects::default();
    for (entity, part, at) in &parts {
        let Some(rest) = game.rest.get(&part.id).copied() else { continue };
        let inverse = at.affine().inverse();
        let mut object = Object { entity, rest, shapes: Vec::new() };
        let mut bounds: Option<(Point, Point)> = None;
        let mut left: Vec<Entity> = children.get(entity).into_iter().flatten().copied().collect();
        while let Some(child) = left.pop() {
            if parts.contains(child) {
                continue;
            }
            left.extend(children.get(child).into_iter().flatten().copied());
            let Ok((area, shape_at, mesh, material, skinned)) = shapes.get(child) else { continue };
            out.owner.insert(child, part.id.clone());
            // 開放的面從背面也點得到
            commands.entity(child).insert(RayCastBackfaces);
            let inside = inverse * shape_at.affine();
            let at = Transform::from_matrix(Mat4::from(inside));
            let mesh = if skinned { stiff(&mesh.0, &mut meshes) } else { mesh.0.clone() };
            object.shapes.push(Shape { entity: child, mesh, material: material.0.clone(), at });
            for i in 0..8 {
                let side = |bit: u8| if i & bit == 0 { -1.0 } else { 1.0 };
                let corner = Vec3::from(area.center) + Vec3::from(area.half_extents) * Vec3::new(side(1), side(2), side(4));
                let p = to_mm(inside.transform_point3(corner));
                let (lo, hi) = bounds.get_or_insert((p, p));
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
        }
        if let Some(bounds) = bounds {
            game.player.set_shape(&part.id, bounds);
        }
        out.list.insert(part.id.clone(), object);
    }
    commands.insert_resource(out);
    commands.remove_resource::<Measured>();
}

/// 人物的網格換成不跟著骨頭的，複製品才會站在自己的位置。
fn stiff(mesh: &Handle<Mesh>, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
    let Some(mut plain) = meshes.get(mesh).cloned() else { return mesh.clone() };
    plain.remove_attribute(Mesh::ATTRIBUTE_JOINT_INDEX);
    plain.remove_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT);
    meshes.add(plain)
}

/// 遊戲自己移動的物件告訴物理，才撞得到別的東西。
pub(super) fn outside(mut game: NonSendMut<Game>, objects: Res<Objects>, parts: Query<&Transform, With<Part>>) {
    if !game.player.has_physics() {
        return;
    }
    for (id, object) in &objects.list {
        let Ok(at) = parts.get(object.entity) else { continue };
        if !near(at, objects.written.get(id).unwrap_or(&object.rest)) {
            game.player.moved_outside(id, to_matrix(at));
        }
    }
}

fn near(a: &Transform, b: &Transform) -> bool {
    let same = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-6);
    same(a.translation, b.translation) && same(a.scale, b.scale) && a.rotation.dot(b.rotation).abs() > 1.0 - 1e-6
}

/// 放進新的複製品、拿掉刪除的，並跟著物理移動。
pub(super) fn copies(
    game: NonSend<Game>,
    mut objects: ResMut<Objects>,
    model: Single<Entity, With<Model>>,
    mut moved: Query<&mut Transform, With<Copied>>,
    mut commands: Commands,
) {
    let list = game.player.copies();
    let gone: Vec<String> = objects.list.keys().filter(|id| id.starts_with('@') && !list.iter().any(|c| c.id == **id)).cloned().collect();
    for id in gone {
        objects.owner.retain(|_, owner| *owner != id);
        if let Some(object) = objects.list.remove(&id) {
            commands.entity(object.entity).despawn();
        }
    }
    for copy in list {
        let at = from_matrix(&copy.world.to_cols_array());
        if let Some(object) = objects.list.get(&copy.id) {
            if let Ok(mut old) = moved.get_mut(object.entity) {
                *old = at;
            }
            continue;
        }
        let Some(source) = objects.list.get(&object_id(&copy.source)) else { continue };
        let mut shapes = source.shapes.clone();
        let entity = commands.spawn((Copied, at, Visibility::default(), ChildOf(*model))).id();
        for shape in &mut shapes {
            let look = (Mesh3d(shape.mesh.clone()), MeshMaterial3d(shape.material.clone()));
            shape.entity = commands.spawn((look, shape.at, RayCastBackfaces, ChildOf(entity))).id();
            objects.owner.insert(shape.entity, copy.id.clone());
        }
        objects.list.insert(copy.id.clone(), Object { entity, rest: at, shapes });
    }
}

/// 位置：和上一次寫的不同才寫，遊戲自己移動或播動畫的物件不會被放回去。
pub(super) fn pose(
    game: NonSend<Game>,
    mut objects: ResMut<Objects>,
    mut parts: Query<&mut Transform, With<Part>>,
) {
    let mut now: HashMap<String, Transform> = game.player.poses().map(|(id, m)| (id, from_matrix(m))).collect();
    for id in objects.written.keys() {
        if let Some(object) = objects.list.get(id).filter(|_| !now.contains_key(id)) {
            now.insert(id.clone(), object.rest);
        }
    }
    for (id, want) in &now {
        let Some(object) = objects.list.get(id) else { continue };
        let before = objects.written.get(id).unwrap_or(&object.rest);
        // 抓在手上的一直寫，正在播的動畫才搶不走
        if (before != want || game.player.holding())
            && let Ok(mut at) = parts.get_mut(object.entity)
        {
            *at = *want;
        }
    }
    objects.written = now;
}

pub(super) fn show(
    game: NonSend<Game>,
    mut objects: ResMut<Objects>,
    mut shapes: Query<&mut Visibility>,
) {
    let now = game.player.hidden();
    for id in now.symmetric_difference(&objects.hidden) {
        for shape in objects.list.get(id).into_iter().flat_map(|o| &o.shapes) {
            if let Ok(mut visible) = shapes.get_mut(shape.entity) {
                *visible = if now.contains(id) { Visibility::Hidden } else { Visibility::Inherited };
            }
        }
    }
    objects.hidden = now;
}

pub(super) fn paint(
    game: NonSend<Game>,
    mut objects: ResMut<Objects>,
    mut shapes: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let now = game.player.colors();
    let before = &objects.colors;
    let changed: HashSet<&String> = now.keys().chain(before.keys()).filter(|id| now.get(*id) != before.get(*id)).collect();
    for id in changed {
        for shape in objects.list.get(id).into_iter().flat_map(|o| &o.shapes) {
            let color = now.get(id).and_then(|c| Srgba::hex(c).ok());
            let painted = color.and_then(|c| {
                let material = materials.get(&shape.material)?.clone();
                let base_color = Color::from(c).with_alpha(material.base_color.alpha());
                Some(materials.add(StandardMaterial { base_color, base_color_texture: None, metallic: 0.0, ..material }))
            });
            if let Ok(mut material) = shapes.get_mut(shape.entity) {
                material.0 = painted.unwrap_or_else(|| shape.material.clone());
            }
        }
    }
    objects.colors = now;
}
