//! 畫面上的搖桿、按鈕與準星。每根手指分開算：一手推搖桿時，另一手照樣能轉視角或按別的。

use super::Game;
use super::words::{ACCENT, PAPER, font};
use crate::camera::Hands;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

const STICK: f32 = 104.0;
const KNOB: f32 = 46.0;
const RING: f32 = 2.0;
/// 搖桿中心能離多遠。
const REACH: f32 = 34.0;
const BUTTON: f32 = 56.0;
const GAP: f32 = 8.0;
const EDGE: f32 = 10.0;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Zone {
    Stick,
    /// 第幾個按鈕。
    Button(usize),
}

/// 放在畫面上的；換場景時拿掉重放。
#[derive(Component)]
pub(super) struct Shown;

#[derive(Component)]
pub(super) struct Knob;

#[derive(Component)]
pub(super) struct Crosshair;

#[derive(Resource, Default)]
pub(super) struct Pad {
    /// 按著的手指（滑鼠是 `None`）；同一個上面的第二根手指沒有作用。
    held: Vec<(Option<u64>, Option<Zone>)>,
    /// 推了多少：往右、往下，長度不超過 1。
    pushed: Vec2,
}

impl Pad {
    fn down(&self, zone: Zone) -> bool {
        self.held.iter().any(|(_, z)| *z == Some(zone))
    }

    /// 往右、往上，各 -1 到 1；第一人稱在電腦上也可以用 WASD 走。
    pub(super) fn value(&self, keys: Option<&ButtonInput<KeyCode>>) -> [f64; 2] {
        let on = |key| keys.is_some_and(|k| k.pressed(key)) as u8 as f32;
        let x = self.pushed.x + on(KeyCode::KeyD) - on(KeyCode::KeyA);
        let y = -self.pushed.y + on(KeyCode::KeyW) - on(KeyCode::KeyS);
        let v = Vec2::new(x, y);
        let v = v / v.length().max(1.0);
        [f64::from(v.x), f64::from(v.y)]
    }
}

