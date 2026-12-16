//! 左右停靠面板（0.24.1，雙翼停靠・左右連動篩選）。
//!
//! 左側固定「物件樹」，右側五個分頁：屬性、零件庫、共用孔、螺紋孔、動畫（0.32.0）。右側切換分頁時，
//! 左側物件樹跟著篩選：屬性顯示完整場景；零件庫只列零件；共用孔與螺紋孔只列各自的孔，
//! 並以所屬宿主分組。零件庫、共用孔、螺紋孔的資料與指令仍各自獨立（見
//! `parts_library.rs`、`shared_holes.rs`、`holes.rs`），這裡只決定它們畫在哪裡。
//!
//! 開關沿用原本四個浮動視窗的旗標（`show_exploded`、`parts.open`、`shared.open`、
//! `holes.open`），動畫分頁用 `anim.open`：舊程式碼仍可把旗標設成 true 來「打開某個面板」，`dock_sync` 每幀把
//! 旗標的變化換算成目前分頁，再把旗標寫回「只有目前分頁為 true」。工具列「物件樹」
//! 分類的按鈕因此維持原本的切換行為：再按一次目前分頁就收起停靠面板。

use crate::App;
use crate::inspector::SketchQuickAction;
use crate::library_panel::DefView;
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use ui_kit::LIGHT_CAD;

/// 右側分頁。順序同畫面由左到右。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockTab {
    Props,
    Parts,
    Shared,
    Holes,
    Anim,
}

/// 分頁數。
const N: usize = 5;

impl DockTab {
    pub(crate) const ALL: [DockTab; N] = [DockTab::Props, DockTab::Parts, DockTab::Shared, DockTab::Holes, DockTab::Anim];

    fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    fn label_key(self) -> &'static str {
        match self {
            DockTab::Props => "panel.dock.tab_props",
            DockTab::Parts => "panel.dock.tab_parts",
            DockTab::Shared => "panel.dock.tab_shared",
            DockTab::Holes => "panel.dock.tab_holes",
            DockTab::Anim => "panel.dock.tab_anim",
        }
    }

    /// 左側物件樹的篩選徽章文字 key；屬性分頁是「全部」。
    fn filter_key(self) -> &'static str {
        match self {
            DockTab::Props | DockTab::Anim => "panel.dock.filter_all",
            DockTab::Parts => "panel.dock.filter_parts",
            DockTab::Shared => "panel.dock.filter_shared",
            DockTab::Holes => "panel.dock.filter_holes",
        }
    }

    /// 左側底部提示：說明目前只顯示哪一類（屬性分頁不需要）。
    fn footer_key(self) -> Option<&'static str> {
        match self {
            DockTab::Props | DockTab::Anim => None,
            DockTab::Parts => Some("panel.dock.footer_parts"),
            DockTab::Shared => Some("panel.dock.footer_shared"),
            DockTab::Holes => Some("panel.dock.footer_holes"),
        }
    }
}

/// 停靠面板狀態。
pub(crate) struct DockState {
    /// 兩側面板是否顯示（預設否）。
    pub(crate) visible: bool,
    pub(crate) tab: DockTab,
    /// 上一幀寫回旗標的值（屬性、零件庫、共用孔、螺紋孔、動畫），用來偵測旗標被誰改了。
    prev: [bool; N],
}

impl Default for DockState {
    fn default() -> Self {
        // 預設收起：只有按下工具列「物件樹」分類的功能，兩側面板才出現
        Self { visible: false, tab: DockTab::Props, prev: [false; N] }
    }
}

impl DockState {
    /// 旗標變化換算成顯示狀態：新變成 true 的旗標成為目前分頁並顯示面板；
    /// 目前分頁的旗標被關掉就收起面板。同一幀多個旗標變化時，變成 true 的優先。
    fn apply_flags(&mut self, cur: [bool; N]) {
        if let Some(i) = (0..N).find(|&i| cur[i] && !self.prev[i]) {
            self.tab = DockTab::ALL[i];
            self.visible = true;
        } else if self.visible && !cur[self.tab.index()] && self.prev[self.tab.index()] {
            self.visible = false;
        }
    }

    /// 寫回旗標的值：只有顯示中的目前分頁為 true。
    fn mirrored(&self) -> [bool; N] {
        let mut out = [false; N];
        if self.visible {
            out[self.tab.index()] = true;
        }
        out
    }
}

impl App {
    /// 每幀開頭呼叫：把旗標變化換算成停靠狀態，再把旗標寫回一致的值。
    /// 要在工具列繪製前呼叫，工具列按鈕的選取外觀才會跟上。
    pub(crate) fn dock_sync(&mut self) {
        let cur = [self.show_exploded, self.parts.open, self.shared.open, self.holes.open, self.anim.open];
        self.dock.apply_flags(cur);
        let m = self.dock.mirrored();
        self.show_exploded = m[0];
        self.parts.open = m[1];
        self.shared.open = m[2];
        self.holes.open = m[3];
        self.anim.open = m[4];
        self.dock.prev = m;
    }

