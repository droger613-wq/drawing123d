//! 解說的畫面：下方的說明、選項與上一步、下一步，右上角的語言、聲音、自動播放與結束。

use super::mark::Mark;
use super::script::Leave;
use super::shot::Film;
use super::Guide;
use crate::camera::Hands;
use crate::text::{ACCENT, PAPER, font};
use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

/// 步驟再多就只寫數字，不畫點。
const DOTS: usize = 12;
/// 按下後移動超過這麼多像素是在轉畫面，不算點一下。
const DRAG: f32 = 6.0;
const EDGE: f32 = 12.0;
const DARK: Color = Color::srgba(0.06, 0.125, 0.21, 0.93);
const FAINT: Color = Color::srgba(1.0, 1.0, 1.0, 0.16);
const LIT: Color = Color::srgb(0.98, 0.75, 0.14);
const PRESSED: Color = Color::srgb(0.75, 0.86, 1.0);

/// 按下去會做什麼。
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum Tap {
    /// 只擋住後面的模型。
    Nothing,
    Open,
    Next,
    Back,
    Choose(usize),
    Language,
    Sound,
    Auto,
    Close,
}

/// 解說的說明與按鈕，換步驟時重畫。
#[derive(Component)]
pub(super) struct Shown;

/// 按在畫面上的手指或滑鼠（`None`）與開始的位置。
#[derive(Default)]
pub(super) struct Down(Option<(Option<u64>, Vec2)>);

pub(super) fn add(app: &mut App) {
    app.add_systems(PreUpdate, keys.after(InputSystems));
}

/// 解說用的鍵不再交給遊戲。
fn keys(mut pressed: ResMut<ButtonInput<KeyCode>>, mut guide: ResMut<Guide>) {
    if !guide.on {
        return;
    }
    let mut take = |key| pressed.just_pressed(key) && pressed.clear_just_pressed(key);
    if take(KeyCode::ArrowRight) {
        guide.next();
    } else if take(KeyCode::ArrowLeft) {
        guide.back();
    } else if take(KeyCode::Space) {
        let auto = !guide.run.auto;
        guide.auto(auto);
    } else if take(KeyCode::Escape) {
        guide.close();
    }
}

impl Guide {
    fn tap(&mut self, tap: Tap) {
        match tap {
            Tap::Nothing => {}
            Tap::Open => self.open(),
            Tap::Next if self.now().leave == Leave::End => self.open(),
            Tap::Next => _ = self.next(),
            Tap::Back => _ = self.back(),
            Tap::Choose(i) => _ = self.choose(i),
            Tap::Language => self.english = !self.english,
            Tap::Sound => self.muted = !self.muted,
            Tap::Auto => self.auto(!self.run.auto),
            Tap::Close => self.close(),
        }
        self.stale = true;
    }
}

pub(super) fn press(
    buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    window: Single<&Window>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform, &Tap, &InheritedVisibility)>,
    view: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mark: Res<Mark>,
    mut cast: MeshRayCast,
    mut down: Local<Down>,
    mut guide: ResMut<Guide>,
    mut film: ResMut<Film>,
    mut hands: ResMut<Hands>,
) {
    let touch = touches.iter_just_pressed().next();
    let mouse = window.cursor_position().filter(|_| buttons.just_pressed(MouseButton::Left));
    let start = touch.map(|t| (Some(t.id()), t.position())).or(mouse.map(|at| (None, at)));
    if let Some((finger, at)) = start {
        let point = at * window.scale_factor();
        let over = nodes.iter().filter(|(node, place, _, shown)| shown.get() && node.contains_point(**place, point));
        let taps: Vec<Tap> = over.map(|(_, _, tap, _)| *tap).collect();
        if let Some(tap) = taps.iter().find(|t| **t != Tap::Nothing) {
            guide.tap(*tap);
        }
        if !guide.on {
            return;
        }
        // 按在說明上時鏡頭不跟著轉；按在畫面上就把鏡頭交給看的人
        hands.busy = !taps.is_empty();
        if taps.is_empty() {
            film.let_go();
            // 兩指縮放不算點一下
            down.0 = (touches.iter().count() < 2).then_some((finger, at));
        }
        return;
    }
    let held = |finger: Option<u64>| finger.map_or(buttons.pressed(MouseButton::Left), |id| touches.get_pressed(id).is_some());
    if hands.busy && !buttons.pressed(MouseButton::Left) && touches.iter().next().is_none() {
        hands.busy = false;
    }
    let Some((finger, from)) = down.0.filter(|(finger, _)| !held(*finger)) else { return };
    down.0 = None;
    let end = match finger {
        Some(id) => touches.get_released(id).map(|t| t.position()),
        None => window.cursor_position(),
    };
    let Some(at) = end.filter(|at| at.distance(from) <= DRAG && guide.on && guide.now().leave == Leave::Mark) else { return };
    let ray = view.iter().find(|(c, _)| c.is_active).and_then(|(c, eye)| c.viewport_to_world(eye, at).ok());
    // 被別的東西擋住也算，小零件才點得到
    let mine = |shape| mark.has(shape);
    if ray.is_some_and(|ray| !cast.cast_ray(ray, &MeshRayCastSettings::default().with_filter(&mine)).is_empty()) {
        guide.next();
    }
}

