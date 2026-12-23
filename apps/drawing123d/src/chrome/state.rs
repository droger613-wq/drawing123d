//! 外框暫態狀態（ChromeState）與浮動框共用小件。
//!
//! 為什麼獨立成檔：選單/截圖/flyout 狀態被 toolbar、menus、actions、
//! screenshot 四邊共用，放 mod.rs 會讓宣告檔兼業務型別；欄位只放寬到
//! pub(super)，chrome 外只能經方法與 pub 欄位碰。

use super::menus::Menu;
use super::screenshot::{Shot, ShotDialog, StillJob};
use egui::{Color32, Context, CornerRadius, Frame, Margin, Pos2, Rect, Stroke, Ui, pos2, vec2};
use ui_kit::icons::Icons;
use viewport_egui::{CaptureRequest, CaptureSink, NavMode};

#[derive(Default)]
// 外框暫態集中一處（選單開合、截圖請求、圖示快取），
// 不進文件、不進 Undo，關掉重開不保留。
pub struct ChromeState {
    icons: Option<Icons>,
    /// 目前展開的分類與它的按鈕矩形。
    pub(super) flyout: Option<(&'static str, Rect)>,
    pub(super) flyout_rect: Option<Rect>,
    pub(super) flyout_close_at: Option<f64>,
    /// 以點按釘住的子選單：釘住時不因 hover 移出而收起（觸控點一下停住）。
    pub(super) flyout_pinned: bool,
    /// 點按收起後，在指標離開該分類按鈕前不再因 hover 重新展開。
    pub(super) flyout_hover_blocked: Option<(&'static str, Rect)>,
    pub(super) menu: Option<(Menu, Pos2, bool)>,
    pub nav: Option<NavMode>,
    pub(crate) help_open: bool,
    /// 建築CAD模式的「全部工具」面板。
    pub(super) all_tools_open: bool,
    /// 上一幀 3D 畫面的範圍；選單列畫在它之前，截圖預設尺寸要用。
    pub(crate) last_stage: Option<Rect>,
    /// 介面模式選單的位置：第一次啟動的提示貼在它下面。
    pub(crate) profile_menu_rect: Option<Rect>,
    pub(super) shot: Shot,
    pub(super) shot_dialog: Option<ShotDialog>,
    /// 待下一幀視口 callback 消費的離屏擷取請求。
    pub(super) shot_request: Option<CaptureRequest>,
    pub(super) shot_sink: Option<CaptureSink>,
    pub(super) shot_wait_frames: u32,
    pub(super) still_job: Option<StillJob>,
}

impl ChromeState {
    pub(crate) fn icons(&mut self, ctx: &Context) -> Icons {
        self.icons.get_or_insert_with(|| Icons::load(ctx)).clone()
    }

    /// 切換介面模式時收起所有彈出的選單。
    pub(crate) fn close_popups(&mut self) {
        self.flyout = None;
        self.flyout_pinned = false;
        self.menu = None;
        self.all_tools_open = false;
    }

    pub fn capturing(&self) -> bool {
        self.shot != Shot::Idle
    }

    /// 取走待擷取請求（視口參數組裝時呼叫，消費一次）。
    pub(crate) fn shot_dialog_open(&self) -> bool {
        self.shot_dialog.is_some()
    }

    pub(crate) fn take_shot_request(&mut self) -> Option<CaptureRequest> {
        self.shot_request.take()
    }

    /// 連續圖輸出：送出一格的擷取請求，下一次組視口參數時取走。
    pub(crate) fn request_capture(&mut self, req: CaptureRequest) {
        self.shot_request = Some(req);
    }
}

pub(crate) fn floating_frame() -> Frame {
    Frame::NONE
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, Color32::from_rgb(159, 176, 195)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(4))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(45),
        })
}

pub(crate) fn group_separator(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, height), egui::Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
        Stroke::new(1.0, Color32::from_rgb(200, 209, 220)),
    );
}
