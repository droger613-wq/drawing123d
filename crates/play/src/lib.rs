//! 執行互動：每一幀推進積木，算出物件的姿態、樣子與鏡頭。
//!
//! 不碰畫面、輸入與聲音裝置。桌面的試玩用 [`camera`]、[`spawn`]、[`physics`] 這些零件；
//! 匯出的 Bevy 專案附上整份原始碼，用 [`Player`] 執行。

pub mod camera;
pub mod copies;
pub mod names;
pub mod physics;
pub mod physics_data;
mod player;
pub mod spawn;
pub mod zones;

pub use player::{Pad, Player};
