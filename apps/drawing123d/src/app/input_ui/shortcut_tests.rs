//! 快速鍵行為基準：把「哪個狀態、按哪個鍵、排進哪些出口」整張記成文字檔。
//!
//! 快速鍵改查表、加第二種介面模式時，工業CAD模式的行為必須逐鍵不變；
//! 只抽查幾個鍵擋不住判斷順序被動到，所以掃過全部按鍵與修飾鍵組合。
//! 基準檔只在「行為本來就要改」時更新：設環境變數
//! `D123_UPDATE_SHORTCUT_BASELINE=1` 重跑本測試，再逐行檢查差異。

use super::*;
use crate::pattern_ctrl::PatKind;
use crate::feature_ctrl::FeatureSession;
use egui::{Event, Key, Modifiers, RawInput};
use geom::{PrimKind, Transform};

const BASELINE: &str = include_str!("shortcut_baseline.txt");

/// 一種操作狀態：`setup` 只跑一次，`before` 在每次按鍵前還原會被吃掉的輸入狀態。
struct Scene {
    name: &'static str,
    app: App,
    before: fn(&mut App),
    /// 畫面上有文字欄位正在輸入。
    typing: bool,
}

fn scene(name: &'static str, setup: impl FnOnce(&mut App)) -> Scene {
    let mut app = App::new();
    setup(&mut app);
    Scene { name, app, before: |_| {}, typing: false }
}

fn add_box(app: &mut App) -> String {
    app.exec(Command::AddPrim { kind: PrimKind::Box, params: Default::default(), t: Transform::default() });
    app.selection().first().cloned().expect("放置後應自動選取")
}

fn scenes() -> Vec<Scene> {
    let mut armed = scene("待選工具（擠出）", |_| {});
    armed.before = |app| app.input.armed = Some(Armed::Extrude);
    let mut typing = scene("文字欄位輸入中", |app| {
        add_box(app);
    });
    typing.typing = true;
    vec![
        scene("空文件", |_| {}),
        scene("選取一個方塊", |app| {
            add_box(app);
        }),
        scene("選取方塊且移動手把開著", |app| {
            add_box(app);
            app.gizmo.enabled = true;
        }),
        scene("草圖（選取工具）", |app| {
            app.start_sketch_at(Transform::default(), None, 0.0);
            app.sketch_session.as_mut().expect("應進入草圖").tool = SketchTool::Select;
        }),
        scene("草圖（矩形工具）", |app| {
            app.start_sketch_at(Transform::default(), None, 0.0);
            app.sketch_session.as_mut().expect("應進入草圖").tool = SketchTool::Rect;
        }),
        scene("草圖（智慧尺寸）", |app| {
            app.start_sketch_at(Transform::default(), None, 0.0);
            app.sketch_session.as_mut().expect("應進入草圖").tool = SketchTool::Dimension;
        }),
        scene("圓角面板", |app| {
            let solid_id = add_box(app);
            app.feature_session = Some(FeatureSession::new(FeatureKind::Fillet {
                solid_id,
                edges: vec![0],
                anchor_world: Vec3::ZERO,
            }));
        }),
        scene("陣列面板", |app| {
            add_box(app);
            app.toggle_pattern(PatKind::Rect);
            assert!(app.arrange.is_some(), "陣列面板應已開啟");
        }),
        armed,
        scene("說明開著", |app| {
            add_box(app);
            app.chrome.help_open = true;
        }),
        scene("環繞檢視", |app| app.chrome.nav = Some(viewport_egui::NavMode::Orbit)),
        scene("匯入單位對話框", |app| {
            add_box(app);
            app.io.unit_dialog = Some(crate::app::state::UnitDialog {
                kind: crate::app::state::UnitDialogKind::ExportStl,
                unit: geom::LengthUnit::Mm,
                path: None,
                pending_stl: None,
            });
        }),
        typing,
    ]
}

