//! 由 Drawing123D 產生：模型、動畫、鏡頭，以及節點與積木。
//!
//! 重新匯出時整個 `drawing123d` 資料夾會換掉，自己的程式請寫在外面的 `src`。
#![cfg_attr(not(feature = "play"), allow(dead_code))]

mod camera;
mod clips;
mod parts;
#[cfg(feature = "play")]
mod play;
mod scenes;
mod setup;

pub use camera::ModelCamera;
pub use clips::{Clip, Clips};
pub use parts::{Model, ModelReady, Part};
pub use scenes::{Scene, Scenes};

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
        let setup::Setup { start, scenes } = setup::Setup::read();
        let play = self.play && cfg!(feature = "play");
        clips::add(app, &scenes[start], clips::Auto { on: self.autoplay, play });
        camera::add(app, scenes[start].camera.clone(), self.camera, self.light);
        scenes::add(app, scenes, start);
        parts::add(app);
        #[cfg(feature = "play")]
        if play {
            play::add(app, start);
        }
    }
}
