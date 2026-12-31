//! 亮起這一步的零件，並在上方寫名稱。

use super::boxes::Boxes;
use super::panel::Tap;
use super::script::Leave;
use super::{Begin, Guide};
use crate::parts::Part;
use crate::text::font;
use bevy::prelude::*;

const GLOW: Color = Color::srgb(1.0, 0.478, 0.102);
const TAG: Color = Color::srgb(0.84, 0.36, 0.02);
/// 名稱離畫面邊緣至少幾像素。
const SIDE: f32 = 60.0;
const TOP: f32 = 40.0;
const BOTTOM: f32 = 24.0;

#[derive(Resource, Default)]
pub(super) struct Mark {
    root: Option<Entity>,
    /// 亮起來的形狀與原來的材質。
    lit: Vec<(Entity, Handle<StandardMaterial>)>,
    label: Option<Entity>,
}

impl Mark {
    /// 是不是亮起來的零件。
    pub(super) fn has(&self, shape: Entity) -> bool {
        self.lit.iter().any(|(e, _)| *e == shape)
    }
}

type Painted<'w, 's> = Query<'w, 's, &'static mut MeshMaterial3d<StandardMaterial>>;

pub(super) fn add(app: &mut App) {
    app.init_resource::<Mark>().add_observer(begin).add_systems(Update, (glow, label).after(super::tick));
}

fn clear(mark: &mut Mark, painted: &mut Painted, commands: &mut Commands) {
    for (shape, before) in mark.lit.drain(..) {
        // 換場景時已經拿掉了
        if let Ok(mut material) = painted.get_mut(shape) {
            material.0 = before;
        }
    }
    if let Some(label) = mark.label.take() {
        commands.entity(label).despawn();
    }
    mark.root = None;
}

fn begin(
    _: On<Begin>,
    guide: Res<Guide>,
    mut mark: ResMut<Mark>,
    parts: Query<(Entity, &Part)>,
    children: Query<&Children>,
    mut painted: Painted,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    clear(&mut mark, &mut painted, &mut commands);
    let step = guide.now();
    let Some(want) = &step.mark else { return };
    let Some((root, _)) = parts.iter().find(|(_, p)| p.id == want.object) else { return };
    for shape in std::iter::once(root).chain(children.iter_descendants(root)) {
        let Ok(mut now) = painted.get_mut(shape) else { continue };
        // 材質可能和別的物件共用，換成自己的一份才不會一起亮
        let Some(own) = materials.get(&now.0).cloned() else { continue };
        mark.lit.push((shape, now.0.clone()));
        now.0 = materials.add(StandardMaterial { emissive_texture: None, ..own });
    }
    let node = Node {
        position_type: PositionType::Absolute,
        padding: UiRect::axes(px(12), px(6)),
        border_radius: BorderRadius::all(px(8)),
        ..default()
    };
    let words = (Text::new(&want.name), TextLayout::no_wrap(), font(16.0), TextColor(Color::WHITE));
    // 標籤的下緣中央對準零件
    let shift = UiTransform::from_translation(Val2::percent(-50, -100));
    let tap = if step.leave == Leave::Mark { Tap::Next } else { Tap::Nothing };
    let label = commands.spawn((node, shift, tap, BackgroundColor(TAG), Visibility::Hidden)).with_child(words).id();
    (mark.root, mark.label) = (Some(root), Some(label));
}

fn glow(
    time: Res<Time>,
    guide: Res<Guide>,
    mut mark: ResMut<Mark>,
    mut painted: Painted,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    if !guide.on {
        if mark.label.is_some() {
            clear(&mut mark, &mut painted, &mut commands);
        }
        return;
    }
    let level = 0.28 + 0.2 * (time.elapsed_secs_wrapped() * 3.85).sin();
    for (shape, _) in &mark.lit {
        if let Ok(now) = painted.get(*shape)
            && let Some(mut material) = materials.get_mut(&now.0)
        {
            material.emissive = GLOW.to_linear() * level;
        }
    }
}

/// 名稱跟著零件上緣；在鏡頭後面時不顯示。
fn label(
    mark: Res<Mark>,
    boxes: Boxes,
    view: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    window: Single<&Window>,
    mut labels: Query<(&mut Node, &mut Visibility)>,
) {
    let Some((mut node, mut visible)) = mark.label.and_then(|e| labels.get_mut(e).ok()) else { return };
    let top = mark.root.and_then(|e| boxes.of(e)).map(|(low, high)| ((low + high) / 2.0).with_y(high.y));
    let at = top.zip(boxes.model()).map(|(p, model)| model.transform_point(p));
    let eye = view.iter().find(|(c, _)| c.is_active);
    let Some(at) = at.zip(eye).and_then(|(p, (camera, from))| camera.world_to_viewport(from, p).ok()) else {
        *visible = Visibility::Hidden;
        return;
    };
    *visible = Visibility::Inherited;
    node.left = px(at.x.min(window.width() - SIDE).max(SIDE));
    node.top = px(at.y.min(window.height() - BOTTOM).max(TOP));
}
