//! 吸附狀態：設定本身，以及格距／角度輸入欄的暫存字串。

use viewport::snap::SnapConfig;

pub(crate) struct SnapState {
    pub(crate) cfg: SnapConfig,
    pub(crate) grid_buf: String,
    pub(crate) angle_buf: String,
}

impl Default for SnapState {
    fn default() -> Self {
        let cfg = SnapConfig::default();
        Self {
            grid_buf: format!("{}", cfg.grid_step_mm),
            angle_buf: format!("{}", cfg.angle_step_deg),
            cfg,
        }
    }
}
