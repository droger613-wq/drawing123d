//! 互動「節點」的純資料與計算：物件繞自己的節點，依六個自由度平移或旋轉。
//!
//! 文件層（`doc`）提供場景階層（[`crate::anim::AnimScene`]），這裡負責
//! 節點資料、由目前值算出各物件姿態，以及由滑鼠射線反推自由度的值。
//! 結果只取決於輸入，不記住先前拖到哪裡。
//!
//! 單位：平移 mm、旋轉度（可超過 360°）。旋轉依節點的 X、Y、Z 軸順序。

mod drag;
mod export;
mod model;
mod pose;
#[cfg(test)]
mod tests;

pub use drag::{Grab, Ray, drag_to};
pub use export::viewer_setup;
pub use model::{AXES, Dof, InteractNode, InteractSetup, Preset, Values, is_rotation};
pub use pose::{draggable_node, evaluate, joint, joint_axis, node_base, node_frame, place};
