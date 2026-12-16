use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Theme, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ui_kit::icons::{Icons, Tile, tool_tile};
use ui_kit::material_ui::{
    MaterialNames, MaterialPickerAction, MaterialPickerState, MaterialTexts,
    material_picker_contents, palette_swatches,
};
use ui_kit::{configure_style_and_fonts, num_field_unit, toolbar_button};

// 與 assets/locales/zh-TW.toml 的 panel.material／dialog.material 相同
const ZH_TEXTS: MaterialTexts<'static> = MaterialTexts {
    window_title: "材質與顏色",
    need_selection: "請先選取至少一個物體再調整材質或顏色。",
    hex_label: "色碼",
    overlay_label: "套用顏色疊加",
    overlay_hint: "勾選後以上面顏色覆蓋材質；預設材質一律使用此顏色。",
    palette_label: "常用色盤",
    current_fmt: "目前：{name}（金屬 {metal}% / 粗糙 {rough}%）",
    preset_hover_fmt: "{category}：{name}",
    custom_title: "自訂材質",
    custom_delete: "刪除",
    builtin_title: "內建貼圖",
    open_library: "材質庫…",
    library_title: "我的材質",
    import_material: "匯入材質…",
    metallic_label: "金屬度",
    roughness_label: "粗糙度",
    clearcoat_label: "清漆",
    texture_scale_label: "貼圖比例（mm／張）",
};

#[derive(Default)]
struct NumericField {
    text: String,
    commits: Vec<f64>,
}

fn numeric_field() -> Harness<'static, NumericField> {
    Harness::builder()
        .with_size(vec2(240.0, 96.0))
        .with_theme(Theme::Light)
        // 測試送入的全形字元可能沒有對應的系統字形。
        .allow_missing_glyphs()
        .with_context_setup(configure_style_and_fonts)
        .build_ui_state(
            |ui, state: &mut NumericField| {
                let (committed, _) = num_field_unit(ui, "Width", &mut state.text, 100.0, "mm");
                if let Some(value) = committed {
                    state.commits.push(value);
                }
                toolbar_button(ui, "Other tool", false);
            },
            NumericField {
                text: "20".into(),
                ..Default::default()
            },
        )
}

fn replace_text<State>(harness: &mut Harness<'_, State>, text: &str) {
    harness.get_by_role(Role::TextInput).click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.event(Event::Text(text.into()));
    harness.run();
}

#[test]
fn numeric_field_normalizes_fullwidth_input_and_enter_commits_once() {
    let mut harness = numeric_field();
    replace_text(&mut harness, "－１２．５");
    assert_eq!(harness.state().text, "-12.5");
    assert!(harness.state().commits.is_empty());

    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().commits, [-12.5]);
}

#[test]
fn numeric_field_commits_on_blur_and_rejects_escape_or_invalid_input() {
    let mut harness = numeric_field();
    replace_text(&mut harness, "25.75");
    harness.get_by_label("Other tool").click();
    harness.run();
    assert_eq!(harness.state().commits, [25.75]);

    replace_text(&mut harness, "18");
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().commits, [25.75]);

    replace_text(&mut harness, "1.2.3");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().commits, [25.75]);
}

#[derive(Default)]
struct MaterialPanel {
    picker: MaterialPickerState,
    commits: Vec<(String, bool, String)>,
}

#[test]
fn material_picker_normalizes_hex_and_commits_overlay() {
    let mut harness = Harness::builder()
        .with_size(vec2(480.0, 400.0))
        .with_theme(Theme::Light)
        .allow_missing_glyphs()
        .with_context_setup(configure_style_and_fonts)
        .build_ui_state(
            |ui, state: &mut MaterialPanel| {
                if let MaterialPickerAction::Commit { mat, color } = material_picker_contents(
                    ui,
                    &mut state.picker,
                    true,
                    &ZH_TEXTS,
                    &MaterialNames::default(),
                    &[],
                    &[],
                ) {
                    state.commits.push((mat.preset, mat.overlay, color));
                }
            },
            MaterialPanel::default(),
        );

    replace_text(&mut harness, "#AABBCC");
    assert_eq!(harness.state().picker.hex_buf, "#AABBCC");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().picker.hex_buf, "#aabbcc");
    assert_eq!(
        harness.state().commits,
        [("default".into(), false, "#aabbcc".into())]
    );

    replace_text(&mut harness, "invalid");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().picker.hex_buf, "#aabbcc");
    assert_eq!(harness.state().commits.len(), 1);

    harness.get_by_label("套用顏色疊加").click();
    harness.run();
    assert_eq!(
        harness.state().commits.last(),
        Some(&("default".into(), true, "#aabbcc".into()))
    );
    assert_eq!(harness.state().commits.len(), 2);
}

struct ComponentPanel {
    icons: Option<Icons>,
    tool_centers: [Pos2; 3],
    clicks: Vec<usize>,
    color: String,
    palette_start: Pos2,
    dimension: String,
}

fn click_at(harness: &mut Harness<'_, ComponentPanel>, pos: Pos2) {
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
}

#[test]
fn toolbar_and_palette_render_active_disabled_and_selected_states() {
    let state = ComponentPanel {
        icons: None,
        tool_centers: [Pos2::ZERO; 3],
        clicks: Vec::new(),
        color: "#8aa4c2".into(),
        palette_start: Pos2::ZERO,
        dimension: "20".into(),
    };
    let mut harness = Harness::builder()
        .with_size(vec2(372.0, 112.0))
        .with_theme(Theme::Light)
        .with_render_cursor(false)
        .with_context_setup(|ctx| {
            configure_style_and_fonts(ctx);
            // 固定基準圖所用字型，使圖像不受作業系統字型影響。
            ctx.set_fonts(egui::FontDefinitions::default());
        })
        .build_ui_state(
            |ui, state: &mut ComponentPanel| {
                let icons = state.icons.get_or_insert_with(|| Icons::load(ui.ctx()));
                ui.horizontal(|ui| {
                    for (index, (icon, label, enabled)) in [
                        ("box", "Box", true),
                        ("cylinder", "Cylinder", true),
                        ("union", "Union", false),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let tile = tool_tile(
                            ui,
                            icons,
                            Tile {
                                icon,
                                label,
                                caret: index == 0,
                                active: state.clicks.last().copied().unwrap_or(0) == index,
                                enabled,
                                icon_size: 20.0,
                                min_width: 52.0,
                                font_size: 12.0,
                            },
                        );
                        state.tool_centers[index] = tile.rect.center();
                        if tile.clicked() {
                            state.clicks.push(index);
                        }
                    }
                });
                num_field_unit(ui, "Width", &mut state.dimension, 72.0, "mm");
                state.palette_start = ui.next_widget_position();
                if let Some(hex) = palette_swatches(ui, &state.color) {
                    state.color = hex;
                }
            },
            state,
        );

    let disabled = harness.state().tool_centers[2];
    click_at(&mut harness, disabled);
    assert!(harness.state().clicks.is_empty());
    let enabled = harness.state().tool_centers[1];
    click_at(&mut harness, enabled);
    assert_eq!(harness.state().clicks, [1]);

    // 第二個色格中心。每格 20 pt，間距 4 pt。
    let red = harness.state().palette_start + vec2(34.0, 10.0);
    click_at(&mut harness, red);
    assert_eq!(harness.state().color, "#d9534f");
    harness.remove_cursor();
    harness.run();
    harness.snapshot("toolbar_and_palette");
}
