//! 開場鏡頭、玩家轉動與縮放，以及跟著模型大小調整的燈光。

use crate::parts::{Model, ModelReady};
use crate::scenes::{Enter, Scenes, Shown};
use crate::setup::CameraSetup;
use bevy::camera::ScalingMode;
use bevy::camera::primitives::Aabb;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::light::{CascadeShadowConfig, CascadeShadowConfigBuilder};
use bevy::math::Affine3A;
use bevy::prelude::*;
use std::collections::HashSet;
use std::f32::consts::{PI, TAU};

/// 沒有存開場鏡頭時用的視角（度）。
const PLAIN_FOV: f32 = 40.0;
/// 仰角停在快到正上方的地方，才不會翻過去。
const STEEPEST: f32 = 0.499 * PI;
/// 滾輪一格縮放多少。
const ZOOM: f32 = 0.95;
/// 一格相當於幾個像素（觸控板）。
const PIXELS_PER_LINE: f32 = 30.0;

/// 看著 `target` 的鏡頭，玩家可以轉動、縮放。位置改 `Transform`，看的地方改 `target`。
#[derive(Component)]
pub struct ModelCamera {
    pub target: Vec3,
    /// 玩家能不能轉動。
    pub turn: bool,
    /// 玩家能不能縮放與平移。
    pub zoom: bool,
    /// 正中央正方形的視角（度）；直式畫面兩側才不會被切掉。
    pub fov: f32,
    /// 2D：遠近一樣大。
    pub flat: bool,
    /// 左右傾斜（度），像歪頭；正的是往右歪。
    pub roll: f32,
}

#[derive(Resource)]
struct Opening(CameraSetup);

/// 模型還沒量過大小。
#[derive(Resource)]
struct Unmeasured;

/// 剛量完大小；執行互動的程式接著找物件。
#[derive(Resource)]
pub(crate) struct Measured;

/// 正在拖物件或按按鈕時，鏡頭不跟著轉。
#[derive(Resource, Default)]
pub(crate) struct Hands {
    pub(crate) busy: bool,
    /// 按在搖桿與按鈕上的手指與滑鼠；其他手指照常轉鏡頭。
    pub(crate) fingers: HashSet<u64>,
    pub(crate) mouse: bool,
}

/// 模型多大（公尺），用來決定看多遠。
#[derive(Resource)]
pub(crate) struct Reach(f32);

pub(crate) fn add(app: &mut App, setup: CameraSetup, camera: bool, light: bool) {
    app.insert_resource(Opening(setup))
        .insert_resource(Reach(1.0))
        .init_resource::<Hands>()
        .add_observer(|_: On<ModelReady>, mut commands: Commands| commands.insert_resource(Unmeasured))
        .add_systems(Update, enter.run_if(resource_exists_and_changed::<Enter>).before(measure))
        .add_systems(Update, measure.run_if(resource_exists::<Unmeasured>));
    if light {
        app.insert_resource(GlobalAmbientLight { brightness: 250.0, ..default() }).add_systems(Startup, spawn_light);
    }
    if camera {
        app.insert_resource(ClearColor(Color::srgb_u8(0xee, 0xf1, 0xf5)))
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, (control, project).chain().after(measure));
    }
}

fn spawn_light(mut commands: Commands) {
    let light = DirectionalLight { shadow_maps_enabled: true, ..default() };
    commands.spawn((light, Transform::from_xyz(1.5, 6.0, 4.5).looking_at(Vec3::ZERO, Vec3::Y)));
}

fn spawn_camera(mut commands: Commands, opening: Res<Opening>) {
    commands.spawn((Camera3d::default(), opened(&opening.0)));
}

/// 換場景：鏡頭從新場景的開場鏡頭開始。
fn enter(
    enter: Res<Enter>,
    scenes: Res<Scenes>,
    mut opening: ResMut<Opening>,
    mut cameras: Query<(&mut Transform, &mut ModelCamera)>,
    mut commands: Commands,
) {
    opening.0 = scenes.setup(enter.scene).camera.clone();
    commands.remove_resource::<Unmeasured>();
    for (mut at, mut camera) in &mut cameras {
        (*at, *camera) = opened(&opening.0);
    }
}