    /// 點右側分頁：立即切換，不等下一幀。
    pub(crate) fn dock_select(&mut self, tab: DockTab) {
        self.dock.tab = tab;
        self.dock.visible = true;
        let m = self.dock.mirrored();
        self.show_exploded = m[0];
        self.parts.open = m[1];
        self.shared.open = m[2];
        self.holes.open = m[3];
        self.anim.open = m[4];
        self.dock.prev = m;
    }

    /// 收起停靠面板並把四個旗標一併清掉，工具列「物件樹」的按下外觀也跟著恢復。
    /// 切換到其他功能（放置形體、草圖、擠出等）時呼叫。
    pub(crate) fn dock_hide(&mut self) {
        if !self.dock.visible {
            return;
        }
        self.dock.visible = false;
        self.show_exploded = false;
        self.parts.open = false;
        self.shared.open = false;
        self.holes.open = false;
        self.anim.open = false;
        self.dock.prev = [false; N];
    }

    fn dock_frame() -> Frame {
        Frame::NONE
            .fill(Color32::from_rgb(246, 249, 252))
            .inner_margin(Margin::symmetric(10, 8))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
    }

    /// 左側物件樹與右側分頁面板。要在 `CentralPanel` 之前呼叫，視口才會讓出位置。
    pub(crate) fn dock_ui(&mut self, ui: &mut Ui) {
        if !self.dock.visible {
            return;
        }
        let tab = self.dock.tab;
        egui::Panel::left("dock_left")
            .resizable(true)
            .default_size(240.0)
            .size_range(180.0..=420.0)
            .frame(Self::dock_frame())
            .show(ui, |ui| self.dock_left_ui(ui, tab));
        egui::Panel::right("dock_right")
            .resizable(true)
            .default_size(300.0)
            .size_range(260.0..=480.0)
            .frame(Self::dock_frame())
            .show(ui, |ui| self.dock_right_ui(ui, tab));
    }

