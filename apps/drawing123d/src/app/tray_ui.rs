//! 建築CAD模式的右側托盤：屬性、材質、物件樹、零件庫等各成一區，
//! 可以同時展開好幾區，也可以整個收成一條窄邊。
//!
//! 開合狀態直接用各領域原本的旗標（`parts.open`、`show_exploded`…），
//! 工具與選單設旗標就能打開對應的區。工業CAD模式的停靠面板
//! （`dock.rs`）會把旗標收斂成只剩一個，所以兩種模式各走各的同步。

use eframe::egui::{self, Align, CornerRadius, Rect, RichText, ScrollArea, Sense, UiBuilder, pos2, vec2};
use egui::Ui;
use ui_kit::LIGHT_CAD;
use ui_kit::icons::HOVER_FILL;

use super::state::App;
use crate::UiProfile;
use crate::chrome::Act;
use crate::dock::DockState;
use crate::library_panel::DefView;

const HEADER_H: f32 = 28.0;
const COLLAPSED_W: f32 = 26.0;

/// 托盤的一區，順序同畫面由上到下。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TraySection {
    Props,
    Material,
    Tree,
    Components,
    Parts,
    Shared,
    Holes,
    Anim,
}

const N: usize = 8;

impl TraySection {
    pub(crate) const ALL: [Self; N] = [
        Self::Props,
        Self::Material,
        Self::Tree,
        Self::Components,
        Self::Parts,
        Self::Shared,
        Self::Holes,
        Self::Anim,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::Props => "panel.dock.tab_props",
            Self::Material => "tool.material.label",
            Self::Tree => "panel.dock.tree_title",
            Self::Components => "panel.comp.title",
            Self::Parts => "panel.dock.tab_parts",
            Self::Shared => "panel.dock.tab_shared",
            Self::Holes => "panel.dock.tab_holes",
            Self::Anim => "panel.dock.tab_anim",
        }
    }

    /// 內容區的最小高度；開很多區放不下時托盤整體捲動，不把每區壓扁。
    fn min_height(self) -> f32 {
        match self {
            Self::Tree => 140.0,
            Self::Props => 200.0,
            _ => 260.0,
        }
    }

    /// 選單與工具列上「開關這一區」的動作。動畫不在內：它還要進出動畫模式。
    pub(crate) fn from_act(act: Act) -> Option<Self> {
        Some(match act {
            Act::Material => Self::Material,
            Act::ObjectTree | Act::Exploded => Self::Tree,
            Act::Components => Self::Components,
            Act::PartsLibrary => Self::Parts,
            Act::SharedHoles => Self::Shared,
            Act::ThreadHoles => Self::Holes,
            _ => return None,
        })
    }
}

pub(crate) struct TrayState {
    pub(crate) collapsed: bool,
    /// 屬性區沒有其他地方的旗標，開合記在這裡。
    props_open: bool,
    /// 上一幀各區的開合，用來看出哪一區剛被打開。
    prev: [bool; N],
    /// 剛打開、要捲到看得見的區。
    reveal: Option<TraySection>,
    ai_was_open: bool,
    /// 因為 AI 面板打開才收起的，AI 面板關掉時要還原。
    collapsed_for_ai: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            collapsed: false,
            props_open: true,
            prev: [false; N],
            reveal: None,
            ai_was_open: false,
            collapsed_for_ai: false,
        }
    }
}

impl App {
    pub(crate) fn tray_section_open(&self, s: TraySection) -> bool {
        match s {
            TraySection::Props => self.tray.props_open,
            TraySection::Material => self.mat.picker.open,
            TraySection::Tree => self.show_exploded,
            TraySection::Components => self.components.open,
            TraySection::Parts => self.parts_open(),
            TraySection::Shared => self.shared_open(),
            TraySection::Holes => self.holes_open(),
            TraySection::Anim => self.anim.open,
        }
    }

