//! 快速鍵對照表：哪個按鍵、在什麼狀態下、做什麼。
//!
//! 只有資料與查表，不碰 egui 事件與 App：Esc、Enter、直接打數字、剪貼簿
//! 這些要看先後順序的處理留在 `shortcuts.rs`，這裡只管「一個鍵對一個動作」。
//! 工業CAD模式的整張行為由 `app/input_ui/shortcut_tests.rs` 的基準檔鎖住。

use crate::chrome::Act;
use crate::measure_ctrl::MeasureMode;
use crate::sketch_ctrl::SketchTool;
use egui::{Key, Modifiers};

/// 按鍵對應的動作。大多是工具列同一套 `Act`，少數沒有對應的 `Act`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeyAction {
    Act(Act),
    /// 縮放：沒有選取時要顯示提示，不能當作沒按到。
    Scale,
    SelectAll,
    FitAll,
    SketchTool(SketchTool),
}

/// 綁定生效的狀態條件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Always,
    /// 不在草圖或特徵編輯中。
    Idle,
    /// 不在編輯中，且有選取物體。
    IdleSelected,
    /// 草圖編輯中。
    Sketching,
}

#[derive(Clone, Copy, Debug)]
struct Binding {
    key: Key,
    ctrl: bool,
    /// 為 `None` 時有沒有按都算（`alt` 相同）。
    shift: Option<bool>,
    alt: Option<bool>,
    when: When,
    action: KeyAction,
}

/// 查表需要的目前狀態。
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyState {
    pub(crate) mods: Modifiers,
    pub(crate) sketching: bool,
    /// 草圖或特徵編輯中。
    pub(crate) editing: bool,
    pub(crate) has_selection: bool,
}

/// Ctrl（Mac 為 Cmd）組合鍵。Alt 不影響。
const fn ctrl(key: Key, shift: Option<bool>, when: When, act: Act) -> Binding {
    Binding { key, ctrl: true, shift, alt: None, when, action: KeyAction::Act(act) }
}

/// 單鍵工具：不可同時按 Shift 或 Alt，編輯中不作用。
const fn tool(key: Key, act: Act) -> Binding {
    Binding { key, ctrl: false, shift: Some(false), alt: Some(false), when: When::Idle, action: KeyAction::Act(act) }
}

/// 工業CAD模式的快速鍵。同一幀按下多個鍵時，排在前面的優先。
const INDUSTRIAL: &[Binding] = &[
    ctrl(Key::D, None, When::Idle, Act::Duplicate),
    ctrl(Key::Z, Some(false), When::Always, Act::Undo),
    ctrl(Key::Y, None, When::Always, Act::Redo),
    ctrl(Key::Z, Some(true), When::Always, Act::Redo),
    ctrl(Key::T, None, When::Idle, Act::ToggleGizmo),
    Binding { key: Key::A, ctrl: true, shift: None, alt: None, when: When::Idle, action: KeyAction::SelectAll },
    ctrl(Key::G, Some(true), When::Idle, Act::Ungroup),
    ctrl(Key::G, Some(false), When::Idle, Act::Group),
    ctrl(Key::S, Some(true), When::Always, Act::SaveAs),
    ctrl(Key::S, Some(false), When::Always, Act::Save),
    ctrl(Key::O, None, When::Always, Act::Open),
    ctrl(Key::N, None, When::Always, Act::NewDoc),
    ctrl(Key::E, None, When::Always, Act::ExportStl),
    Binding { key: Key::F, ctrl: false, shift: None, alt: None, when: When::Always, action: KeyAction::FitAll },
    Binding {
        key: Key::D,
        ctrl: false,
        shift: Some(false),
        alt: Some(false),
        when: When::Sketching,
        action: KeyAction::SketchTool(SketchTool::Dimension),
    },
    Binding { shift: None, when: When::IdleSelected, ..tool(Key::Delete, Act::Delete) },
    Binding { shift: None, when: When::IdleSelected, ..tool(Key::Backspace, Act::Delete) },
    Binding { shift: Some(true), ..tool(Key::H, Act::ShowAll) },
    Binding { when: When::IdleSelected, ..tool(Key::H, Act::Hide) },
    tool(Key::M, Act::ToggleGizmo),
    Binding { action: KeyAction::Scale, ..tool(Key::S, Act::ScaleGizmo) },
    tool(Key::U, Act::Extrude),
    tool(Key::V, Act::Revolve),
    tool(Key::P, Act::PushPull),
    tool(Key::E, Act::Fillet),
    tool(Key::K, Act::EdgeTweak),
    tool(Key::C, Act::Chamfer),
    tool(Key::J, Act::Shell),
    tool(Key::A, Act::Align),
    tool(Key::I, Act::Measure(MeasureMode::Measure)),
    tool(Key::T, Act::Snap),
];

impl Binding {
    fn matches(&self, s: &KeyState) -> bool {
        let fits = |want: Option<bool>, now: bool| want.is_none_or(|w| w == now);
        self.ctrl == s.mods.command
            && fits(self.shift, s.mods.shift)
            && fits(self.alt, s.mods.alt)
            && match self.when {
                When::Always => true,
                When::Idle => !s.editing,
                When::IdleSelected => !s.editing && s.has_selection,
                When::Sketching => s.sketching,
            }
    }
}

/// 找出這一幀按下的鍵對應的動作；沒有對應回 `None`。
pub(crate) fn lookup(state: &KeyState, pressed: impl Fn(Key) -> bool) -> Option<KeyAction> {
    INDUSTRIAL
        .iter()
        .find(|b| pressed(b.key) && b.matches(state))
        .map(|b| b.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_states() -> impl Iterator<Item = KeyState> {
        (0..64u32).map(|bits| {
            let on = |i: u32| bits & (1 << i) != 0;
            KeyState {
                mods: Modifiers { command: on(0), ctrl: on(0), shift: on(1), alt: on(2), ..Default::default() },
                sketching: on(3),
                editing: on(3) || on(4),
                has_selection: on(5),
            }
        })
    }

    /// 同一個狀態下一個鍵只能有一個意思，否則後面那筆永遠按不到。
    #[test]
    fn no_binding_is_shadowed_by_another() {
        for s in all_states() {
            for (i, a) in INDUSTRIAL.iter().enumerate() {
                for b in &INDUSTRIAL[i + 1..] {
                    assert!(
                        !(a.key == b.key && a.matches(&s) && b.matches(&s)),
                        "{a:?} 與 {b:?} 在 {s:?} 重疊"
                    );
                }
            }
        }
    }

    #[test]
    fn lookup_respects_state() {
        let idle = KeyState { mods: Modifiers::NONE, sketching: false, editing: false, has_selection: false };
        let press = |key: Key| move |k: Key| k == key;
        assert_eq!(lookup(&idle, press(Key::P)), Some(KeyAction::Act(Act::PushPull)));
        assert_eq!(lookup(&KeyState { editing: true, ..idle }, press(Key::P)), None);
        assert_eq!(lookup(&idle, press(Key::Delete)), None, "沒有選取就不刪除");
        assert_eq!(
            lookup(&KeyState { has_selection: true, ..idle }, press(Key::Delete)),
            Some(KeyAction::Act(Act::Delete))
        );
        assert_eq!(
            lookup(&KeyState { sketching: true, editing: true, ..idle }, press(Key::D)),
            Some(KeyAction::SketchTool(SketchTool::Dimension))
        );
    }
}
