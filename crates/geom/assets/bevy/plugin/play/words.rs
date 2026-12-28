//! 「顯示文字」的內容與積木問的問題，疊在畫面上方中央。

use super::{Game, Tap, Taps};
use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, FontSource, TextCursorStyle};
use bevy::ui_widgets::TextInput;

const INK: Color = Color::srgb(0.15, 0.19, 0.25);
pub(super) const PAPER: Color = Color::srgba(1.0, 1.0, 1.0, 0.94);
pub(super) const ACCENT: Color = Color::srgb(0.10, 0.37, 0.71);

#[derive(Component)]
pub(super) struct TextBox;

/// 一個問題的框。
#[derive(Component)]
pub(super) struct Question {
    id: u64,
    number: bool,
}

#[derive(Component)]
pub(super) struct Column;

/// 字型用系統的，中文才顯示得出來。
pub(super) fn font(size: f32) -> TextFont {
    TextFont { font: FontSource::sans_serif(), font_size: FontSize::Px(size), ..default() }
}

fn panel() -> impl Bundle {
    let node = Node {
        padding: UiRect::axes(px(16), px(8)),
        border_radius: BorderRadius::all(px(8)),
        flex_direction: FlexDirection::Column,
        row_gap: px(8),
        ..default()
    };
    (node, BackgroundColor(PAPER))
}

pub(super) fn spawn(mut commands: Commands) {
    let column = Node {
        position_type: PositionType::Absolute,
        top: px(64),
        width: percent(100),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: px(8),
        ..default()
    };
    let text = (TextBox, Text::default(), font(22.0), TextColor(INK), Visibility::Hidden, Pickable::IGNORE);
    commands.spawn((Column, column, Pickable::IGNORE)).with_children(|c| {
        c.spawn((panel(), text));
    });
}

pub(super) fn show(
    game: NonSend<Game>,
    column: Single<Entity, With<Column>>,
    text: Single<(&mut Text, &mut Visibility), With<TextBox>>,
    questions: Query<(Entity, &Question)>,
    mut commands: Commands,
) {
    let out = game.player.out();
    let (mut text, mut visible) = text.into_inner();
    if text.0 != out.text {
        text.0.clone_from(&out.text);
        *visible = if out.text.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
    }
    let asked = out.ask.as_ref();
    for (entity, _) in questions.iter().filter(|(_, q)| asked.is_none_or(|a| a.id != q.id)) {
        commands.entity(entity).despawn();
    }
    let Some(ask) = asked.filter(|a| questions.iter().all(|(_, q)| q.id != a.id)) else { return };
    let field = Node { width: px(200), padding: UiRect::all(px(6)), border: UiRect::all(px(1)), ..default() };
    let button = Node { padding: UiRect::axes(px(16), px(6)), border_radius: BorderRadius::all(px(6)), ..default() };
    let row = Node { column_gap: px(8), align_items: AlignItems::Center, ..default() };
    commands.entity(*column).with_child((
        Question { id: ask.id, number: ask.number },
        Tap::Nothing,
        panel(),
        children![
            (Text::new(&ask.text), font(16.0), TextColor(INK)),
            (
                row,
                children![
                    (
                        field,
                        TextInput,
                        EditableText { allow_newlines: false, ..default() },
                        TextLayout::no_wrap(),
                        font(18.0),
                        TextColor(INK),
                        TextCursorStyle::default(),
                        BorderColor::from(ACCENT),
                        TabIndex(0),
                        AutoFocus,
                    ),
                    (button, Tap::Answer, BackgroundColor(ACCENT), children![(Text::new("OK"), font(16.0), TextColor(Color::WHITE))]),
                ],
            ),
        ],
    ));
}

/// 按 Enter 或「OK」送出答案。
pub(super) fn answer(
    keys: Res<ButtonInput<KeyCode>>,
    taps: Res<Taps>,
    question: Query<&Question>,
    fields: Query<&EditableText>,
    mut game: NonSendMut<Game>,
) {
    let entered = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    let (Some(question), Some(field)) = (question.iter().next(), fields.iter().next()) else { return };
    if (entered || taps.0.contains(&Tap::Answer)) && !field.is_composing() {
        let typed = field.value().to_string();
        let value = if question.number { typed.chars().map(half_width).collect() } else { typed };
        game.player.answer(question.id, value);
    }
}

/// 中文輸入法打出來的全形數字也算數字。
fn half_width(c: char) -> char {
    match c {
        '０'..='９' | '．' | '－' | '＋' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        _ => c,
    }
}

/// 正在打字時，按鍵不給積木也不拿來走路。
#[derive(SystemParam)]
pub(super) struct Typing<'w, 's> {
    focus: Res<'w, InputFocus>,
    fields: Query<'w, 's, (), With<EditableText>>,
}

impl Typing<'_, '_> {
    pub(super) fn now(&self) -> bool {
        self.focus.get().is_some_and(|e| self.fields.contains(e))
    }
}

/// 按下的鍵交給積木。
pub(super) fn keys(pressed: Res<ButtonInput<KeyCode>>, typing: Typing, mut game: NonSendMut<Game>) {
    if typing.now() {
        return;
    }
    for name in pressed.get_just_pressed().filter_map(|key| key_name(*key)) {
        game.player.key(name);
    }
}

/// 在積木裡的名稱。
fn key_name(key: KeyCode) -> Option<String> {
    let name = format!("{key:?}");
    let one = ["Key", "Digit", "Numpad"].iter().find_map(|before| name.strip_prefix(before));
    match one {
        Some("Enter") => Some("Enter".into()),
        Some(one) => (one.len() == 1).then(|| one.to_owned()),
        None => (name.starts_with("Arrow") || name == "Space" || name == "Enter").then_some(name),
    }
}
