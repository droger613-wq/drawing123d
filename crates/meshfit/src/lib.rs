//! 純 Rust 網格演算法：曲面分區、解析曲面擬合、減面、PN 曲面、剖面切割與擬合。
//!
//! 只依賴 `geom`、`nalgebra`、`fastrand`，不用 `Instant`、執行緒與檔案 IO，
//! 以便之後編成 WASM（`AGENTS.md` §2、§3）。
#[allow(dead_code)] // P5R-02、03 才會呼叫這裡的特徵值與解方程式
mod linalg;
mod primitive;
mod adjacency;
#[allow(dead_code)] // plane_refit 目前沒有呼叫者，平面分流（P5R-07）才會用到
mod fit;
mod decimate;
mod pick_plane;
mod pn;
mod refine;
mod section_cut;
mod section_fit;
mod section_sketch;
mod segment;
#[cfg(test)]
mod testmesh;

pub use decimate::{decimate, Decimated};
pub use pick_plane::{pick_plane, PickedPlane};
pub use pn::{pn_patches, PnPatch};
pub use primitive::Primitive;
pub use refine::{pack_primitive, PACKED_LEN};
pub use section_cut::{section_cut, SectionChain};
pub use section_fit::{fit_section, fit_section_spline, SectionFit, SectionFitError, DEFAULT_SECTION_TOLERANCE};
pub use section_sketch::{fit_chains, outer_chain, ChainsFit};
pub use segment::{segment, SegmentError, SegmentOptions, Segmentation, Surface};
