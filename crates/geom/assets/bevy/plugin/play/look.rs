//! 物件在畫面上的樣子：位置、顯示與顏色。只改積木或節點動過的，其他留給遊戲自己動。

use super::space::{from_matrix, to_mm};
use super::{Game, Measured};
use crate::parts::Part;
use bevy::camera::primitives::Aabb;
use bevy::prelude::*;
use geom::Vec3 as Point;
use std::collections::{HashMap, HashSet};

/// 模型裡的物件。
#[derive(Resource, Default)]
pub(super) struct Objects {
    list: HashMap<String, Object>,
    /// 畫出來的形狀屬於哪個物件。
    owner: HashMap<Entity, String>,
}

struct Object {
    entity: Entity,
    /// 模型裡原來的位置。
    rest: Transform,
    /// 自己的形狀與原來的材質；不含裡面其他物件的。
    shapes: Vec<(Entity, Handle<StandardMaterial>)>,
}

impl Objects {
    pub(super) fn owner(&self, shape: Entity) -> Option<&str> {
        self.owner.get(&shape).map(String::as_str)
    }
}

type Shape<'a> = (&'a Aabb, &'a GlobalTransform, &'a MeshMaterial3d<StandardMaterial>);

/// 模型放好、量得到大小之後做一次。
pub(super) fn find_objects(
    parts: Query<(Entity, &Part, &GlobalTransform)>,
    children: Query<&Children>,
    shapes: Query<Shape>,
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
            let Ok((area, shape_at, material)) = shapes.get(child) else { continue };
            object.shapes.push((child, material.0.clone()));
            out.owner.insert(child, part.id.clone());
            // 開放的面從背面也點得到
            commands.entity(child).insert(RayCastBackfaces);
            let inside = inverse * shape_at.affine();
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

/// 位置：和上一次寫的不同才寫，遊戲自己移動或播動畫的物件不會被放回去。
pub(super) fn pose(
    game: NonSend<Game>,
    objects: Res<Objects>,
    mut moved: Local<HashMap<String, Transform>>,
    mut parts: Query<&mut Transform, With<Part>>,
) {
    let mut now: HashMap<String, Transform> = game.player.poses().map(|(id, m)| (id, from_matrix(m))).collect();
    for id in moved.keys() {
        if let Some(object) = objects.list.get(id).filter(|_| !now.contains_key(id)) {
            now.insert(id.clone(), object.rest);
        }
    }
    for (id, want) in &now {
        let Some(object) = objects.list.get(id) else { continue };
        let before = moved.get(id).unwrap_or(&object.rest);
        // 抓在手上的一直寫，正在播的動畫才搶不走
        if (before != want || game.player.holding())
            && let Ok(mut at) = parts.get_mut(object.entity)
        {
            *at = *want;
        }
    }
    *moved = now;
}

pub(super) fn show(
    game: NonSend<Game>,
    objects: Res<Objects>,
    mut before: Local<HashSet<String>>,
    mut shapes: Query<&mut Visibility>,
) {
    let now = game.player.hidden();
    for id in now.symmetric_difference(&before) {
        for (shape, _) in objects.list.get(id).into_iter().flat_map(|o| &o.shapes) {
            if let Ok(mut visible) = shapes.get_mut(*shape) {
                *visible = if now.contains(id) { Visibility::Hidden } else { Visibility::Inherited };
            }
        }
    }
    *before = now;
}

pub(super) fn paint(
    game: NonSend<Game>,
    objects: Res<Objects>,
    mut before: Local<HashMap<String, String>>,
    mut shapes: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let now = game.player.colors();
    let changed: HashSet<&String> = now.keys().chain(before.keys()).filter(|id| now.get(*id) != before.get(*id)).collect();
    for id in changed {
        for (shape, original) in objects.list.get(id).into_iter().flat_map(|o| &o.shapes) {
            let color = now.get(id).and_then(|c| Srgba::hex(c).ok());
            let painted = color.and_then(|c| {
                let material = materials.get(original)?.clone();
                let base_color = Color::from(c).with_alpha(material.base_color.alpha());
                Some(materials.add(StandardMaterial { base_color, base_color_texture: None, metallic: 0.0, ..material }))
            });
            if let Ok(mut material) = shapes.get_mut(*shape) {
                material.0 = painted.unwrap_or_else(|| original.clone());
            }
        }
    }
    *before = now;
}
