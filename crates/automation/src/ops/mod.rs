//! 操作的 JSON 形式與共用的檢查。每個操作最後都經 `Session`，先驗算幾何核心再提交。
//!
//! 本模組只放子模組宣告與 re-export：`Op` 列舉在 `op`、欄位規格型別在
//! `spec`、共用檢查在 `check`；公開路徑（`ops::Op`、`ops::require_top` 等）
//! 與拆分前相同，子模組與外部呼叫端不需改 import。

pub mod anim;
pub mod assembly;
pub mod build;
mod stairs_roof;
pub mod camera;
pub mod check;
pub mod combine;
pub mod create;
pub mod extra;
pub mod face_paint;
pub mod face_sketch;
pub mod feature;
pub mod freeform;
pub mod figure;
pub mod guide;
pub mod guide_act;
pub mod guide_sound;
pub mod holes;
pub mod import;
pub mod interact;
pub mod logic;
pub mod manage;
pub mod modeling;
#[cfg(test)]
mod new_ops_tests;
#[cfg(test)]
mod section_tests;
pub mod op;
pub mod places;
pub mod props;
pub mod storeys;
pub mod tags;
pub mod scenes;
pub mod sections;
pub mod sheets;
pub mod section;
pub mod shared_holes;
pub mod sketch;
pub mod spec;

pub use check::{
    check_keys, check_name, check_param_keys, is_hex_color, not_found_pub, require_any,
    require_assembly, require_hole, require_hole_target, require_instance_target, require_node,
    require_part, require_spec, require_top, run_checked, solid_mesh_world,
};
pub use op::Op;
pub use spec::{
    to_entities, AxisName, AxisSpec, Dir, EntitySpec, FaceKind, Factor, Mode, RevolveAxis,
    SketchFactor,
};
