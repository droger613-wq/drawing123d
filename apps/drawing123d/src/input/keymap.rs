//! 快速鍵對照表：哪個按鍵、在什麼狀態下、做什麼。
//!
//! 只有資料與查表，不碰 egui 事件與 App：Esc、Enter、直接打數字、剪貼簿
//! 這些要看先後順序的處理留在 `shortcuts.rs`，這裡只管「一個鍵對一個動作」。
//! 每種介面模式一張表；提示文字裡的按鍵名稱也從這裡查（`shortcut_label`），
//! 不寫死在翻譯檔。工業CAD模式的整張行為由 `app/input_ui/shortcut_tests.rs` 的基準檔鎖住。

use crate::chrome::Act;
use crate::measure_ctrl::MeasureMode;
use crate::sketch_ctrl::SketchTool;
use crate::UiProfile;
use egui::{Key, Modifiers};
use i18n::I18n;
use viewport_egui::NavMode;

/// 按鍵對應的動作。大多是工具列同一套 `Act`，少數沒有對應的 `Act`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeyAction {
    Act(Act),
    /// 縮放：沒有選取時要顯示提示，不能當作沒按到。
    Scale,
    SelectAll,
    FitAll,
    SketchTool(SketchTool),
    /// 畫圖時鎖定方向：紅、綠、藍軸。
    LockAxis(u8),
    /// 畫圖時鎖定和碰過的線平行或垂直。
    LockAlong,
}

/// 綁定生效的狀態條件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Always,
    /// 不在草圖或特徵編輯中。
    Idle,
    /// 不在特徵編輯中；草圖編輯中也算，畫到一半要能直接換工具。
    IdleOrSketching,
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

/// 草圖中也要能換的繪圖工具。
const fn draw(key: Key, tool_kind: SketchTool) -> Binding {
    Binding { when: When::IdleOrSketching, ..tool(key, Act::Sketch(tool_kind)) }
}

/// 草圖中鎖定方向的鍵，和 SketchUp 相同。
const fn lock(key: Key, action: KeyAction) -> Binding {
    Binding { shift: None, alt: None, when: When::Sketching, action, ..tool(key, Act::SelectTool) }
}

/// 任何時候都能切的檢視與選取工具。
const fn anytime(key: Key, act: Act) -> Binding {
    Binding { when: When::Always, ..tool(key, act) }
}

/// 建築CAD模式的快速鍵。單鍵只給最常用的工具，其餘走選單。
const ARCHITECTURAL: &[Binding] = &[
    ctrl(Key::D, None, When::Idle, Act::Duplicate),
    ctrl(Key::Z, Some(false), When::Always, Act::Undo),
    ctrl(Key::Y, None, When::Always, Act::Redo),
    ctrl(Key::Z, Some(true), When::Always, Act::Redo),
    Binding { key: Key::A, ctrl: true, shift: None, alt: None, when: When::Idle, action: KeyAction::SelectAll },
    ctrl(Key::G, Some(true), When::Idle, Act::Ungroup),
    ctrl(Key::G, Some(false), When::Idle, Act::Group),
    ctrl(Key::S, Some(true), When::Always, Act::SaveAs),
    ctrl(Key::S, Some(false), When::Always, Act::Save),
    ctrl(Key::O, None, When::Always, Act::Open),
    ctrl(Key::N, None, When::Always, Act::NewDoc),
    ctrl(Key::E, None, When::Always, Act::ExportStl),
    anytime(Key::Space, Act::SelectTool),
    anytime(Key::O, Act::Nav(NavMode::Orbit)),
    anytime(Key::H, Act::Nav(NavMode::Pan)),
    anytime(Key::Z, Act::Nav(NavMode::Zoom)),
    Binding { shift: Some(true), when: When::Always, action: KeyAction::FitAll, ..tool(Key::Z, Act::SelectTool) },
    draw(Key::L, SketchTool::Polyline),
    draw(Key::R, SketchTool::Rect),
    draw(Key::C, SketchTool::Circle),
    draw(Key::A, SketchTool::ArcCenter),
    draw(Key::F, SketchTool::Offset),
    Binding {
        when: When::Sketching,
        action: KeyAction::SketchTool(SketchTool::Dimension),
        ..tool(Key::D, Act::SelectTool)
    },
    lock(Key::ArrowRight, KeyAction::LockAxis(0)),
    lock(Key::ArrowLeft, KeyAction::LockAxis(1)),
    lock(Key::ArrowUp, KeyAction::LockAxis(2)),
    lock(Key::ArrowDown, KeyAction::LockAlong),
    // 畫完矩形不必先離開草圖就能推拉；按橡皮擦同理
    Binding { when: When::IdleOrSketching, ..tool(Key::P, Act::PushPull) },
    Binding { when: When::IdleOrSketching, ..tool(Key::E, Act::Erase) },
    tool(Key::M, Act::MoveGizmo),
    tool(Key::Q, Act::RotateGizmo),
    tool(Key::S, Act::ScaleGizmo),
    tool(Key::T, Act::Measure(MeasureMode::Measure)),
    tool(Key::B, Act::Paint),
    Binding { shift: None, when: When::IdleSelected, ..tool(Key::Delete, Act::Delete) },
    Binding { shift: None, when: When::IdleSelected, ..tool(Key::Backspace, Act::Delete) },
    Binding { shift: Some(true), ..tool(Key::H, Act::ShowAll) },
];

