//! 快速鍵表的規則：同一狀態下不重疊、狀態條件、顯示名稱與說明文字一致。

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
    for (s, p) in all_states().flat_map(|s| UiProfile::ALL.map(|p| (s, p))) {
        for (i, a) in table(p).iter().enumerate() {
            for b in &table(p)[i + 1..] {
                assert!(
                    !(a.key == b.key && a.matches(&s) && b.matches(&s)),
                    "{p:?}：{a:?} 與 {b:?} 在 {s:?} 重疊"
                );
            }
        }
    }
}

#[test]
fn lookup_respects_state() {
    let idle = KeyState { mods: Modifiers::NONE, sketching: false, editing: false, has_selection: false };
    let press = |key: Key| move |k: Key| k == key;
    assert_eq!(lookup(UiProfile::Industrial, &idle, press(Key::P)), Some(KeyAction::Act(Act::PushPull)));
    assert_eq!(lookup(UiProfile::Industrial, &KeyState { editing: true, ..idle }, press(Key::P)), None);
    assert_eq!(lookup(UiProfile::Industrial, &idle, press(Key::Delete)), None, "沒有選取就不刪除");
    assert_eq!(
        lookup(UiProfile::Industrial, &KeyState { has_selection: true, ..idle }, press(Key::Delete)),
        Some(KeyAction::Act(Act::Delete))
    );
    assert_eq!(
        lookup(UiProfile::Industrial, &KeyState { sketching: true, editing: true, ..idle }, press(Key::D)),
        Some(KeyAction::SketchTool(SketchTool::Dimension))
    );
}

#[test]
fn architectural_keys_work_as_planned() {
    let idle = KeyState { mods: Modifiers::NONE, sketching: false, editing: false, has_selection: false };
    let sketch = KeyState { sketching: true, editing: true, ..idle };
    let feature = KeyState { editing: true, ..idle };
    let shift = KeyState { mods: Modifiers::SHIFT, ..idle };
    let act = |s: &KeyState, key: Key| lookup(UiProfile::Architectural, s, |k| k == key);
    let run = |a: Act| Some(KeyAction::Act(a));
    assert_eq!(act(&idle, Key::L), run(Act::Sketch(SketchTool::Polyline)));
    assert_eq!(act(&sketch, Key::R), run(Act::Sketch(SketchTool::Rect)), "草圖中也能換工具");
    assert_eq!(act(&feature, Key::R), None, "特徵編輯中不換成草圖");
    assert_eq!(act(&sketch, Key::P), run(Act::PushPull), "畫完就能推拉");
    assert_eq!(act(&sketch, Key::M), None);
    assert_eq!(act(&feature, Key::O), run(Act::Nav(NavMode::Orbit)), "檢視工具隨時可用");
    assert_eq!(act(&idle, Key::H), run(Act::Nav(NavMode::Pan)));
    assert_eq!(act(&shift, Key::H), run(Act::ShowAll));
    assert_eq!(act(&shift, Key::Z), Some(KeyAction::FitAll));
    assert_eq!(act(&idle, Key::Space), run(Act::SelectTool));
    assert_eq!(act(&idle, Key::U), None, "工業CAD模式的單鍵不沿用");
}

#[test]
fn labels_follow_the_mode() {
    let i18n = I18n::with_external_dir("zh-TW", None);
    let label = |p, a| shortcut_label(p, a, &i18n);
    let (ind, arch) = (UiProfile::Industrial, UiProfile::Architectural);
    assert_eq!(label(ind, KeyAction::FitAll).as_deref(), Some("F"));
    assert_eq!(label(arch, KeyAction::FitAll).as_deref(), Some("Shift+Z"));
    assert_eq!(label(ind, KeyAction::Act(Act::ScaleGizmo)).as_deref(), Some("S"));
    assert_eq!(label(arch, KeyAction::Act(Act::SelectTool)).as_deref(), Some("空白鍵"));
    assert_eq!(label(arch, KeyAction::Act(Act::Align)), None);
    assert_eq!(with_shortcut(arch, Act::Align, "對齊", &i18n), "對齊");
    assert_eq!(with_shortcut(ind, Act::Align, "對齊", &i18n), "對齊（A）");
}

/// 說明頁的快速鍵清單是手寫的，改了表卻忘了改說明時要擋下來。
#[test]
fn help_page_lists_every_shortcut() {
    for lang in ["zh-TW", "en"] {
        let i18n = I18n::with_external_dir(lang, None);
        for (p, key) in [
            (UiProfile::Industrial, "help.shortcuts.body"),
            (UiProfile::Architectural, "help.shortcuts.body_arch"),
        ] {
            let body = i18n.t(key);
            for b in table(p) {
                // 退格鍵等同 Delete；Ctrl+Shift+Z 是重做的第二組；草圖尺寸鍵寫在草圖說明
                let extra = b.key == Key::Backspace
                    || (b.ctrl && b.shift == Some(true) && matches!(b.key, Key::Z | Key::S))
                    || b.when == When::Sketching;
                let label = b.label(&i18n);
                assert!(extra || body.contains(&label), "{lang} {key} 少了 {label}");
            }
        }
    }
}
