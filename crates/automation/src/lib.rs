//! CLI 與 MCP 共用的程式介面。每個請求是一個方法，回傳 JSON；這裡不印任何東西。

pub mod analysis;
pub mod args;
pub mod batch;
pub mod catalog;
pub mod collision;
pub mod error;
pub mod export;
pub mod frames;
pub mod info;
pub mod lint;
pub mod matlib;
pub mod modeling;
pub mod mcp;
pub mod ops;
pub mod paths;
pub mod pathtrace;
pub mod physics;
pub mod project;
pub mod query;
pub mod query_anim;
pub mod raster;
pub mod run;
pub mod selector;
pub mod snapshot;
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

/// 幾何核心的實作型別，供 `run` 等模組使用。
pub type Kernel = OcctManifoldKernel;

pub struct Api {
    pub kernel: OcctManifoldKernel,
    pub paths: Paths,
}

impl Api {
    pub fn new(paths: Paths) -> Self {
        Self {
            kernel: OcctManifoldKernel::new(),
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
