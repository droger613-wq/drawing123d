//! 擬真算繪引擎選擇：auto（有 GPU 用 GPU，沒有或失敗退回 CPU）、gpu、cpu。
//!
//! automation 不能依賴 wgpu，所以 GPU 版由上層（桌面主程式、CLI）在啟動時
//! 用 [`install_gpu_tracer`] 掛進來；沒掛（例如網頁版）時 auto 直接走 CPU。

use crate::denoise::denoise;
use crate::pathtrace::{render_layers, render_pathtraced, worker_count};
use crate::pathtrace_prep::{TracePrep, prepare, tonemap_sum};
use crate::raster::Scene;
use crate::{ApiError, Code};
use std::sync::OnceLock;

/// 擬真算繪要用哪個引擎。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealEngine {
    /// 有可用的硬體 GPU 就用 GPU，否則或失敗時用 CPU。
    Auto,
    /// 只用 GPU；不可用時回錯誤（允許軟體模擬的 GPU，測試用）。
    Gpu,
    /// 只用 CPU（多執行緒）。
    Cpu,
}

/// CLI／MCP 的 `engine` 參數。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineChoice {
    /// 光柵（非擬真）。
    Raster,
    /// 路徑追蹤擬真算繪。
    Real(RealEngine),
}

/// 擬真算繪的品質。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    /// 每像素取樣數（1..=256）。
    pub spp: u32,
    /// 算完後降噪（[`crate::denoise`]）。
    pub denoise: bool,
}

impl Quality {
    /// 省略時取樣 16 次、有降噪。
    pub fn new(spp: Option<u32>, denoise: Option<bool>) -> Self {
        Self { spp: spp.unwrap_or(16).clamp(1, 256), denoise: denoise.unwrap_or(true) }
    }
}

/// 可用的 engine 名稱（錯誤提示用）。
pub const ENGINE_NAMES: &str = "raster、auto、gpu、cpu";

pub fn parse_engine(name: &str) -> Option<EngineChoice> {
    Some(match name {
        "raster" => EngineChoice::Raster,
        "auto" => EngineChoice::Real(RealEngine::Auto),
        "gpu" => EngineChoice::Real(RealEngine::Gpu),
        "cpu" => EngineChoice::Real(RealEngine::Cpu),
        _ => return None,
    })
}

/// GPU 路徑追蹤後端（由 pathtrace-gpu crate 實作）。
pub trait GpuTracer: Send + Sync {
    /// 算一張圖，回傳 RGBA8。`allow_software` 為 false 時，只有軟體模擬的
    /// 介面卡（llvmpipe、WARP 等）要回錯誤，讓 auto 改用 CPU。
    fn render(&self, prep: &TracePrep, quality: Quality, allow_software: bool) -> Result<Vec<u8>, String>;
    /// 已選到的介面卡名稱（初始化前或失敗為 None）。
    fn adapter_name(&self) -> Option<String>;
}

static GPU: OnceLock<Box<dyn GpuTracer>> = OnceLock::new();

/// 掛上 GPU 後端；已掛過回 false。
pub fn install_gpu_tracer(t: Box<dyn GpuTracer>) -> bool {
    GPU.set(t).is_ok()
}

pub fn gpu_installed() -> bool {
    GPU.get().is_some()
}

/// 一次擬真算繪的結果。
pub struct Rendered {
    pub rgba: Vec<u8>,
    /// 實際用的引擎：`"gpu"` 或 `"cpu"`。
    pub used: &'static str,
    /// auto 退回 CPU 的原因（沒退回為 None）。
    pub fallback: Option<String>,
}

