//! 建築CAD模式的選單列。項目來自 `arch_items::MENUS`，每一列的名稱、
//! 圖示與可用狀態由工具目錄查回，動作一律經 `ChromeExit` 交給 App。

use super::arch_items::{Item, MENUS};
use super::catalog::Tool;
use super::{Act, ChromeCtx, ChromeExit};
use crate::input::{KeyAction, shortcut_label};
use egui::containers::menu::{MenuBar, MenuConfig, SubMenu, SubMenuButton};
use egui::{Align, Context, Layout, Margin, PopupCloseBehavior, Rect, Response, ScrollArea, Ui, pos2, vec2};
use ui_kit::icons::{Icons, TEXT, menu_row};

const MENUBAR_HEIGHT: f32 = 32.0;

/// 畫選單需要的共用資料。
struct MenuEnv<'a> {
    icons: &'a Icons,
    tools: &'a [Tool],
    fired: Option<(Act, Rect)>,
}

impl ChromeCtx<'_> {
    pub(crate) fn menubar_ui(&mut self, ui: &mut Ui) {
        let icons = self.state.icons(&ui.ctx().clone());
        let tools = self.arch_tools();
        let mut env = MenuEnv { icons: &icons, tools: &tools, fired: None };
        egui::Panel::top("arch_menubar")
            .exact_size(MENUBAR_HEIGHT)
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(Margin::symmetric(8, 3)))
            .show(ui, |ui| {
                MenuBar::new().ui(ui, |ui| {
                    let (logo, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                    icons.paint(ui, logo, "logo", 1.0);
                    for (label, items) in MENUS {
                        let title = self.tr(label).to_owned();
                        ui.menu_button(title, |ui| {
                            // 視窗矮時長選單改為捲動，最後幾項才按得到
                            let max_h = (ui.ctx().content_rect().height() - MENUBAR_HEIGHT - 24.0).max(120.0);
                            // 浮動視窗預設只給 400 高，不放寬長選單會被截斷
                            ui.set_max_height(max_h);
                            ScrollArea::vertical().max_height(max_h).show(ui, |ui| self.menu_items_ui(ui, &mut env, items));
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.language_menu_ui(ui);
                        self.profile_menu_ui(ui);
                    });
                });
            });
        if let Some((act, anchor)) = env.fired {
            self.exits.push(ChromeExit::RunAct { act, anchor });
        }
    }

    fn menu_items_ui(&mut self, ui: &mut Ui, env: &mut MenuEnv<'_>, items: &'static [Item]) {
        ui.spacing_mut().item_spacing.y = 1.0;
        for item in items {
            match *item {
                Item::Sep => {
                    ui.separator();
                }
                Item::Act(act) => self.menu_act_ui(ui, env, act),
                Item::Sub(icon, label, items) => {
                    self.submenu_ui(ui, env, icon, label, |c, ui, env| c.menu_items_ui(ui, env, items));
                }
                other => self.menu_setting_ui(ui, env, other),
            }
        }
    }

    fn menu_act_ui(&mut self, ui: &mut Ui, env: &mut MenuEnv<'_>, act: Act) {
        let Some(t) = env.tools.iter().find(|t| t.act == act) else { return };
        let key = shortcut_label(self.core.profile, KeyAction::Act(act), self.i18n()).unwrap_or_default();
        let r = menu_row(ui, env.icons, t.icon, self.i18n().t(t.label), &key, t.active, t.enabled);
        // 灰顯的項目才需要解釋；一般項目每列都跳提示會擋住選單
        if !t.enabled {
            r.on_hover_text(self.arch_tip(t));
        } else if r.clicked() {
            env.fired = Some((act, r.rect));
        }
    }

    /// 一列加右側箭頭，停留或點按展開子選單。
    fn submenu_ui(
        &mut self,
        ui: &mut Ui,
        env: &mut MenuEnv<'_>,
        icon: &str,
        label: &'static str,
        body: impl FnOnce(&mut Self, &mut Ui, &mut MenuEnv<'_>),
    ) -> Response {
        let r = menu_row(ui, env.icons, icon, self.tr(label), "", false, true);
        let arrow = Rect::from_center_size(pos2(r.rect.right() - 14.0, r.rect.center().y), vec2(12.0, 12.0));
        ui.painter().add(SubMenuButton::arrow_shape(arrow, TEXT));
        // 滑桿與連續調整的設定點了不收，點選單外面才關；一般項目自己呼叫 close
        let keep_open = label == "menu.bar.sub_render";
        let close = if keep_open { PopupCloseBehavior::CloseOnClickOutside } else { PopupCloseBehavior::CloseOnClick };
        SubMenu::new()
            .config(MenuConfig::new().close_behavior(close))
            .show(ui, &r, |ui| body(self, ui, env));
        r
    }

    /// 顯示設定與沒有對應 `Act` 的項目。
    fn menu_setting_ui(&mut self, ui: &mut Ui, env: &mut MenuEnv<'_>, item: Item) {
        let icons = env.icons;
        let ctx = ui.ctx().clone();
        // 選單自己會在點按後關閉，內容函式回報的關閉要求不需要
        let mut close = false;
        match item {
            Item::DisplayModes => self.display_modes_ui(ui, icons, &mut close),
            Item::RenderSettings => {
                self.submenu_ui(ui, env, "display", "menu.bar.sub_render", |c, ui, env| {
                    c.display_exposure_ui(ui);
                    ui.separator();
                    c.display_env_ui(ui, env.icons);
                });
            }
            Item::PickFilter => {
                self.submenu_ui(ui, env, "select", "menu.display.pick_filter", |c, ui, env| {
                    c.display_pick_ui(ui, env.icons, &mut false);
                });
            }
            Item::Palette => {
                self.submenu_ui(ui, env, "color", "tool.color.label", |c, ui, _| {
                    let has_sel = !c.selection().is_empty();
                    if !has_sel {
                        ui.label(c.tr("panel.hint.color_need_selection"));
                    }
                    ui.add_enabled_ui(has_sel, |ui| c.color_menu_ui(ui, &mut false));
                });
            }
            Item::GeomSnap => self.geom_snap_ui(ui, icons),
            Item::Grid => self.setting_row(ui, icons, "grid", "menu.bar.grid", self.core.show_grid, ChromeExit::ToggleGrid),
            Item::SnapOn => {
                let on = self.core.snap_enabled;
                self.setting_row(ui, icons, "snapon", "menu.bar.snap", on, ChromeExit::ToggleSnapEnabled);
            }
            Item::FitAll => {
                let key = shortcut_label(self.core.profile, KeyAction::FitAll, self.i18n()).unwrap_or_default();
                if menu_row(ui, icons, "fit", self.tr("tool.fit.tip"), &key, false, true).clicked() {
                    self.fit_all(&ctx);
                }
            }
            Item::Screenshot => {
                if menu_row(ui, icons, "screenshot", self.tr("menu.bar.screenshot"), "", false, true).clicked()
                    && let Some(stage) = self.state.last_stage
                {
                    self.open_shot_dialog(&ctx, stage);
                }
            }
            Item::Explode => self.setting_row(ui, icons, "exploded", "menu.bar.explode", false, ChromeExit::OpenExplode),
            Item::Tray => self.setting_row(ui, icons, "", "menu.bar.tray", self.core.tray_open, ChromeExit::ToggleTray),
            Item::UpdateCheck => {
                self.setting_row(ui, icons, "", "tool.update.label", false, ChromeExit::StartUpdateCheck);
            }
            Item::AllTools | Item::Act(_) | Item::Sep | Item::Sub(..) => {}
        }
    }

    fn setting_row(&mut self, ui: &mut Ui, icons: &Icons, icon: &str, label: &'static str, on: bool, exit: ChromeExit) {
        if menu_row(ui, icons, icon, self.tr(label), "", on, true).clicked() {
            self.exits.push(exit);
        }
    }

    pub(super) fn fit_all(&mut self, ctx: &Context) {
        self.exits.push(ChromeExit::FitAll { now: ctx.input(|i| i.time) });
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests;
