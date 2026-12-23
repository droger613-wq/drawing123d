//! 建築CAD模式的左側工具列：兩欄小圖示，常用工具一次按到；
//! 其餘在「全部工具」面板，內容就是工業CAD模式的同一份分類目錄。

use super::arch_items::{Item, TOOLBAR};
use super::{Act, ChromeCtx, ChromeExit, floating_frame};
use egui::{Id, Margin, Order, Rect, RichText, ScrollArea, Ui, pos2, vec2};
use ui_kit::icons::{Icons, Tile, compact_icon_button, tool_tile};

const WIDTH: f32 = 70.0;
/// 「全部工具」面板的內容寬度，一列約放五個工具。
const PALETTE_WIDTH: f32 = 330.0;

impl ChromeCtx<'_> {
    pub(crate) fn arch_toolbar_ui(&mut self, ui: &mut Ui) {
        let icons = self.state.icons(&ui.ctx().clone());
        let tools = self.arch_tools();
        let mut fired: Option<(Act, Rect)> = None;
        let mut palette_button = None;
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(Margin::symmetric(5, 6));
        let panel = egui::Panel::left("arch_toolbar").resizable(false).exact_size(WIDTH).frame(frame).show(ui, |ui| {
            ScrollArea::vertical().id_salt("arch_toolbar_scroll").show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for (i, group) in TOOLBAR.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    for pair in group.chunks(2) {
                        ui.horizontal(|ui| {
                            for item in pair {
                                match *item {
                                    Item::Act(act) => {
                                        let Some(t) = tools.iter().find(|t| t.act == act) else { continue };
                                        let name = self.i18n().t(t.label);
                                        let r = compact_icon_button(ui, &icons, t.icon, name, t.active, t.enabled)
                                            .on_hover_text(self.arch_tip(t));
                                        if r.clicked() {
                                            fired = Some((act, r.rect));
                                        }
                                    }
                                    Item::FitAll => self.fit_button_ui(ui, &icons),
                                    Item::AllTools => palette_button = Some(self.palette_button_ui(ui, &icons)),
                                    _ => {}
                                }
                            }
                        });
                    }
                }
            });
        });
        if self.state.all_tools_open {
            let panel = panel.response.rect;
            self.all_tools_ui(ui, &icons, panel, palette_button, &mut fired);
        }
        if let Some((act, anchor)) = fired {
            self.state.all_tools_open = false;
            self.exits.push(ChromeExit::RunAct { act, anchor });
        }
    }

    fn fit_button_ui(&mut self, ui: &mut Ui, icons: &Icons) {
        let name = self.tr("tool.fit.tip");
        if compact_icon_button(ui, icons, "fit", name, false, true).on_hover_text(self.fit_tip()).clicked() {
            let ctx = ui.ctx().clone();
            self.fit_all(&ctx);
        }
    }

    fn palette_button_ui(&mut self, ui: &mut Ui, icons: &Icons) -> Rect {
        let name = self.tr("tool.all_tools.label");
        let r = compact_icon_button(ui, icons, "all-tools", name, self.state.all_tools_open, true)
            .on_hover_text(format!("{name}\n{}", self.tr("tool.all_tools.tip")));
        if r.clicked() {
            self.state.all_tools_open = !self.state.all_tools_open;
        }
        r.rect
    }

    /// 工具列右邊展開的分類面板；選了工具、點外面或按 Esc 收起。
    fn all_tools_ui(
        &mut self,
        ui: &mut Ui,
        icons: &Icons,
        panel: Rect,
        button: Option<Rect>,
        fired: &mut Option<(Act, Rect)>,
    ) {
        let ctx = ui.ctx().clone();
        let max_h = (panel.height() - 24.0).max(120.0);
        let shown = egui::Area::new(Id::unique("arch_all_tools"))
            .order(Order::Foreground)
            .fixed_pos(pos2(panel.right() + 6.0, panel.top() + 6.0))
            .constrain(true)
            .show(&ctx, |ui| {
                floating_frame().inner_margin(8).show(ui, |ui| {
                    ui.set_width(PALETTE_WIDTH);
                    ui.set_max_height(max_h);
                    ScrollArea::vertical().id_salt("arch_all_tools_scroll").max_height(max_h).show(ui, |ui| {
                        for cat in self.categories() {
                            ui.label(RichText::new(self.i18n().t(cat.label)).strong().size(12.5));
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                                for t in &cat.tools {
                                    let tile = Tile {
                                        icon: t.icon,
                                        label: self.i18n().t(t.label),
                                        caret: false,
                                        active: t.active,
                                        enabled: t.enabled,
                                        icon_size: 26.0,
                                        min_width: 58.0,
                                        font_size: 11.0,
                                    };
                                    let r = tool_tile(ui, icons, tile).on_hover_text(self.arch_tip(t));
                                    if r.clicked() {
                                        *fired = Some((t.act, r.rect));
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
                });
            });
        let keep = [Some(shown.response.rect), button];
        let outside = ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer.interact_pos().is_some_and(|p| !keep.iter().flatten().any(|r| r.contains(p)))
        });
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.state.all_tools_open = false;
        }
    }
}
