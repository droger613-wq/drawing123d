//! 內建的音效與音樂：照 `assets/sounds.json` 的配方算出波形，再混在一起。
//!
//! 匯出的 HTML 讀同一份配方，算法在 `tools/glb-viewer/src/synth.js`，兩邊要一起改；
//! `tests/expected.json` 確認結果相同。這裡不碰聲音裝置。

mod mixer;
mod synth;

pub use mixer::Mixer;
pub use synth::{RATE, music_names, render};