    fn set_tray_section(&mut self, s: TraySection, open: bool) {
        match s {
            TraySection::Props => self.tray.props_open = open,
            TraySection::Material => {
                self.mat.picker.open = open;
                self.mat.live_preview = None;
            }
            TraySection::Tree => self.show_exploded = open,
            TraySection::Components => self.components.open = open,
            TraySection::Parts => self.set_parts_open(open),
            TraySection::Shared => self.set_shared_open(open),
            TraySection::Holes => self.set_holes_open(open),
            TraySection::Anim => self.anim.open = open,
        }
    }

    fn tray_flags(&self) -> [bool; N] {
        TraySection::ALL.map(|s| self.tray_section_open(s))
    }

    /// 選單或快速鍵開關一區：看得到就收起，托盤收著或這區關著就打開。
    pub(crate) fn tray_toggle(&mut self, s: TraySection) {
        let open = self.tray.collapsed || !self.tray_section_open(s);
        self.set_tray_section(s, open);
        if open {
            self.tray.collapsed = false;
            self.tray.reveal = Some(s);
        }
    }

    /// 切換介面模式後的開場：建築CAD模式先開屬性與物件樹，工業CAD模式全部收起。
    /// 動畫旗標不動，切換前在動畫模式就留在動畫模式。
    pub(super) fn reset_side_panels(&mut self) {
        let anim_open = self.anim.open;
        self.dock_hide();
        let arch = self.profile == UiProfile::Architectural;
        for s in TraySection::ALL {
            let open = arch && matches!(s, TraySection::Props | TraySection::Tree);
            self.set_tray_section(s, open);
        }
        self.anim.open = anim_open;
        self.mat.brush = None;
        self.tray = TrayState { prev: self.tray_flags(), ai_was_open: self.ai.open, ..Default::default() };
    }

    /// 每幀在選單列之前呼叫：有哪一區剛被打開就展開托盤並捲過去。
    pub(crate) fn tray_sync(&mut self) {
        // 任何方式打開動畫區都進入動畫模式（和停靠面板相同）
        self.anim.mode |= self.anim.open;
        let cur = self.tray_flags();
        if let Some(i) = (0..N).find(|&i| cur[i] && !self.tray.prev[i]) {
            self.tray.collapsed = false;
            self.tray.reveal = Some(TraySection::ALL[i]);
        }
        self.tray.prev = cur;
        // AI 面板也在右側，兩個並排 3D 畫面會太窄
        if self.ai.open != self.tray.ai_was_open {
            self.tray.ai_was_open = self.ai.open;
            if self.ai.open {
                self.tray.collapsed_for_ai = !self.tray.collapsed;
                self.tray.collapsed = true;
            } else if std::mem::take(&mut self.tray.collapsed_for_ai) {
                self.tray.collapsed = false;
            }
        }
    }

