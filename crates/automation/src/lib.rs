//! CLI 與 MCP 共用的程式介面。每個請求是一個方法，回傳 JSON；這裡不印任何東西。

pub mod analysis;
pub mod args;
pub mod batch;
pub mod catalog;
pub mod denoise;
mod deviation;
pub mod collision;
pub mod error;
#[cfg(test)]
mod examples_tests;
pub mod export;
pub mod export_scenes;
pub mod frames;
pub mod info;
mod bvh;
mod light_path;
pub mod lint;
pub mod matlib;
pub mod modeling;
pub mod mcp;
pub mod ops;
pub mod paths;
pub mod pathtrace;
pub mod pathtrace_prep;
pub mod physics;
pub mod project;
pub mod query;
pub mod query_anim;
pub mod raster;
pub mod render_engine;
pub mod run;
pub mod schedule;
pub mod sheet;
pub mod selector;
pub mod smooth;
pub mod snapshot;
mod sunlight;
pub mod topology;
pub mod views;

pub use args::*;
pub use batch::{BatchOptions, OpPolicy, PANEL_FORBIDDEN_OPS, run_batch};
pub use catalog::{compact_catalog, estimate_tokens};
pub use error::{ApiError, ApiResult, Code, envelope};
pub use geom::material_preview::PreviewShape;
pub use matlib::{MaterialAction, MaterialArgs};
pub use paths::Paths;

use drawing123d_engine::direct::OcctManifoldKernel;

/// 幾何核心的實作型別：本 crate 只在這裡指定具體型別，換核心只改這行。
pub type Kernel = OcctManifoldKernel;

pub struct Api {
    pub kernel: Kernel,
    pub paths: Paths,
}

impl Api {
    pub fn new(paths: Paths) -> Self {
        Self {
            kernel: Kernel::new(),
            paths,
        }
    }
}

/// 測試用的暫存資料夾：同名測試重跑前先清空。
#[cfg(test)]
pub(crate) fn test_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("d123-auto-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建立測試資料夾失敗");
    dir
}