/// 依引擎算一張擬真圖。只有 `Gpu` 在 GPU 不可用或失敗時回錯誤。
#[allow(clippy::too_many_arguments)]
pub fn render_realistic(
    scene: &Scene,
    dir: [f64; 3],
    up: [f64; 3],
    width: u32,
    height: u32,
    fit: Option<[[f64; 2]; 2]>,
    quality: Quality,
    engine: RealEngine,
) -> Result<Rendered, String> {
    let Quality { spp, denoise: clean } = Quality::new(Some(quality.spp), Some(quality.denoise));
    let cpu = || {
        if !clean || scene.triangles.is_empty() {
            return render_pathtraced(scene, dir, up, width, height, fit, spp);
        }
        let threads = worker_count(height as usize);
        let layers = render_layers(scene, dir, up, width, height, fit, spp, threads);
        tonemap_sum(&denoise(layers, threads), spp)
    };
    if engine == RealEngine::Cpu {
        return Ok(Rendered { rgba: cpu(), used: "cpu", fallback: None });
    }
    let gpu_try = || -> Result<Vec<u8>, String> {
        let gpu = GPU.get().ok_or_else(|| "這個版本沒有 GPU 擬真算繪".to_owned())?;
        match prepare(scene, dir, up, width, height, fit) {
            Some(prep) => gpu.render(&prep, Quality { spp, denoise: clean }, engine == RealEngine::Gpu),
            None => Ok(vec![255u8; width as usize * height as usize * 4]),
        }
    };
    match (gpu_try(), engine) {
        (Ok(rgba), _) => Ok(Rendered { rgba, used: "gpu", fallback: None }),
        (Err(e), RealEngine::Gpu) => Err(e),
        (Err(e), _) => Ok(Rendered { rgba: cpu(), used: "cpu", fallback: Some(e) }),
    }
}

/// API 層：解析 `engine` 參數（省略用 `default`），不認得回 Usage 錯誤。
pub(crate) fn engine_arg<'a>(name: Option<&'a str>, default: &'a str) -> Result<(&'a str, EngineChoice), ApiError> {
    let name = name.unwrap_or(default);
    let choice = parse_engine(name).ok_or_else(|| {
        ApiError::new(Code::Usage, format!("不認得的算繪引擎「{name}」"))
            .with_hint(format!("可用 {ENGINE_NAMES}（auto＝有 GPU 用 GPU，否則 CPU）"))
    })?;
    Ok((name, choice))
}

/// API 層：[`render_realistic`] 的錯誤轉成 ApiError（只有指定 gpu 會失敗）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_real_api(
    scene: &Scene,
    dir: [f64; 3],
    up: [f64; 3],
    width: u32,
    height: u32,
    fit: Option<[[f64; 2]; 2]>,
    quality: Quality,
    engine: RealEngine,
) -> Result<Rendered, ApiError> {
    render_realistic(scene, dir, up, width, height, fit, quality, engine).map_err(|e| {
        ApiError::new(Code::Usage, format!("GPU 擬真算繪不可用：{e}")).with_hint("改用 auto 或 cpu")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 引擎名稱() {
        assert_eq!(parse_engine("raster"), Some(EngineChoice::Raster));
        assert_eq!(parse_engine("auto"), Some(EngineChoice::Real(RealEngine::Auto)));
        assert_eq!(parse_engine("gpu"), Some(EngineChoice::Real(RealEngine::Gpu)));
        assert_eq!(parse_engine("cpu"), Some(EngineChoice::Real(RealEngine::Cpu)));
        assert_eq!(parse_engine("vulkan"), None);
    }

    #[test]
    fn 沒有_gpu_後端時_auto_退回_cpu_而_gpu_報錯() {
        // automation 自己的測試不會掛 GPU 後端
        let scene = Scene {
            triangles: vec![([[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]], [200, 50, 50], Default::default())],
            lines: vec![],
            render: true,
        };
        let r = render_realistic(&scene, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 32, 32, None, Quality::new(Some(2), None), RealEngine::Auto).unwrap();
        assert_eq!(r.used, "cpu");
        assert!(r.fallback.is_some());
        assert_eq!(r.rgba.len(), 32 * 32 * 4);
        assert!(render_realistic(&scene, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 32, 32, None, Quality::new(Some(2), None), RealEngine::Gpu).is_err());
    }
}
