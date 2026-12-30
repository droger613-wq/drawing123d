//! 互動「節點」的純資料與計算：物件繞自己的節點，依六個自由度平移或旋轉，
//! 或沿著一條線、一片面移動（`track`）。
//!
//! 文件層（`doc`）提供場景階層（[`crate::anim::AnimScene`]），這裡負責
//! 節點資料、由目前值算出各物件姿態，以及由滑鼠射線反推自由度的值。
//! 結果只取決於輸入，不記住先前拖到哪裡。
//!
//! 單位：平移 mm、旋轉度（可超過 360°）。旋轉依節點的 X、Y、Z 軸順序。

mod camera;
mod camera_path;
mod camera_rig;
mod drag;
mod export;
mod follow;
mod model;
mod places;
mod play_data;
mod pose;
mod surface;
#[cfg(test)]
mod tests;
mod track;
mod track_drag;
mod track_setup;
#[cfg(test)]
mod track_tests;

pub use camera::{CameraMove, CameraPose, CameraSetup, CameraShot, FOV_RANGE, shown_fov, square_fov};
pub use camera_path::{CameraAbout, CameraAt, CameraPath};
pub use camera_rig::{RigPush, RigView, half_turn, rig_aim, rig_angles, rig_step};
pub use drag::{Grab, Ray, drag_to};
pub use export::{object_id, viewer_setup};
pub use follow::{Follow, FollowSide, step_back, stick_on_ground};
pub use model::{AXES, Dof, InteractNode, InteractSetup, Preset, Values, is_rotation};
pub use places::{Entry, Places, Zone, arrive};
pub use play_data::{PlayData, PlayObject, clip_pose};
pub use pose::{
    Locals, Shifts, draggable_node, evaluate, evaluate_shifted, evaluate_with, joint, joint_axis, node_base, node_base_with, node_frame, place,
};
pub use track::{Track, TrackGeometry};
pub use track_setup::{Round, TrackShape, chain_through, set_track};