    fn dock_left_ui(&mut self, ui: &mut Ui, tab: DockTab) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tr("panel.dock.tree_title")).strong().size(15.0));
            let badge = self.tr(tab.filter_key()).to_owned();
            let (fg, bg) = if tab == DockTab::Props {
                (LIGHT_CAD.muted, LIGHT_CAD.panel_stroke)
            } else {
                (Color32::from_rgb(0xB4, 0x53, 0x09), Color32::from_rgb(0xFD, 0xF1, 0xE6))
            };
            egui::Frame::NONE
                .fill(bg)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(8, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new(badge).size(11.5).color(fg));
                });
        });
        ui.separator();
        // 爆炸圖入口永遠可見：沒有組裝或零件時滑桿位置顯示條件說明，不整區隱藏
        if tab == DockTab::Props {
            ui.label(RichText::new(self.tr("panel.assembly.explode")).strong());
            self.explode_controls_ui(ui);
            ui.separator();
        }
        let footer = tab.footer_key().map(|k| self.tr(k).to_owned());
        let reserve = if footer.is_some() { 44.0 } else { 0.0 };
        let body_h = (ui.available_height() - reserve).max(60.0);
        egui::ScrollArea::vertical()
            .id_salt("dock_left_scroll")
            .max_height(body_h)
            .auto_shrink([false, false])
            .show(ui, |ui| match tab {
                DockTab::Props | DockTab::Anim => {
                    let nodes = self.session.doc.nodes.clone();
                    if nodes.is_empty() {
                        ui.weak(self.tr("panel.tree.empty"));
                    }
                    for n in &nodes {
                        self.draw_tree_node(ui, n, n.id(), true);
                    }
                }
                DockTab::Parts => self.parts_panel_ui(ui, DefView::Uses),
                DockTab::Shared => self.shared_holes_window_ui(ui, DefView::Uses),
                DockTab::Holes => self.holes_panel_ui(ui, DefView::Uses),
            });
        if let Some(text) = footer {
            ui.separator();
            ui.label(RichText::new(text).size(11.0).color(LIGHT_CAD.muted));
        }
    }

    fn dock_right_ui(&mut self, ui: &mut Ui, tab: DockTab) {
        // 分頁列：標籤用自然寬度，不依可用寬度撐開，面板寬度才不會被內容越撐越寬
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for t in DockTab::ALL {
                let selected = t == tab;
                let text = RichText::new(self.tr(t.label_key()))
                    .size(12.5)
                    .strong()
                    .color(if selected { LIGHT_CAD.accent } else { LIGHT_CAD.muted });
                let resp = ui.add(egui::Button::selectable(selected, text).frame(false));
                if selected {
                    let r = resp.rect;
                    ui.painter().line_segment(
                        [r.left_bottom(), r.right_bottom()],
                        Stroke::new(2.0, LIGHT_CAD.accent),
                    );
                }
                if resp.clicked() {
                    picked = Some(t);
                }
            }
        });
        ui.separator();
        match tab {
            DockTab::Props => self.dock_props_ui(ui),
            DockTab::Parts => self.parts_panel_ui(ui, DefView::Defs),
            DockTab::Shared => self.shared_holes_window_ui(ui, DefView::Defs),
            DockTab::Holes => self.holes_panel_ui(ui, DefView::Defs),
            DockTab::Anim => self.anim_panel_ui(ui),
        }
        if let Some(t) = picked {
            self.dock_select(t);
        }
    }

    /// 屬性分頁：選取物件的名稱、尺寸、體積、顏色與材質（原「物件樹與屬性」視窗下半）。
    fn dock_props_ui(&mut self, ui: &mut Ui) {
        let sel_bbox = if self.session.selection.is_empty() { None } else { self.bbox_for_ids(Some(&self.session.selection)) };
        let sel_vol = self.selection_volume(&self.session.selection);
        self.inspector.sync_if_needed(&self.session.doc, &self.session.selection, sel_bbox, self.doc_rev);
        let mut cmd = None;
        let mut quick = SketchQuickAction::None;
        egui::ScrollArea::vertical().id_salt("dock_props_scroll").auto_shrink([false, false]).show(ui, |ui| {
            (cmd, quick) = self.inspector.ui(
                ui,
                &self.i18n,
                &self.session.doc,
                &self.session.selection,
                sel_bbox,
                sel_vol,
                &mut self.mat_picker.open,
                &self.sketch_regions,
            );
        });
        if let Some(cmd) = cmd {
            self.exec(cmd);
        }
        match quick {
            SketchQuickAction::EditSketch => {
                if let Some(sid) = self.session.selection.first().cloned() {
                    let now = ui.ctx().input(|i| i.time);
                    self.enter_sketch_by_id(&sid, now);
                }
            }
            SketchQuickAction::ExtrudeSketch => self.start_extrude_action(),
            SketchQuickAction::RevolveSketch => self.start_revolve_action(),
            SketchQuickAction::FaceToSketch => self.face_to_sketch(),
            SketchQuickAction::None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_is_hidden_until_an_object_tree_function_is_used() {
        let mut d = DockState::default();
        assert!(!d.visible);
        d.apply_flags([false; N]);
        assert!(!d.visible);
        assert_eq!(d.mirrored(), [false; N]);
        d.apply_flags([true, false, false, false, false]);
        assert!(d.visible);
    }

    #[test]
    fn starting_another_tool_closes_the_dock_but_tree_entries_keep_it() {
        use crate::chrome::Act;
        assert!(Act::ThreadHoles.keeps_dock());
        assert!(Act::ObjectTree.keeps_dock());
        assert!(Act::Undo.keeps_dock());
        assert!(!Act::Align.keeps_dock());
        assert!(!Act::Extrude.keeps_dock());
        assert!(!Act::Text.keeps_dock());
    }

    #[test]
    fn rising_flag_selects_tab_and_shows_panel() {
        let mut d = DockState { visible: false, tab: DockTab::Props, prev: [false; N] };
        d.apply_flags([false, false, true, false, false]);
        assert!(d.visible);
        assert_eq!(d.tab, DockTab::Shared);
        assert_eq!(d.mirrored(), [false, false, true, false, false]);
    }

    #[test]
    fn closing_the_active_tab_hides_the_panel() {
        let mut d = DockState { visible: true, tab: DockTab::Parts, prev: [false, true, false, false, false] };
        d.apply_flags([false, false, false, false, false]);
        assert!(!d.visible);
        assert_eq!(d.mirrored(), [false; N]);
    }

    #[test]
    fn switching_tab_while_old_flag_is_still_set_follows_the_new_one() {
        let mut d = DockState { visible: true, tab: DockTab::Parts, prev: [false, true, false, false, false] };
        // 螺紋孔旗標被打開，零件庫旗標還沒被寫回
        d.apply_flags([false, true, false, true, false]);
        assert_eq!(d.tab, DockTab::Holes);
        assert!(d.visible);
        assert_eq!(d.mirrored(), [false, false, false, true, false]);
    }

    #[test]
    fn unrelated_flag_falling_does_not_hide() {
        let mut d = DockState { visible: true, tab: DockTab::Props, prev: [true, false, false, false, false] };
        d.apply_flags([true, false, false, false, false]);
        assert!(d.visible);
        assert_eq!(d.tab, DockTab::Props);
    }

    #[test]
    fn animation_flag_opens_the_animation_tab() {
        let mut d = DockState::default();
        d.apply_flags([false, false, false, false, true]);
        assert!(d.visible);
        assert_eq!(d.tab, DockTab::Anim);
        assert_eq!(d.mirrored(), [false, false, false, false, true]);
        assert!(crate::chrome::Act::Animation.keeps_dock());
    }
}
