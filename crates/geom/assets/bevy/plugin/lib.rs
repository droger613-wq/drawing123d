//! 由 Drawing123D 產生：模型、動畫、鏡頭、節點與積木，以及解說。
//!
//! 重新匯出時整個 `drawing123d` 資料夾會換掉，自己的程式請寫在外面的 `src`。
#![cfg_attr(not(all(feature = "play", feature = "guide")), allow(dead_code))]

mod camera;
mod clips;
mod figures;
#[cfg(feature = "guide")]
mod guide;
mod parts;
#[cfg(feature = "play")]
mod play;
mod scenes;
mod setup;
#[cfg(any(feature = "play", feature = "guide"))]
mod space;
#[cfg(any(feature = "play", feature = "guide"))]
mod speaker;
#[cfg(any(feature = "play", feature = "guide"))]
mod text;

pub use camera::ModelCamera;
pub use clips::{Clip, Clips};
pub use figures::{Figure, Figures, Motion};
#[cfg(feature = "guide")]
pub use guide::Guide;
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
    /// 一打開就從解說開始，看完再進到遊戲；沒有解說時不用管。
    pub guide: bool,
}

impl Default for Drawing123dPlugin {
    fn default() -> Self {
        Self { camera: true, light: true, autoplay: true, play: true, guide: true }
    }
}

impl Plugin for Drawing123dPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "scene.glb");
        #[cfg_attr(not(feature = "guide"), allow(unused_mut))]
        let mut setup = setup::Setup::read();
        #[cfg(feature = "guide")]
        let guide = self.guide.then(Guide::read);
        #[cfg(feature = "guide")]
        if let Some(guide) = &guide {
            setup.start = guide.opening();
        }
        let (touring, start) = (cfg!(feature = "guide") && self.guide, setup.start);
        let scene = &setup.scenes[start];
        let play = self.play && cfg!(feature = "play");
        clips::add(app, scene, clips::Auto { on: self.autoplay, play }, touring);
        figures::add(app, scene);
        camera::add(app, scene.camera.clone(), self.camera, self.light);
        scenes::add(app, setup, touring);
        parts::add(app);
        #[cfg(feature = "play")]
        if play {
            play::add(app, start);
        }
        #[cfg(feature = "guide")]
        if let Some(guide) = guide {
            guide::add(app, guide);
        }
    }
}