    /// 要在 `CentralPanel` 之前呼叫，視口才會讓出位置。
    pub(crate) fn tray_ui(&mut self, ui: &mut Ui) {
        if self.tray.collapsed {
            egui::Panel::right("arch_tray_collapsed")
                .resizable(false)
                .exact_size(COLLAPSED_W)
                .frame(DockState::frame().inner_margin(egui::Margin::symmetric(2, 6)))
                .show(ui, |ui| {
                    if ui.button("«").on_hover_text(self.tr("panel.tray.expand")).clicked() {
                        self.tray.collapsed = false;
                    }
                });
            return;
        }
        egui::Panel::right("arch_tray")
            .resizable(true)
            .default_size(300.0)
            .size_range(260.0..=480.0)
            .frame(DockState::frame())
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.tr("panel.tray.title")).strong().size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("»").on_hover_text(self.tr("panel.tray.collapse")).clicked() {
                            self.tray.collapsed = true;
                        }
                    });
                });
                self.tray_sections_ui(ui);
            });
    }

    fn tray_sections_ui(&mut self, ui: &mut Ui) {
        let open = self.tray_flags().iter().filter(|o| **o).count().max(1);
        let gap = ui.spacing().item_spacing.y;
        let left = ui.available_height() - N as f32 * (HEADER_H + gap) - open as f32 * gap;
        let share = left / open as f32;
        ScrollArea::vertical().id_salt("arch_tray_scroll").auto_shrink([false, false]).show(ui, |ui| {
            for s in TraySection::ALL {
                let head = self.tray_header_ui(ui, s);
                if !self.tray_section_open(s) {
                    continue;
                }
                let size = vec2(ui.available_width(), share.max(s.min_height()));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                // 剛打開的區整個捲進畫面
                if self.tray.reveal == Some(s) {
                    self.tray.reveal = None;
                    ui.scroll_to_rect(head.union(rect), None);
                }
                // 畫面外的區不畫內容，清單很長時才不拖慢
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let mut body = ui.new_child(UiBuilder::new().id_salt(("tray", s as u8)).max_rect(rect.shrink2(vec2(4.0, 2.0))));
                body.set_clip_rect(rect.intersect(ui.clip_rect()));
                self.tray_body_ui(&mut body, s);
            }
        });
    }

    /// 區標題列：整列可點，開合這一區。
    fn tray_header_ui(&mut self, ui: &mut Ui, s: TraySection) -> Rect {
        let open = self.tray_section_open(s);
        let label = self.tr(s.label_key()).to_owned();
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &label));
        let fill = if resp.hovered() { HOVER_FILL } else { LIGHT_CAD.panel_stroke.gamma_multiply(0.45) };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(4), fill);
        let c = pos2(rect.left() + 13.0, rect.center().y);
        let tri = if open {
            vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.5)]
        } else {
            vec![c + vec2(-2.5, -4.0), c + vec2(3.5, 0.0), c + vec2(-2.5, 4.0)]
        };
        p.add(egui::Shape::convex_polygon(tri, LIGHT_CAD.text, egui::Stroke::NONE));
        p.text(
            pos2(rect.left() + 26.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &label,
            egui::FontId::proportional(13.0),
            LIGHT_CAD.text,
        );
        if resp.clicked() {
            self.set_tray_section(s, !open);
        }
        rect
    }

    fn tray_body_ui(&mut self, ui: &mut Ui, s: TraySection) {
        match s {
            TraySection::Props => self.dock_props_ui(ui),
            TraySection::Material => {
                ScrollArea::vertical().id_salt("tray_material").auto_shrink([false, false]).show(ui, |ui| {
                    self.material_tray_ui(ui);
                });
            }
            TraySection::Tree => {
                self.tree_tabs_ui(ui);
                ui.separator();
                let ctx = ui.ctx().clone();
                ScrollArea::vertical().id_salt("tray_tree").auto_shrink([false, false]).show(ui, |ui| {
                    match self.schedule_ui.tab {
                        super::schedule_ui::TreeTab::Objects => self.object_tree_ui(ui),
                        super::schedule_ui::TreeTab::Schedule => self.schedule_tab_ui(ui, &ctx),
                    }
                });
            }
            TraySection::Components => self.components_panel_ui(ui),
            TraySection::Parts => self.tray_library_ui(ui, Self::parts_panel_ui),
            TraySection::Shared => self.tray_library_ui(ui, Self::shared_holes_window_ui),
            TraySection::Holes => self.tray_library_ui(ui, Self::holes_panel_ui),
            TraySection::Anim => self.anim_panel_ui(ui),
        }
    }

    /// 零件庫與孔庫：上面是定義清單，下面是用在哪些物體上
    /// （工業CAD模式分在右側面板與左側物件樹）。
    fn tray_library_ui(&mut self, ui: &mut Ui, panel: fn(&mut Self, &mut Ui, DefView)) {
        let rect = ui.max_rect();
        let split = rect.top() + rect.height() * 0.62;
        let (top, bottom) = (rect.with_max_y(split - 3.0), rect.with_min_y(split + 3.0));
        ui.painter().hline(rect.x_range(), split, egui::Stroke::new(1.0, LIGHT_CAD.panel_stroke));
        ui.scope_builder(UiBuilder::new().max_rect(top), |ui| {
            ui.set_clip_rect(top.intersect(ui.clip_rect()));
            panel(self, ui, DefView::Defs);
        });
        ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| {
            ScrollArea::vertical().id_salt("tray_uses").auto_shrink([false, false]).show(ui, |ui| {
                panel(self, ui, DefView::Uses);
            });
        });
    }
}

#[cfg(test)]
mod tests;