fn describe(exit: &InputExit) -> String {
    match exit {
        InputExit::RunAct(act) => format!("動作 {act:?}"),
        InputExit::FitAll { .. } => "全部置中".into(),
        InputExit::SetSketchTool(tool) => format!("草圖工具 {tool:?}"),
        InputExit::SetHelpOpen(open) => format!("說明 {open}"),
        InputExit::SetSelection(ids) => format!("選取 {} 個", ids.len()),
        InputExit::SetOk(msg) => format!("訊息「{msg}」"),
        InputExit::SetErr(msg) => format!("錯誤「{msg}」"),
        InputExit::ClearSubSel => "清除面邊選取".into(),
        InputExit::ClearMatLivePreview => "清除材質預覽".into(),
        InputExit::ClearNav => "結束檢視工具".into(),
        InputExit::DisableGizmo => "關閉移動手把".into(),
        InputExit::SketchCancelStep => "草圖退一步".into(),
        InputExit::ExitSketch => "離開草圖".into(),
        InputExit::ExitFeature => "離開特徵".into(),
        InputExit::CommitFeature => "套用特徵".into(),
        InputExit::FeatureTypeMain(text) => format!("特徵主欄輸入 {text}"),
        InputExit::CancelArrange => "取消安排工具".into(),
        InputExit::PatternCommit => "套用陣列".into(),
        InputExit::PatternType(text) => format!("陣列輸入 {text}"),
        _ => panic!("快速鍵排進了基準沒列到的出口，請補上說明文字"),
    }
}

/// 送一批事件給快速鍵分派，只收出口不執行，狀態才能重複使用。
fn press(s: &mut Scene, ctx: &Context, events: Vec<Event>, modifiers: Modifiers) -> String {
    (s.before)(&mut s.app);
    let Scene { app, typing, .. } = s;
    let field = |ui: &mut egui::Ui| {
        let mut text = String::new();
        ui.add(egui::TextEdit::singleline(&mut text).id(egui::Id::unique("shortcut_test_field"))).request_focus();
    };
    if *typing {
        ctx.run_ui(RawInput::default(), |ui| field(ui)).textures_delta.clear();
    }
    app.remember_focus(ctx);
    let mut out = String::new();
    // egui 會把修飾鍵留到下一幀，每次都明確送一次
    let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
    let mut frame = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
        let ctx = ui.ctx().clone();
        let (step, exits) = app.with_input_ctx(Some(&ctx), |c| {
            let step = c.handle_shortcuts(&ctx);
            (step, std::mem::take(c.exits))
        });
        let mut parts: Vec<String> = exits.iter().map(describe).collect();
        if let ShortcutStep::EnterSketchFinish(_) = step {
            parts.push("完成開放線段".into());
        }
        out = parts.join("；");
        if *typing {
            field(ui);
        }
    });
    frame.textures_delta.clear();
    out
}

fn key_events(key: Key, modifiers: Modifiers) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
        .to_vec()
}

fn modifier_sets() -> Vec<(String, Modifiers)> {
    (0..8)
        .map(|bits| {
            let (ctrl, shift, alt) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let name = [(ctrl, "Ctrl+"), (shift, "Shift+"), (alt, "Alt+")]
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, n)| *n)
                .collect();
            // command 與 ctrl 同開：三平台跑出同一份基準
            (name, Modifiers { alt, ctrl, shift, mac_cmd: false, command: ctrl })
        })
        .collect()
}

fn current_table() -> String {
    let mut out = String::new();
    for mut s in scenes() {
        let ctx = Context::default();
        out.push_str(&format!("[{}]\n", s.name));
        for (mod_name, mods) in modifier_sets() {
            for &key in Key::ALL {
                let got = press(&mut s, &ctx, key_events(key, mods), mods);
                if !got.is_empty() {
                    out.push_str(&format!("{mod_name}{} → {got}\n", key.name()));
                }
            }
        }
        for (name, event) in [
            ("剪貼簿複製", Event::Copy),
            ("剪貼簿貼上", Event::Paste("x".into())),
            ("打字 3", Event::Text("3".into())),
            ("打字 全形５", Event::Text("５".into())),
            ("打字 .", Event::Text(".".into())),
            ("打字 -", Event::Text("-".into())),
            ("打字 m", Event::Text("m".into())),
            ("打字 ,", Event::Text(",".into())),
        ] {
            let got = press(&mut s, &ctx, vec![event], Modifiers::NONE);
            if !got.is_empty() {
                out.push_str(&format!("{name} → {got}\n"));
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn industrial_shortcuts_match_the_baseline() {
    let now = current_table();
    if std::env::var_os("D123_UPDATE_SHORTCUT_BASELINE").is_some() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/app/input_ui/shortcut_baseline.txt");
        std::fs::write(path, &now).expect("寫入基準檔");
        return;
    }
    // lines() 比對：Windows 取出的檔案可能是 CRLF
    let (want, got): (Vec<_>, Vec<_>) = (BASELINE.lines().collect(), now.lines().collect());
    for (i, (w, g)) in want.iter().zip(&got).enumerate() {
        assert_eq!(g, w, "快速鍵行為與基準第 {} 行不同", i + 1);
    }
    assert_eq!(got.len(), want.len(), "快速鍵行為的行數與基準不同");
}
