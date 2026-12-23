//! 彈出選單（檔案/顯示/可見性/顏色）。
//! 顯示設定（模式/曝光/環境/背景/SSAO/挑選/吸附）走 ChromeExit
//! 出口，持久化寫法留在 adapter，與原逐行程式相同。

use super::{Act, ChromeCtx, ChromeExit, floating_frame};
use crate::PickFilter;
use egui::Color32;
use egui::Context;
use egui::CornerRadius;
use egui::Id;
use egui::Order;
use egui::Stroke;
use egui::vec2;
use session::Command;
use ui_kit::icons::Icons;
use ui_kit::icons::menu_row;
use viewport::DisplayMode;
use viewport::RenderBackground;
use viewport::RenderEnvironment;

const PALETTE: [&str; 15] = [
    "#8aa4c2", "#d9534f", "#f0ad4e", "#f7e463", "#5cb85c", "#3fb6b2", "#428bca", "#8e6bc4",
    "#e57fb1", "#7f8c8d", "#ffffff", "#4a4a4a", "#b5835a", "#c0d860", "#2c3e50",
];

/// 檔案動作：圖示、文字 key、動作。兩種介面模式共用。
pub(super) const FILE_ITEMS: [(&str, &str, Act); 6] = [
    ("new", "menu.file.new", Act::NewDoc),
    ("open", "menu.file.open", Act::Open),
    ("save", "menu.file.save", Act::Save),
    ("saveas", "menu.file.save_as", Act::SaveAs),
    ("import", "menu.file.import", Act::Import),
    ("export", "menu.file.export", Act::Export),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Menu {
    File,
    Display,
    Visibility,
    Color,
}


impl ChromeCtx<'_> {
    // 彈出選單共用一個入口依 Menu 種類分派，
    // 開合狀態在 ChromeState，點外面關閉由 toolbar 的守門處理。
    pub(crate) fn menu_ui(&mut self, ctx: &Context, icons: &Icons) {
        let Some((kind, pos, just_opened)) = self.state.menu else {
            return;
        };
        let mut fired: Option<Act> = None;
        let mut close = false;
        let shown = egui::Area::new(Id::unique(("chrome_menu", kind as u8)))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .constrain(true)
            .show(ctx, |ui| {
                floating_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    match kind {
                        Menu::File => {
                            if let Some(act) = self.file_menu_ui(ui, icons) {
                                fired = Some(act);
                            }
                        }
                        Menu::Display => {
                            self.display_modes_ui(ui, icons, &mut close);
                            ui.separator();
                            self.display_exposure_ui(ui);
                            ui.separator();
                            self.display_env_ui(ui, icons);
                            ui.separator();
                            self.display_pick_ui(ui, icons, &mut close);
                            ui.separator();
                            self.geom_snap_ui(ui, icons);
                        }
                        Menu::Visibility => {
                            if let Some(act) = self.visibility_menu_ui(ui, icons) {
                                fired = Some(act);
                            }
                        }
                        Menu::Color => self.color_menu_ui(ui, &mut close),
                    }
                });
            });
        let rect = shown.response.rect;
        let clicked_outside = !just_opened
            && ctx.input(|i| {
                i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
            });
        let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if close || escaped || fired.is_some() || clicked_outside {
            self.state.menu = None;
        } else {
            self.state.menu = Some((kind, pos, false));
        }
        if let Some(act) = fired {
            self.exits.push(ChromeExit::RunAct { act, anchor: rect });
        }
    }

    fn file_menu_ui(&mut self, ui: &mut egui::Ui, icons: &Icons) -> Option<Act> {
        let hint = "";
        for (icon, label, act) in FILE_ITEMS {
            if matches!(act, Act::Import) {
                ui.separator();
            }
            if menu_row(ui, icons, icon, self.tr(label), hint, false, true)
                .clicked()
            {
                return Some(act);
            }
        }
        None
    }

    // 顯示選單分模式/環境/挑選三段，欄位順序與原選單一致。
    pub(super) fn display_modes_ui(&mut self, ui: &mut egui::Ui, icons: &Icons, close: &mut bool) {
        for (label, mode) in [
            ("menu.display.general", DisplayMode::ShadedEdges),
            ("menu.display.render_preview", DisplayMode::RenderPreview),
            ("menu.display.shaded", DisplayMode::Shaded),
            ("menu.display.wire", DisplayMode::Wire),
        ] {
            if menu_row(
                ui,
                icons,
                "display",
                self.tr(label),
                "",
                self.core.display_mode == mode,
                true,
            )
            .clicked()
            {
                self.exits.push(ChromeExit::SetDisplayMode(mode));
                *close = true;
            }
        }
    }

    pub(super) fn display_exposure_ui(&mut self, ui: &mut egui::Ui) {
        // 曝光滑桿（D-R10）：只影響渲染預覽，變更即持久化
        let exposure_label = self.tr("menu.display.exposure").to_owned();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(exposure_label).size(11.0).weak());
            let mut exposure = self.core.render_exposure;
            if ui
                .add(
                    egui::Slider::new(&mut exposure, 0.2..=3.0)
                        .show_value(true),
                )
                .changed()
            {
                self.exits.push(ChromeExit::SetExposure(exposure));
            }
        });
    }

    pub(super) fn display_env_ui(&mut self, ui: &mut egui::Ui, icons: &Icons) {
        // 環境選擇＋SSAO（0.3 階段 B）：只影響渲染預覽，即時預覽並持久化
        ui.label(
            egui::RichText::new(self.tr("menu.display.environment"))
                .size(11.0)
                .weak(),
        );
        for (label, env) in [
            ("menu.display.env_studio", RenderEnvironment::Studio),
            ("menu.display.env_outdoor", RenderEnvironment::Outdoor),
            ("menu.display.env_indoor", RenderEnvironment::Indoor),
        ] {
            if menu_row(
                ui,
                icons,
                "display",
                self.tr(label),
                "",
                self.core.render_env == env,
                true,
            )
            .clicked()
            {
                self.exits.push(ChromeExit::SetRenderEnv(env));
            }
        }
        ui.label(
            egui::RichText::new(self.tr("menu.display.background"))
                .size(11.0)
                .weak(),
        );
        for (label, bg) in [
            ("menu.display.bg_environment", RenderBackground::Environment),
            ("menu.display.bg_white", RenderBackground::White),
        ] {
            if menu_row(
                ui,
                icons,
                "display",
                self.tr(label),
                "",
                RenderBackground::effective(
                    DisplayMode::RenderPreview,
                    self.core.show_grid,
                ) == bg,
                true,
            )
            .clicked()
            {
                // 背景與格線連動：全白＝隱藏格線，環境＝顯示格線
                self.exits.push(ChromeExit::SetRenderBg(bg));
            }
        }
        if menu_row(
            ui,
            icons,
            "display",
            self.tr("menu.display.ssao"),
            "",
            self.core.render_ssao,
            true,
        )
        .clicked()
        {
            self.exits.push(ChromeExit::SetSsao(!self.core.render_ssao));
        }
    }

    pub(super) fn display_pick_ui(&mut self, ui: &mut egui::Ui, icons: &Icons, close: &mut bool) {
        ui.label(
            egui::RichText::new(self.tr("menu.display.pick_filter"))
                .size(11.0)
                .weak(),
        );
        for pf in [
            PickFilter::Auto,
            PickFilter::Face,
            PickFilter::Edge,
            PickFilter::Vertex,
            PickFilter::Solid,
        ] {
            if menu_row(
                ui,
                icons,
                "select",
                pf.label(self.i18n()),
                "",
                self.core.pick_filter == pf,
                true,
            )
            .clicked()
            {
                self.exits.push(ChromeExit::SetPickFilter(pf));
                *close = true;
            }
        }
    }

    pub(super) fn geom_snap_ui(&mut self, ui: &mut egui::Ui, icons: &Icons) {
        if menu_row(
            ui,
            icons,
            "snapon",
            self.tr("menu.display.geom_snap"),
            "",
            self.core.snap_geom,
            true,
        )
        .clicked()
        {
            self.exits.push(ChromeExit::ToggleGeomSnap);
        }
    }

    fn visibility_menu_ui(&mut self, ui: &mut egui::Ui, icons: &Icons) -> Option<Act> {
        let has_sel = !self.selection().is_empty();
        let has_hidden = self.doc().nodes.iter().any(|n| n.hidden());
        if menu_row(
            ui,
            icons,
            "hide",
            self.tr("menu.visibility.hide_selected"),
            "",
            false,
            has_sel,
        )
        .clicked()
        {
            return Some(Act::Hide);
        }
        if menu_row(
            ui,
            icons,
            "show",
            self.tr("menu.visibility.show_all"),
            "Shift+H",
            false,
            has_hidden,
        )
        .clicked()
        {
            return Some(Act::ShowAll);
        }
        None
    }

    pub(super) fn color_menu_ui(&mut self, ui: &mut egui::Ui, close: &mut bool) {
        egui::Grid::new("palette")
            .spacing([5.0, 5.0])
            .show(ui, |ui| {
                for (i, hex) in PALETTE.iter().enumerate() {
                    let c = Color32::from_hex(hex).unwrap_or(Color32::GRAY);
                    let (r, resp) = ui.allocate_exact_size(
                        vec2(26.0, 26.0),
                        egui::Sense::click(),
                    );
                    let edge = if resp.hovered() {
                        Color32::from_rgb(47, 116, 208)
                    } else {
                        Color32::from_black_alpha(64)
                    };
                    ui.painter().rect(
                        r,
                        CornerRadius::same(5),
                        c,
                        Stroke::new(1.5, edge),
                        egui::StrokeKind::Inside,
                    );
                    if resp.on_hover_text(*hex).clicked() {
                        let ids = self.selection().to_vec();
                        self.queue_exec(Command::SetColor {
                            ids,
                            color: (*hex).to_owned(),
                        });
                        *close = true;
                    }
                    if i % 5 == 4 {
                        ui.end_row();
                    }
                }
            });
    }

}
