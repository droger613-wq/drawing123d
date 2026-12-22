//! 動作錄製與播放的純資料與計算（0.40.0，規劃 M1a–M3）。
//!
//! 這一層只放資料型別、時間計算、姿態求值、路徑串接與取樣、反向等
//! 純函式；文件層（`doc`）負責解析階層、草圖與實例，提供 [`AnimScene`]。
//! 預覽、時間軸拖曳、GLB 取樣與 PNG 逐格輸出全部共用 [`eval::evaluate`]，
//! 結果只取決於段落、場景資料與時間 `t`，和先前播放過哪些影格無關。
//!
//! 單位：長度 mm、時間秒、角度存度數（可超過 360°，保留圈數與方向）。

pub mod bake;
pub mod edit;
pub mod eval;
pub mod frames;
pub mod math;
pub mod path;
pub mod record;
pub mod sim_basis;
pub mod timing;
pub mod touch;
pub mod validate;

// 型別定義拆到 model/clip/scene 三個私有模組，公開路徑由下方
// re-export 維持 `geom::anim::*` 不變；子模組（eval/record/…）
// 照舊以 `super::{...}` 取型別。
mod clip;
mod model;
mod scene;

pub use clip::{AnimClip, LoopMode, PlaySettings, StartPose};
pub use model::{
    ActionKind, AnimAction, AnimTarget, Easing, Motion, PathMotion, PathOrient, PathSeg,
    RefFrame, SampledKey, SampledTrack, StartRule, TargetMotion, TouchStop, default_chord_tol,
    default_join_tol,
};
pub use scene::{AnimDiag, AnimScene, DiagCode, SceneNodeInfo, SketchSource};
