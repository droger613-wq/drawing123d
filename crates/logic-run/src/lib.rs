//! 執行互動積木產生的 JavaScript。
//!
//! 行為都在 `assets/runtime.js`，匯出的 HTML 也用同一份；這裡只負責把每一幀的
//! 輸入交給 JavaScript 引擎，再把結果讀回來。桌面用 Boa，網頁版用瀏覽器自己的引擎。

mod runner;

#[cfg(not(target_arch = "wasm32"))]
#[path = "engine_boa.rs"]
mod engine;
#[cfg(target_arch = "wasm32")]
#[path = "engine_web.rs"]
mod engine;

pub use runner::{Ask, CameraOrder, ClipPose, Event, Fault, GoScene, Input, Output, Physics, Runner, Sensed, Sound, Spawn, Stick};
