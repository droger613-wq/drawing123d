//! SketchUp `.skp` 匯入（0.40 規劃）：用 OpenSKP（MIT、純 Rust、零依賴，
//! 桌面與 wasm32 共用）在記憶體把 .skp 轉成 GLB，再交給既有的
//! `glb::parse_glb`，所以材質、貼圖、UV 與物件名稱走同一條路。
//!
//! - `convert`：入口 `parse_skp`、大小上限、兩種轉法（保留群組／元件、
//!   或超量時依材質合併）。
//! - `count`：轉換前用記憶化走訪算展開後的擺放數與面數，擋巢狀炸彈。
//! - `prep`：略過隱藏擺放／隱藏標記，拿掉 SketchUp 雙面的背面複本。
//! - `tags`：群組／元件的標記跟著物件進來；關著的標記照樣匯入，維持關著。
//! - `codec`：給 OpenSKP 烘「上色 JPEG 貼圖」用的 image crate 編解碼。

mod codec;
mod convert;
mod count;
mod prep;
mod tags;
#[cfg(test)]
mod tests;

pub use convert::{SkpLimits, parse_skp, parse_skp_with};
