//! 動畫段落與播放設定。
//!
//! `AnimClip` 是文件層存取與 session 指令操作的單位；起始姿態與播放
//! 設定（循環、匯出次數、碰撞停點）跟段落一起序列化，舊檔缺欄位時
//! 靠 serde `default` 補齊，語意與拆分前相同。

use super::math::M4;
use super::model::{ActionKind, AnimAction, AnimTarget};
use serde::{Deserialize, Serialize};

/// 受控物件進入段落時的起始局部姿態（父層座標中的局部矩陣）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartPose {
    pub target: AnimTarget,
    pub local: M4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    #[default]
    Once,
    Loop,
    /// 往返：正向播到終點再反向播回起點。
    PingPong,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaySettings {
    #[serde(default)]
    pub loop_mode: LoopMode,
    /// 匯出往返／循環時的有限次數（預覽可無限循環）。
    #[serde(default = "one_u32")]
    pub export_repeats: u32,
    /// 碰撞「碰到就停」的停點（秒，0.33.5；0.34.0 改只停該片段）：
    /// 播放與匯出（HTML／GLB／PNG）時，停點當下進行中的片段凍結在接觸
    /// 姿態，後續片段照原排程繼續，整段不截斷。碰撞檢查勾選「碰到就停」
    /// 且找到接觸時寫入，取消勾選或檢查無接觸時清除。舊檔沒有此欄位 = 不停。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_at: Option<f64>,
}

fn one_u32() -> u32 {
    1
}

impl Default for PlaySettings {
    fn default() -> Self {
        Self {
            loop_mode: LoopMode::Once,
            export_repeats: 1,
            stop_at: None,
        }
    }
}

/// 一段動畫。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimClip {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub actions: Vec<AnimAction>,
    #[serde(default)]
    pub start_poses: Vec<StartPose>,
    #[serde(default)]
    pub play: PlaySettings,
}

impl AnimClip {
    pub fn start_pose(&self, t: &AnimTarget) -> Option<&M4> {
        self.start_poses
            .iter()
            .find(|s| &s.target == t)
            .map(|s| &s.local)
    }

    /// 段落內全部受控目標（未停用的動作）。
    pub fn controlled(&self) -> Vec<AnimTarget> {
        let mut out: Vec<AnimTarget> = Vec::new();
        for a in self.actions.iter().filter(|a| !a.disabled) {
            for t in a.all_targets() {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
        out
    }

    pub fn find_action(&self, id: &str) -> Option<&AnimAction> {
        fn walk<'a>(list: &'a [AnimAction], id: &str) -> Option<&'a AnimAction> {
            for a in list {
                if a.id == id {
                    return Some(a);
                }
                if let ActionKind::Group { children } = &a.kind
                    && let Some(hit) = walk(children, id)
                {
                    return Some(hit);
                }
            }
            None
        }
        walk(&self.actions, id)
    }
}
