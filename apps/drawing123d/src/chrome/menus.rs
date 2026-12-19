//! 彈出選單（檔案/顯示/可見性/顏色）。

use super::{Act, floating_frame};
use crate::App;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Menu {
    File,
    Display,
    Visibility,
    Color,
}


impl App {
    // 彈出選單共用一個入口依 Menu 種類分派，
    // 開合狀態在 ChromeState，點外面關閉由 toolbar 的守門處理。
    pub(super) fn menu_ui(&mut self, ctx: &Context, icons: &Icons) {
        let Some((kind, pos, just_opened)) = self.chrome.menu else {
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
                            for (icon, label, hint, act) in [
                                ("new", "menu.file.new", "", Act::NewDoc),
                                ("open", "menu.file.open", "", Act::Open),
                                ("save", "menu.file.save", "", Act::Save),
                                ("saveas", "menu.file.save_as", "", Act::SaveAs),
                                ("import", "menu.file.import", "", Act::Import),
                                ("export", "menu.file.export", "", Act::Export),
                            ] {
                                if matches!(act, Act::Import) {
                                    ui.separator();
                                }
                                if menu_row(ui, icons, icon, self.tr(label), hint, false, true)
                                    .clicked()
                                {
                                    fired = Some(act);
                                }
                            }
                        }
                        Menu::Display => {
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
                                    self.display_mode == mode,
                                    true,
                                )
                                .clicked()
                                {
                                    self.display_mode = mode;
                                    close = true;
                                }
                            }
                            ui.separator();
                            // 曝光滑桿（D-R10）：只影響渲染預覽，變更即持久化
                            let exposure_label = self.tr("menu.display.exposure").to_owned();
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(exposure_label).size(11.0).weak());
                                let mut exposure = self.render_exposure;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut exposure, 0.2..=3.0)
                                            .show_value(true),
                                    )
                                    .changed()
                                {
                                    self.render_exposure = exposure;
                                    crate::save_exposure(exposure);
                                }
                            });
                            ui.separator();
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
                                    self.render_env == env,
                                    true,
                                )
                                .clicked()
                                {
                                    self.render_env = env;
                                    crate::save_env(env);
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
                                        self.show_grid,
                                    ) == bg,
                                    true,
                                )
                                .clicked()
                                {
                                    // 背景與格線連動：全白＝隱藏格線，環境＝顯示格線
                                    self.show_grid = !bg.is_white();
                                    self.render_bg = bg;
                                    crate::save_bg(bg);
                                }
                            }
                            if menu_row(
                                ui,
                                icons,
                                "display",
                                self.tr("menu.display.ssao"),
                                "",
                                self.render_ssao,
                                true,
                            )
                            .clicked()
                            {
                                self.render_ssao = !self.render_ssao;
                                crate::save_ssao(self.render_ssao);
                            }
                            ui.separator();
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
                                    pf.label(&self.i18n),
                                    "",
                                    self.pick_filter == pf,
                                    true,
                                )
                                .clicked()
                                {
                                    self.pick_filter = pf;
                                    close = true;
                                }
                            }
                            ui.separator();
                            if menu_row(
                                ui,
                                icons,
                                "snapon",
                                self.tr("menu.display.geom_snap"),
                                "",
                                self.snap_cfg.geom_snap,
                                true,
                            )
                            .clicked()
                            {
                                self.snap_cfg.geom_snap = !self.snap_cfg.geom_snap;
                            }
                        }
                        Menu::Visibility => {
                            let has_sel = !self.session.selection.is_empty();
                            let has_hidden = self.session.doc.nodes.iter().any(|n| n.hidden());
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
                                fired = Some(Act::Hide);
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
                                fired = Some(Act::ShowAll);
                            }
                        }
                        Menu::Color => {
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
                                            let ids = self.session.selection.clone();
                                            self.exec(Command::SetColor {
                                                ids,
                                                color: (*hex).to_owned(),
                                            });
                                            close = true;
                                        }
                                        if i % 5 == 4 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        }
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
            self.chrome.menu = None;
        } else {
            self.chrome.menu = Some((kind, pos, false));
        }
        if let Some(act) = fired {
            self.run_act(act, rect, ctx);
        }
    }
}
