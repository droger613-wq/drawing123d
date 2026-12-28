//! 求值用場景資料與診斷。
//!
//! `AnimScene` 由文件層解析階層後提供，geom 層不反向依賴文件結構；
//! 預覽、時間軸拖曳與各種匯出共用同一份場景資料求值，結果只取決於
//! 段落與時間。診斷只帶代碼與參數，訊息文字由介面層組裝翻譯。

use super::math::{self, M4};
use super::model::AnimTarget;
use crate::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 文件層解析好的一個場景節點：父層與靜止時的局部矩陣。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneNodeInfo {
    pub parent: Option<AnimTarget>,
    pub rest_local: M4,
    pub name: String,
}

/// 一次播放或匯出所需的場景資料：全部節點的階層、靜止局部矩陣與路徑來源。
#[derive(Clone, Debug, Default)]
pub struct AnimScene {
    pub nodes: HashMap<AnimTarget, SceneNodeInfo>,
    /// 草圖 id → 該草圖每個圖元的世界取樣。
    pub sketches: HashMap<String, SketchSource>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SketchSource {
    /// 草圖節點本身對應的目標（循環參照檢查用）。
    pub owner: Option<AnimTarget>,
    /// 圖元 id → (世界取樣點, 是否封閉)。
    pub entities: Vec<(String, Vec<Vec3>, bool)>,
}

impl AnimScene {
    /// `target` 的祖先鏈（由根到父層，不含自己）。
    pub fn ancestors(&self, target: &AnimTarget) -> Vec<AnimTarget> {
        let mut out = Vec::new();
        let mut cur = self.nodes.get(target).and_then(|n| n.parent.clone());
        let mut guard = 0;
        while let Some(p) = cur {
            guard += 1;
            if guard > 256 {
                break;
            }
            cur = self.nodes.get(&p).and_then(|n| n.parent.clone());
            out.push(p);
        }
        out.reverse();
        out
    }

    /// 靜止時的世界矩陣。
    pub fn rest_world(&self, target: &AnimTarget) -> Option<M4> {
        let info = self.nodes.get(target)?;
        let mut m = info.rest_local;
        for a in self.ancestors(target).iter().rev() {
            m = math::mul(&self.nodes.get(a)?.rest_local, &m);
        }
        Some(m)
    }

    /// `a` 是否為 `b` 的祖先（或同一個）。
    pub fn is_ancestor_or_self(&self, a: &AnimTarget, b: &AnimTarget) -> bool {
        a == b || self.ancestors(b).contains(a)
    }
}

/// 播放或匯出時的診斷訊息（指出段落、動作、目標與原因）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimDiag {
    pub action_id: Option<String>,
    pub target: Option<AnimTarget>,
    pub code: DiagCode,
    /// 參數（例如斷點的段號與間距），給介面組訊息。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagCode {
    /// 目標不存在（刪除、重編群組或重匯後失效）。
    MissingTarget,
    /// 路徑引用的草圖或圖元不存在。
    MissingPathEntity,
    /// 路徑兩段之間超過接合容差。
    PathGap,
    /// 路徑分岔或不可串接。
    PathInvalid,
    /// 路徑草圖被目標本身帶動，形成循環參照。
    PathCycle,
    /// 父層矩陣奇異，無法轉換參照系。
    SingularParent,
    /// 數值無效（時長、倍率等）。
    InvalidValue,
    /// 這個姿態帶剪切，無法用 glTF TRS 精確表示。
    ShearNotRepresentable,
    /// 反向時同一物件的同時動作不可交換，反向結果為近似。
    ReverseApprox,
    /// 沿切線轉向的尖角（瞬時轉向位置）。
    SharpCorner,
}
