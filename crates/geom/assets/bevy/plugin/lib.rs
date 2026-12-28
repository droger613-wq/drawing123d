//! 由 Drawing123D 產生：模型、動畫、鏡頭，以及節點與積木。
//!
//! 重新匯出時整個 `drawing123d` 資料夾會換掉，自己的程式請寫在外面的 `src`。

mod camera;
mod clips;
mod parts;
#[cfg(feature = "play")]
mod play;
mod setup;

pub use camera::ModelCamera;
pub use clips::{Clip, Clips};
pub use parts::{Model, ModelReady, Part};

use bevy::asset::embedded_asset;
use bevy::prelude::*;

/// 把模型放進遊戲。不想用附的鏡頭或燈光時關掉，再放自己的：
///
/// ```ignore
/// app.add_plugins(Drawing123dPlugin { camera: false, ..default() });
/// ```
pub struct Drawing123dPlugin {
    /// 開場鏡頭，拖動旋轉、滾輪或兩指縮放。
    pub camera: bool,
    pub light: bool,
    /// 一開始就播放第一段動畫；有積木時由積木決定。
    pub autoplay: bool,
    /// 執行節點與積木。
    pub play: bool,
}

impl Default for Drawing123dPlugin {
    fn default() -> Self {
        Self { camera: true, light: true, autoplay: true, play: true }
    }
}

impl Plugin for Drawing123dPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "scene.glb");
        let setup = setup::Setup::read();
        parts::add(app);
        #[cfg(feature = "play")]
        let led = self.play && play::add(app);
        #[cfg(not(feature = "play"))]
        let led = false;
        clips::add(app, setup.clips, self.autoplay && !led);
        camera::add(app, setup.camera, self.camera, self.light);
    }
}
