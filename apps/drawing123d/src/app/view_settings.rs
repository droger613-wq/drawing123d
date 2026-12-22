//! 顯示設定：顯示模式、格線與渲染預覽參數。從 `App` 拆出的第一組狀態，
//! 連續圖與匯出只需借走這一份，不必逐欄傳遞。

use viewport::{DisplayMode, RenderBackground, RenderEnvironment};

#[derive(Clone, Copy)]
pub(crate) struct ViewSettings {
    pub(crate) display_mode: DisplayMode,
    pub(crate) show_grid: bool,
    /// 渲染預覽曝光（0.3，D-R10 設定滑桿，持久化）。
    pub(crate) render_exposure: f32,
    /// 渲染預覽環境（0.3 階段 B，持久化）。
    pub(crate) render_env: RenderEnvironment,
    /// 渲染預覽背景（環境／全白，持久化）。
    pub(crate) render_bg: RenderBackground,
    /// SSAO 開關（0.3 階段 B，持久化；WASM 預設關保效能）。
    pub(crate) render_ssao: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            display_mode: DisplayMode::ShadedEdges,
            show_grid: true,
            render_exposure: 1.0,
            render_env: RenderEnvironment::Studio,
            render_bg: RenderBackground::Environment,
            render_ssao: !cfg!(target_arch = "wasm32"),
        }
    }
}