fn opened(setup: &CameraSetup) -> (Transform, ModelCamera) {
    let (at, camera) = match setup.start {
        Some(shot) => {
            let (pos, target) = (Vec3::from(shot.pos), Vec3::from(shot.target));
            (looking(pos, target, shot.roll), (target, shot.fov, shot.flat, shot.roll))
        }
        None => (looking(Vec3::ONE, Vec3::ZERO, 0.0), (Vec3::ZERO, PLAIN_FOV, false, 0.0)),
    };
    let (target, fov, flat, roll) = camera;
    (at, ModelCamera { target, turn: !setup.lock_turn, zoom: !setup.lock_zoom, fov, flat, roll })
}

/// 站在 `pos` 看著 `target`，往右歪 `roll` 度。
pub(crate) fn looking(pos: Vec3, target: Vec3, roll: f32) -> Transform {
    // 正上方往下看時沒有「上」，用 -Z
    let up = if (target - pos).cross(Vec3::Y).length() < 1e-4 * pos.distance(target) { Vec3::NEG_Z } else { Vec3::Y };
    let mut at = Transform::from_translation(pos).looking_at(target, up);
    at.rotate_local_z(-roll.to_radians());
    at
}

/// 模型畫得出來之後量一次大小：沒有開場鏡頭時對準整個模型，陰影也照大小調整。
fn measure(
    mut commands: Commands,
    model: Query<Entity, With<Model>>,
    children: Query<&Children>,
    meshes: Query<Option<(&Aabb, &GlobalTransform)>, With<Mesh3d>>,
    opening: Res<Opening>,
    mut reach: ResMut<Reach>,
    mut cameras: Query<(&mut Transform, &mut ModelCamera)>,
    mut lights: Query<(&mut DirectionalLight, &mut CascadeShadowConfig)>,
) {
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for part in model.iter().flat_map(|m| children.iter_descendants(m)) {
        match meshes.get(part) {
            Ok(Some((bounds, at))) => grow(&mut low, &mut high, bounds, &at.affine()),
            // 還沒算好，下一幀再來
            Ok(None) => return,
            Err(_) => {}
        }
    }
    if low.x > high.x {
        return;
    }
    commands.remove_resource::<Unmeasured>();
    commands.insert_resource(Measured);
    commands.trigger(Shown);
    reach.0 = low.distance(high).max(1e-4);
    for (mut light, mut shadows) in &mut lights {
        // 預設值給以公尺計的場景，小零件要跟著縮小，影子才不會離開物件
        light.shadow_depth_bias = DirectionalLight::DEFAULT_SHADOW_DEPTH_BIAS.min(reach.0 * 0.002);
        *shadows = CascadeShadowConfigBuilder {
            minimum_distance: reach.0 * 0.01,
            first_cascade_far_bound: reach.0 * 2.0,
            maximum_distance: reach.0 * 10.0,
            ..default()
        }
        .build();
    }
    if opening.0.start.is_none() {
        for (mut at, mut camera) in &mut cameras {
            let half = camera.fov.to_radians() / 2.0;
            camera.target = (low + high) / 2.0;
            let away = Vec3::new(1.0, 0.8, 1.3).normalize() * (reach.0 / 2.0 / half.sin() * 1.05);
            *at = looking(camera.target + away, camera.target, camera.roll);
        }
    }
}

/// 範圍加上放在 `at` 的 `bounds`。
pub(crate) fn grow(low: &mut Vec3, high: &mut Vec3, bounds: &Aabb, at: &Affine3A) {
    for i in 0..8 {
        let side = |bit: u8| if i & bit == 0 { -1.0 } else { 1.0 };
        let corner = Vec3::from(bounds.center) + Vec3::from(bounds.half_extents) * Vec3::new(side(1), side(2), side(4));
        let p = at.transform_point3(corner);
        *low = low.min(p);
        *high = high.max(p);
    }
}

/// 正中央正方形的視角（度）→ 畫面上下的視角（弧度）；直式畫面以寬度為準。
fn shown_fov(fov: f32, aspect: f32) -> f32 {
    ((fov.to_radians() / 2.0).tan() / aspect.clamp(0.01, 1.0)).atan() * 2.0
}