fn table(profile: UiProfile) -> &'static [Binding] {
    match profile {
        UiProfile::Industrial => INDUSTRIAL,
        UiProfile::Architectural => ARCHITECTURAL,
    }
}

impl Binding {
    fn label(&self, i18n: &I18n) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str(i18n::MOD_KEY);
            out.push('+');
        }
        if self.shift == Some(true) {
            out.push_str("Shift+");
        }
        match self.key {
            Key::Space => out.push_str(i18n.t("tool.key.space")),
            key => out.push_str(key.name()),
        }
        out
    }

    fn matches(&self, s: &KeyState) -> bool {
        let fits = |want: Option<bool>, now: bool| want.is_none_or(|w| w == now);
        self.ctrl == s.mods.command
            && fits(self.shift, s.mods.shift)
            && fits(self.alt, s.mods.alt)
            && match self.when {
                When::Always => true,
                When::Idle => !s.editing,
                When::IdleOrSketching => !s.editing || s.sketching,
                When::IdleSelected => !s.editing && s.has_selection,
                When::Sketching => s.sketching,
            }
    }
}

/// 動作的快速鍵名稱，給提示與選單顯示；沒有快速鍵回 `None`。
/// 有多組按鍵時用表中排最前面的那組。
pub(crate) fn shortcut_label(profile: UiProfile, action: KeyAction, i18n: &I18n) -> Option<String> {
    // 剪貼簿與 F1 由 shortcuts.rs 直接處理，兩種模式相同，不在表裡
    match action {
        KeyAction::Act(Act::Copy) => return Some(format!("{}+C", i18n::MOD_KEY)),
        KeyAction::Act(Act::Paste) => return Some(format!("{}+V", i18n::MOD_KEY)),
        KeyAction::Act(Act::Help) => return Some("F1".into()),
        _ => {}
    }
    let same = |b: &&Binding| match (b.action, action) {
        // 工業CAD模式的縮放鍵多一道「沒選取要提示」，入口仍是同一個工具
        (KeyAction::Scale, KeyAction::Act(Act::ScaleGizmo)) => true,
        (KeyAction::SelectAll, KeyAction::Act(Act::SelectAll)) => true,
        (a, b) => a == b,
    };
    table(profile).iter().find(same).map(|b| b.label(i18n))
}

/// 在說明文字後面補上目前模式的快速鍵。
pub(crate) fn with_shortcut(profile: UiProfile, act: Act, tip: &str, i18n: &I18n) -> String {
    match shortcut_label(profile, KeyAction::Act(act), i18n) {
        Some(key) => i18n.t_args("tool.key.with_shortcut", &[("tip", tip), ("key", &key)]),
        None => tip.to_owned(),
    }
}

/// 找出這一幀按下的鍵對應的動作；沒有對應回 `None`。
pub(crate) fn lookup(profile: UiProfile, state: &KeyState, pressed: impl Fn(Key) -> bool) -> Option<KeyAction> {
    table(profile)
        .iter()
        .find(|b| pressed(b.key) && b.matches(state))
        .map(|b| b.action)
}

#[cfg(test)]
mod tests;
