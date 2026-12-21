//! 左右停靠面板（0.24.1，雙翼停靠・左右連動篩選）。
//!
//! 左側固定「物件樹」，右側五個分頁：屬性、零件庫、共用孔、螺紋孔、動畫（0.32.0）。右側切換分頁時，
//! 左側物件樹跟著篩選：屬性顯示完整場景；零件庫只列零件；共用孔與螺紋孔只列各自的孔，
//! 並以所屬宿主分組。零件庫、共用孔、螺紋孔的資料與指令仍各自獨立（見
//! `parts_library.rs`、`shared_holes.rs`、`holes.rs`），這裡只決定它們畫在哪裡。
//!
//! 開關沿用原本四個浮動視窗的旗標（`show_exploded`、`parts.open`、`shared.open`、
//! `holes.open`），動畫分頁用 `anim.open`：舊程式碼仍可把旗標設成 true 來「打開某個面板」，
//! adapter（`app/dock_ui.rs`）每幀把旗標讀進來、呼叫這裡的純狀態邏輯換算目前分頁，
//! 再把回傳的旗標寫回「只有目前分頁為 true」。工具列「物件樹」
//! 分類的按鈕因此維持原本的切換行為：再按一次目前分頁就收起停靠面板。
//! 本檔只剩分頁型別與旗標換算邏輯，不碰 App 其他欄位；左右面板的
//! 組裝繪製在 adapter，因為它要呼叫各領域面板的入口。

use eframe::egui::{Color32, Frame, Margin, Stroke};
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

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            DockTab::Props => "panel.dock.tab_props",
            DockTab::Parts => "panel.dock.tab_parts",
            DockTab::Shared => "panel.dock.tab_shared",
            DockTab::Holes => "panel.dock.tab_holes",
            DockTab::Anim => "panel.dock.tab_anim",
        }
    }

    /// 左側物件樹的篩選徽章文字 key；屬性分頁是「全部」。
    pub(crate) fn filter_key(self) -> &'static str {
        match self {
            DockTab::Props | DockTab::Anim => "panel.dock.filter_all",
            DockTab::Parts => "panel.dock.filter_parts",
            DockTab::Shared => "panel.dock.filter_shared",
            DockTab::Holes => "panel.dock.filter_holes",
        }
    }

    /// 左側底部提示：說明目前只顯示哪一類（屬性分頁不需要）。
    pub(crate) fn footer_key(self) -> Option<&'static str> {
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

// 旗標換算刻意做成純邏輯：五個面板的開關旗標仍是各領域自己的狀態
// （工具列按鈕、舊程式碼都靠設旗標打開面板），dock 只負責把「哪個
// 旗標剛變成 true」換算成目前分頁，避免五處狀態互相打架。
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
    /// 每幀同步：旗標變化換算成停靠狀態，回傳要寫回的旗標。
    /// adapter 要在工具列繪製前呼叫，工具列按鈕的選取外觀才會跟上。
    pub(crate) fn sync(&mut self, cur: [bool; N]) -> [bool; N] {
        self.apply_flags(cur);
        let m = self.mirrored();
        self.prev = m;
        m
    }

    /// 點右側分頁：立即切換，不等下一幀。回傳要寫回的旗標。
    pub(crate) fn select(&mut self, tab: DockTab) -> [bool; N] {
        self.tab = tab;
        self.visible = true;
        let m = self.mirrored();
        self.prev = m;
        m
    }

    /// 收起停靠面板，回傳要寫回的旗標（全清）；本來就收起時回 `None`，
    /// adapter 不寫旗標，維持原行為。切換到其他功能
    /// （放置形體、草圖、擠出等）時呼叫。
    pub(crate) fn hide(&mut self) -> Option<[bool; N]> {
        if !self.visible {
            return None;
        }
        self.visible = false;
        self.prev = [false; N];
        Some([false; N])
    }

    pub(crate) fn frame() -> Frame {
        Frame::NONE
            .fill(Color32::from_rgb(246, 249, 252))
            .inner_margin(Margin::symmetric(10, 8))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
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
