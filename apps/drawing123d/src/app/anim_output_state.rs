//! 動畫輸出的狀態：GLB／HTML 匯出對話框、PNG 連續圖的設定對話框與進行中工作。

use crate::{anim_export_ui, anim_frames};

#[derive(Default)]
pub(crate) struct AnimOutputState {
    /// 動畫 GLB／HTML 匯出對話框（選段落、播放器語言）。
    pub(crate) anim_export_dialog: Option<anim_export_ui::AnimExportDialog>,
    /// PNG 連續圖輸出的設定對話框與進行中的工作（0.32.0）。
    pub(crate) frames_dialog: Option<anim_frames::FramesDialog>,
    pub(crate) frames_job: Option<anim_frames::FramesJob>,
    /// 正在備物理資料的 HTML 匯出。
    pub(crate) pending_exports: Vec<super::physics_export::PendingExport>,
}
