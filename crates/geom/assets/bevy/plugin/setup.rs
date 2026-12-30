//! `scene.json`：模型檔放不下的設定。

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Setup {
    pub(crate) clips: Vec<ClipSetup>,
    #[serde(default)]
    pub(crate) camera: CameraSetup,
}

#[derive(Deserialize)]
pub(crate) struct ClipSetup {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) repeat: bool,
}

/// 開場鏡頭與玩家能做的操作。
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct CameraSetup {
    pub(crate) start: Option<Shot>,
    pub(crate) lock_turn: bool,
    pub(crate) lock_zoom: bool,
}

/// 存下來的鏡頭（公尺，Y 朝上）。
#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Shot {
    pub(crate) pos: [f32; 3],
    pub(crate) target: [f32; 3],
    /// 正中央正方形的視角（度）。
    pub(crate) fov: f32,
    /// 2D：遠近一樣大。
    #[serde(default)]
    pub(crate) flat: bool,
    /// 左右傾斜（度），正的是往右歪。
    #[serde(default)]
    pub(crate) roll: f32,
}

impl Setup {
    pub(crate) fn read() -> Self {
        serde_json::from_str(include_str!("scene.json")).expect("scene.json 的格式不正確，請重新匯出")
    }
}
