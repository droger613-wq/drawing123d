//! `scene.json`：模型檔放不下的設定。

use serde::Deserialize;
use std::ops::Range;

#[derive(Deserialize)]
pub(crate) struct Setup {
    /// 從第幾個場景開始。
    pub(crate) start: usize,
    pub(crate) scenes: Vec<SceneSetup>,
    /// `scene.glb` 一共有幾段動畫。
    pub(crate) animations: usize,
}

#[derive(Deserialize)]
pub(crate) struct SceneSetup {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) clips: Vec<ClipSetup>,
    pub(crate) camera: CameraSetup,
    pub(crate) entries: Vec<EntrySetup>,
    /// 解說裡人物的演出，在 `scene.glb` 裡是哪幾段。
    pub(crate) acts: Range<usize>,
    pub(crate) figures: Vec<FigureSetup>,
    /// 有積木；動畫由積木決定什麼時候播。
    pub(crate) logic: bool,
}

/// 一個人物。
#[derive(Deserialize)]
pub(crate) struct FigureSetup {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) motions: Vec<MotionSetup>,
}

#[derive(Deserialize)]
pub(crate) struct MotionSetup {
    pub(crate) id: String,
    pub(crate) name: String,
    /// `scene.glb` 裡的第幾段。
    pub(crate) file: usize,
}

/// 換場景時的入口。
#[derive(Deserialize)]
pub(crate) struct EntrySetup {
    pub(crate) id: String,
    pub(crate) land: Option<Landing>,
}

/// 從入口出現的物件。
#[derive(Clone, Deserialize)]
pub(crate) struct Landing {
    pub(crate) object: String,
    /// 整個模型座標裡的移動（mm、Z 朝上）。
    pub(crate) by: [f64; 16],
    /// 搬過之後在上一層的位置（公尺、Y 朝上）。
    pub(crate) place: [f32; 16],
}

#[derive(Deserialize)]
pub(crate) struct ClipSetup {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) repeat: bool,
    /// `scene.glb` 裡的第幾段。
    pub(crate) file: usize,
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