/// 這一幀玩家要轉、平移（像素）與縮放（倍）多少。
#[derive(Clone, Copy, Default)]
struct Moves {
    turn: Vec2,
    pan: Vec2,
    zoom: f32,
}

fn moves(
    buttons: &ButtonInput<MouseButton>,
    motion: &AccumulatedMouseMotion,
    scroll: &AccumulatedMouseScroll,
    touches: &Touches,
    hands: &Hands,
) -> Moves {
    let mut out = Moves { zoom: 1.0, ..default() };
    let fingers: Vec<_> = touches.iter().filter(|t| !hands.fingers.contains(&t.id())).collect();
    match fingers.as_slice() {
        [one] => out.turn = one.delta(),
        [a, b, ..] => {
            out.pan = (a.delta() + b.delta()) / 2.0;
            let (now, before) = (a.position().distance(b.position()), a.previous_position().distance(b.previous_position()));
            if now > 1.0 && before > 1.0 {
                out.zoom = before / now;
            }
        }
        [] if hands.mouse => {}
        [] if buttons.pressed(MouseButton::Left) => out.turn = motion.delta,
        [] if buttons.any_pressed([MouseButton::Right, MouseButton::Middle]) => out.pan = motion.delta,
        [] => {}
    }
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
    };
    out.zoom *= ZOOM.powf(lines);
    out
}

pub(crate) fn control(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    touches: Res<Touches>,
    window: Query<&Window>,
    reach: Res<Reach>,
    hands: Res<Hands>,
    mut cameras: Query<(&mut Transform, &mut ModelCamera)>,
) {
    let height = window.iter().next().map_or(1.0, |w| w.height().max(1.0));
    let moves = moves(&buttons, &motion, &scroll, &touches, &hands);
    for (mut at, mut camera) in &mut cameras {
        let mut want = moves;
        if !camera.turn || hands.busy {
            want.turn = Vec2::ZERO;
        }
        if !camera.zoom {
            (want.pan, want.zoom) = (Vec2::ZERO, 1.0);
        }
        if want.turn == Vec2::ZERO && want.pan == Vec2::ZERO && want.zoom == 1.0 {
            continue;
        }
        let away = at.translation - camera.target;
        let far = away.length().max(1e-6);
        let turned = turn(away, want.turn * TAU / height);
        // 拖多少，看著的地方就跟著手指走多少
        let step = 2.0 * far * (camera.fov.to_radians() / 2.0).tan() / height;
        let slide = (*at.up() * want.pan.y - *at.right() * want.pan.x) * step;
        camera.target += slide;
        let far = (far * want.zoom).clamp(reach.0 * 1e-3, reach.0 * 1e3);
        *at = looking(camera.target + turned.normalize_or(Vec3::Y) * far, camera.target, camera.roll);
    }
}

/// 繞著看的地方轉：左右是方位角，上下是仰角。
fn turn(away: Vec3, by: Vec2) -> Vec3 {
    if by == Vec2::ZERO {
        return away;
    }
    let far = away.length();
    let yaw = away.x.atan2(away.z) - by.x;
    let pitch = ((away.y / far).clamp(-1.0, 1.0).asin() + by.y).clamp(-STEEPEST, STEEPEST);
    Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos()) * far
}

/// 照視角、距離與畫面比例更新投影。
pub(crate) fn project(
    window: Query<&Window>,
    reach: Res<Reach>,
    mut cameras: Query<(&Transform, &ModelCamera, &mut Projection)>,
) {
    let aspect = window.iter().next().map_or(1.0, |w| w.width() / w.height().max(1.0));
    for (at, camera, mut projection) in &mut cameras {
        let far = at.translation.distance(camera.target).max(1e-6);
        let fov = shown_fov(camera.fov, aspect);
        *projection = if camera.flat {
            let all = reach.0 * 2.0 + far * 10.0;
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical { viewport_height: 2.0 * far * (fov / 2.0).tan() },
                // 鏡頭後面的東西也看得到
                near: -all,
                far: all,
                ..OrthographicProjection::default_3d()
            })
        } else {
            Projection::Perspective(PerspectiveProjection {
                fov,
                near: (far / 1000.0).max(1e-5),
                far: far * 100.0 + reach.0 * 10.0,
                ..default()
            })
        };
    }
}
