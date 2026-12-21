//! 網格智慧特徵辨識（移植自 V16 `core/meshRecognize.ts` 與 `geom/meshPlan.ts`，純數學、不依賴幾何核心）。
//! 依序嘗試：旋轉體 → 螺旋扣件 → 單軸擠出輪廓；偵測成功只代表可以「試著重建」，
//! 重建結果還要通過 [`validate_reconstruction`] 守門員才採用。

mod candidates;
mod extrude;
mod frame;
mod gate;
mod helical;
mod math;
mod mesh;
mod pca;
mod plan;
mod profile;
mod revolve;

pub use candidates::curved_candidates;
pub use extrude::{detect_extrude, ExtrudeSpec};
pub use frame::Frame;
pub use gate::{max_vertex_distance, validate_reconstruction, Accepted};
pub use helical::{detect_helical, DriveKind, HeadKind, HelicalSpec};
pub use plan::{plan_rebuild, RebuildKind, RebuildPlan};
pub use profile::{fit_closed_loop, slice_mesh_at_z, FittedLoop, ProfileSeg};
pub use revolve::{detect_revolve, RevolveSpec, SlotSpec};

pub(crate) use math::{basis_from_z, cross3, dot3, len3, median, norm3, percentile, range, sub3};
pub(crate) use mesh::{normal_clusters, Tri};
pub(crate) use pca::{principal_2d, vertex_pca_axes};

#[cfg(test)]
mod tests;