pub(super) fn spawn(pad: &play::Pad, commands: &mut Commands) {
    let ring = || (UiRect::all(px(RING)), BorderColor::from(ACCENT.with_alpha(0.4)));
    if pad.stick {
        let (border, color) = ring();
        let node = Node {
            position_type: PositionType::Absolute,
            left: px(EDGE),
            bottom: px(EDGE),
            width: px(STICK),
            height: px(STICK),
            border,
            border_radius: BorderRadius::MAX,
            ..default()
        };
        commands.spawn((Shown, Zone::Stick, node, color, BackgroundColor(PAPER.with_alpha(0.55)))).with_child((
            Knob,
            knob(Vec2::ZERO),
            BackgroundColor(ACCENT.with_alpha(0.85)),
        ));
    }
    let row = Node {
        position_type: PositionType::Absolute,
        left: px(if pad.stick { EDGE + STICK + GAP } else { EDGE }),
        right: px(EDGE),
        bottom: px(EDGE),
        flex_direction: FlexDirection::RowReverse,
        flex_wrap: FlexWrap::WrapReverse,
        column_gap: px(GAP),
        row_gap: px(GAP),
        ..default()
    };
    commands.spawn((Shown, row, Pickable::IGNORE)).with_children(|row| {
        for (i, name) in pad.buttons.iter().enumerate() {
            let (border, color) = ring();
            let node = Node {
                min_width: px(BUTTON),
                max_width: percent(100),
                height: px(BUTTON),
                padding: UiRect::horizontal(px(14)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border,
                border_radius: BorderRadius::MAX,
                ..default()
            };
            let text = (Text::new(name), TextLayout::no_wrap(), font(16.0), TextColor(ACCENT));
            row.spawn((Zone::Button(i), node, color, BackgroundColor(PAPER))).with_child(text);
        }
    });
    if pad.aim {
        crosshair(commands);
    }
}

fn knob(pushed: Vec2) -> Node {
    let at = Vec2::splat(STICK / 2.0 - RING - KNOB / 2.0) + pushed * REACH;
    Node {
        position_type: PositionType::Absolute,
        left: px(at.x),
        top: px(at.y),
        width: px(KNOB),
        height: px(KNOB),
        border_radius: BorderRadius::MAX,
        ..default()
    }
}

/// 黑底白線，什麼背景都看得到。
fn crosshair(commands: &mut Commands) {
    let center = Node { position_type: PositionType::Absolute, left: percent(50), top: percent(50), ..default() };
    commands.spawn((Shown, Crosshair, center, Visibility::Hidden, Pickable::IGNORE)).with_children(|c| {
        for (wide, color) in [(4.0, Color::BLACK.with_alpha(0.47)), (2.0, Color::WHITE)] {
            for start in [4.0, -11.0] {
                let arm = Node { position_type: PositionType::Absolute, ..default() };
                let flat = Node { left: px(start), top: px(-wide / 2.0), width: px(7), height: px(wide), ..arm.clone() };
                let tall = Node { top: px(start), left: px(-wide / 2.0), height: px(7), width: px(wide), ..arm };
                c.spawn((flat, BackgroundColor(color)));
                c.spawn((tall, BackgroundColor(color)));
            }
        }
    });
}

/// 哪根手指按在搖桿或按鈕上；轉鏡頭與點模型不再用這些手指。
pub(super) fn touch(
    buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    window: Single<&Window>,
    zones: Query<(&ComputedNode, &UiGlobalTransform, &Zone)>,
    mut pad: ResMut<Pad>,
    mut hands: ResMut<Hands>,
    mut game: NonSendMut<Game>,
) {
    let scale = window.scale_factor();
    pad.held.retain(|(finger, _)| match finger {
        Some(id) => touches.get_pressed(*id).is_some(),
        None => buttons.pressed(MouseButton::Left),
    });
    let mouse = window.cursor_position().filter(|_| buttons.just_pressed(MouseButton::Left)).map(|at| (None, at));
    for (finger, at) in touches.iter_just_pressed().map(|t| (Some(t.id()), t.position())).chain(mouse) {
        let hit = zones.iter().find(|(node, place, _)| node.contains_point(**place, at * scale));
        let Some(zone) = hit.map(|(.., zone)| *zone) else { continue };
        let free = !pad.down(zone);
        pad.held.push((finger, free.then_some(zone)));
        if let (true, Zone::Button(i)) = (free, zone)
            && let Some(name) = game.player.pad().buttons.get(i).cloned()
        {
            game.player.button(name);
        }
    }
    let finger = pad.held.iter().find(|(_, z)| *z == Some(Zone::Stick)).map(|(finger, _)| *finger);
    let at = finger.and_then(|finger| match finger {
        Some(id) => touches.get_pressed(id).map(|t| t.position()),
        None => window.cursor_position(),
    });
    let center = zones.iter().find(|(.., z)| **z == Zone::Stick).map(|(_, place, _)| place.translation / scale);
    pad.pushed = match (at, center) {
        (Some(at), Some(center)) => (at - center) / (at - center).length().max(REACH),
        // 滑鼠移出視窗時還按著，維持原來的方向
        (None, _) if finger.is_some() => pad.pushed,
        _ => Vec2::ZERO,
    };
    hands.fingers = pad.held.iter().filter_map(|(finger, _)| *finger).collect();
    hands.mouse = pad.held.iter().any(|(finger, _)| finger.is_none());
}

/// 畫出推到哪裡、按著哪個按鈕，第一人稱時才有準星。
pub(super) fn show(
    pad: Res<Pad>,
    game: NonSend<Game>,
    mut knobs: Query<&mut Node, With<Knob>>,
    mut zones: Query<(&Zone, &mut BackgroundColor, &Children)>,
    mut words: Query<&mut TextColor>,
    mut cross: Query<&mut Visibility, With<Crosshair>>,
) {
    for mut node in &mut knobs {
        node.set_if_neq(knob(pad.pushed));
    }
    for (zone, mut back, children) in zones.iter_mut().filter(|(zone, ..)| **zone != Zone::Stick) {
        let (paper, ink) = if pad.down(*zone) { (ACCENT, Color::WHITE) } else { (PAPER, ACCENT) };
        back.set_if_neq(BackgroundColor(paper));
        for child in children {
            if let Ok(mut color) = words.get_mut(*child) {
                color.set_if_neq(TextColor(ink));
            }
        }
    }
    let on = game.player.camera().walking();
    for mut visible in &mut cross {
        visible.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
    }
}