fn button(row: &mut ChildSpawnerCommands, tap: Tap, words: &str, back: Color, ink: Color) {
    let node = Node {
        min_height: px(44),
        padding: UiRect::axes(px(16), px(8)),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        border_radius: BorderRadius::all(px(9)),
        ..default()
    };
    row.spawn((tap, node, BackgroundColor(back))).with_child((Text::new(words), font(16.0), TextColor(ink)));
}

pub(super) fn draw(mut guide: ResMut<Guide>, old: Query<Entity, With<Shown>>, mut commands: Commands) {
    if !guide.stale {
        return;
    }
    guide.stale = false;
    old.iter().for_each(|e| commands.entity(e).despawn());
    draw_top(&guide, &mut commands);
    if guide.on {
        draw_words(&guide, &mut commands);
    }
}

fn draw_top(guide: &Guide, commands: &mut Commands) {
    let words = &guide.script.words[usize::from(guide.english)];
    let row = Node {
        position_type: PositionType::Absolute,
        top: px(EDGE),
        right: px(EDGE),
        left: px(EDGE),
        justify_content: JustifyContent::FlexEnd,
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(6),
        row_gap: px(6),
        ..default()
    };
    commands.spawn((Shown, row, Pickable::IGNORE)).with_children(|row| {
        let mut one = |tap, words: &str, on: bool| button(row, tap, words, if on { PRESSED } else { PAPER }, ACCENT);
        if !guide.on {
            one(Tap::Open, &words.open, false);
            return;
        }
        if guide.script.bilingual() {
            one(Tap::Language, &words.other, false);
        }
        if guide.script.audible() {
            one(Tap::Sound, &words.sound, !guide.muted);
        }
        one(Tap::Auto, &words.auto, guide.run.auto);
        one(Tap::Close, &words.close, false);
    });
}

fn draw_words(guide: &Guide, commands: &mut Commands) {
    let step = guide.now();
    let words = &guide.script.words[usize::from(guide.english)];
    let edge = Node {
        position_type: PositionType::Absolute,
        bottom: px(EDGE),
        width: percent(100),
        padding: UiRect::horizontal(px(EDGE)),
        justify_content: JustifyContent::Center,
        ..default()
    };
    let panel = Node {
        width: percent(100),
        max_width: px(720),
        flex_direction: FlexDirection::Column,
        padding: UiRect::axes(px(18), px(14)),
        row_gap: px(10),
        border_radius: BorderRadius::all(px(14)),
        ..default()
    };
    commands.spawn((Shown, edge, Pickable::IGNORE)).with_children(|edge| {
        edge.spawn((Tap::Nothing, panel, BackgroundColor(DARK))).with_children(|panel| {
            let said = step.say(guide.english);
            if !said.is_empty() {
                panel.spawn((Text::new(said), font(17.0), TextColor(Color::WHITE)));
            }
            for (i, choice) in step.choices.iter().enumerate() {
                button(panel, Tap::Choose(i), choice.say(guide.english), FAINT, Color::WHITE);
            }
            let row = Node { column_gap: px(8), align_items: AlignItems::Center, ..default() };
            panel.spawn(row).with_children(|row| {
                draw_count(guide, row);
                if !guide.run.trail.is_empty() {
                    button(row, Tap::Back, &words.back, FAINT, Color::WHITE);
                }
                match step.leave {
                    Leave::Choice => {}
                    Leave::Mark => _ = row.spawn((Text::new(&words.mark), font(16.0), TextColor(LIT))),
                    Leave::End => button(row, Tap::Next, &words.again, Color::WHITE, DARK),
                    Leave::Button | Leave::Auto => button(row, Tap::Next, &words.next, Color::WHITE, DARK),
                }
            });
        });
    });
}

fn draw_count(guide: &Guide, row: &mut ChildSpawnerCommands) {
    let (at, total) = (guide.step(), guide.count());
    // 推到最左邊，按鈕靠右
    let node = Node { column_gap: px(5), margin: UiRect::right(auto()), ..default() };
    row.spawn(node).with_children(|count| {
        if total > DOTS {
            count.spawn((Text::new(format!("{} / {total}", at + 1)), font(16.0), TextColor(Color::WHITE)));
            return;
        }
        for i in 0..total {
            let dot = Node { width: px(9), height: px(9), border_radius: BorderRadius::MAX, ..default() };
            count.spawn((dot, BackgroundColor(if i == at { LIT } else { FAINT.with_alpha(0.35) })));
        }
    });
}
