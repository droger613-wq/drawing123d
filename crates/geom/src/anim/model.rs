//! 動畫資料模型：目標、參照系、動作種類與參數。
//!
//! 這裡的型別是 `.d123` 動畫段落的序列化格式：serde 欄位名、tag 與
//! `default` 預設值都是舊檔相容介面，搬移或改名都要當格式變更處理。
//! 型別經 `super` re-export，公開路徑維持 `geom::anim::*`；求值、錄製、
//! 編輯等子模組只讀寫這些資料，不在此放文件層或介面邏輯。

use super::math::M4;
use crate::Vec3;
use serde::{Deserialize, Serialize};

/// 動畫目標。一般節點（實體、草圖、群組、零件庫 Instance、整個組裝）
/// 用節點 id；STEP 組裝內實例用 `(assembly_id, instance_id)`，兩扇引用
/// 同一原型的門可以分別活動。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnimTarget {
    Node {
        id: String,
    },
    Instance {
        assembly_id: String,
        instance_id: String,
    },
}

impl AnimTarget {
    pub fn node(id: impl Into<String>) -> Self {
        Self::Node { id: id.into() }
    }

    pub fn instance(assembly_id: impl Into<String>, instance_id: impl Into<String>) -> Self {
        Self::Instance {
            assembly_id: assembly_id.into(),
            instance_id: instance_id.into(),
        }
    }

    /// 顯示用的簡短鍵（實例 id 或節點 id）。
    pub fn leaf_id(&self) -> &str {
        match self {
            Self::Node { id } => id,
            Self::Instance { instance_id, .. } => instance_id,
        }
    }
}

/// 動作的參照座標系。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefFrame {
    /// 物件局部座標：動作開始時的物件軸與原點（不含縮放，位移以 mm 計）。
    Local,
    /// 父層座標：以父群組或組裝為基準，播放時跟著父層走（例如櫃門繞櫃體鉸鏈）。
    #[default]
    Parent,
    /// 世界座標：在固定場景中求位置，再轉回當下父層的局部變換。
    World,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    #[default]
    Linear,
    EaseInOut,
}

impl Easing {
    pub fn apply(self, u: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Self::Linear => u,
            // 三次平滑：起訖速度為 0
            Self::EaseInOut => u * u * (3.0 - 2.0 * u),
        }
    }
}

/// 起始規則。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartRule {
    /// 與上一步同時開始：加入同一組平行動作，從該組起點加上自己的延遲。
    WithPrevious,
    /// 接續開始：等前一組所有平行動作完成後開始，再加延遲。
    #[default]
    AfterPrevious,
}

/// 一個目標的一般剛體＋縮放變化（對齊、面貼附、屬性面板改值錄成這種）：
/// 先沿物件軸以物件原點縮放 `scale`，再繞 `pivot`、`axis` 轉 `angle_deg`，
/// 最後平移 `translate`。向量與點都在動作的參照座標系中。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    #[serde(default)]
    pub translate: Vec3,
    #[serde(default = "default_axis")]
    pub axis: Vec3,
    #[serde(default)]
    pub angle_deg: f64,
    #[serde(default)]
    pub pivot: Vec3,
    #[serde(default = "one3")]
    pub scale: Vec3,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            translate: [0.0; 3],
            axis: default_axis(),
            angle_deg: 0.0,
            pivot: [0.0; 3],
            scale: one3(),
        }
    }
}

impl Motion {
    pub fn is_identity(&self) -> bool {
        self.translate.iter().all(|v| v.abs() < 1e-12)
            && self.angle_deg.abs() < 1e-12
            && self.scale.iter().all(|v| (v - 1.0).abs() < 1e-12)
    }
}

fn default_axis() -> Vec3 {
    [0.0, 0.0, 1.0]
}

fn one3() -> Vec3 {
    [1.0, 1.0, 1.0]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetMotion {
    pub target: AnimTarget,
    pub motion: Motion,
}

/// 路徑的一段。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PathSeg {
    /// 草圖圖元（直線、圓、圓弧、橢圓、雲形線）；`reversed` 反向行進。
    Entity {
        sketch_id: String,
        entity_id: String,
        #[serde(default)]
        reversed: bool,
    },
    /// 使用者明確插入、只屬於動畫的直線：接上一段終點與下一段起點。
    Bridge,
}

/// 沿路徑移動時的朝向。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PathOrient {
    /// 固定朝向（建議預設）。
    #[default]
    Fixed,
    /// 沿切線轉向：`forward` 是物件局部前進軸（預設 +Y），`up` 是初始向上軸
    /// （世界座標，預設 +Z）。`relative` 時保持起點時物件與切線框架的相對姿態，
    /// 起點不會轉向（反向段落用）。
    Tangent {
        #[serde(default = "default_forward")]
        forward: Vec3,
        #[serde(default = "default_axis")]
        up: Vec3,
        #[serde(default)]
        relative: bool,
    },
}

fn default_forward() -> Vec3 {
    [0.0, 1.0, 0.0]
}

/// 沿路徑移動的設定。路徑一律在世界座標求值（草圖以完整父層變換送入）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathMotion {
    pub segments: Vec<PathSeg>,
    /// 閉環時的起點（沿弧長比例 0..1）；開放路徑忽略。
    #[serde(default)]
    pub closed_start: f64,
    /// 端點接合容差（mm），建議預設 0.01。
    #[serde(default = "default_join_tol")]
    pub join_tol: f64,
    /// 曲線近似誤差（mm），與接合容差分開。
    #[serde(default = "default_chord_tol")]
    pub chord_tol: f64,
    /// 基準點：第一個目標的局部座標（mm）。多件共用這一點。
    pub base_local: Vec3,
    /// `true` 時基準點先對齊路徑起點；`false` 保留目前偏移。
    #[serde(default)]
    pub align_start: bool,
    #[serde(default)]
    pub orient: PathOrient,
}

pub fn default_join_tol() -> f64 {
    0.01
}

pub fn default_chord_tol() -> f64 {
    0.01
}

/// 動作種類與參數。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionKind {
    /// 平移 `delta`（參照系座標，mm）。
    Move { delta: Vec3 },
    /// 繞 `pivot`、`axis` 旋轉帶方向的 `angle_deg`（可超過 360°）。
    Rotate {
        axis: Vec3,
        angle_deg: f64,
        pivot: Vec3,
    },
    /// 沿各物件自身三軸縮放（正倍率）。`pivot: None` 各物件以自身原點縮放；
    /// 指定時是參照系中的共同樞軸。
    Scale {
        factor: Vec3,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pivot: Option<Vec3>,
    },
    /// 每個目標各自的變化（對齊、面貼附、屬性面板改值）。
    Pose {
        items: Vec<TargetMotion>,
        /// 由爆炸圖產生時記下的爆炸百分比，爆炸設定變了可依同一百分比重新產生。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        explode_percent: Option<f64>,
    },
    /// 沿路徑移動（一律世界座標）。
    Path(PathMotion),
    /// 取樣姿態軌（0.35.0 物理烘焙）：每條軌是某物件在各取樣時刻的
    /// 世界矩陣（mm），求值時在鍵之間插值（平移線性、旋轉 slerp、縮放線性）
    /// 再換回父層局部。重播不需要物理引擎；HTML／PNG／GLB 匯出照常。
    Sampled {
        tracks: Vec<SampledTrack>,
        /// 算這段時前面動作的指紋（`sim_basis`）；舊檔沒有＝不檢查。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        basis: Option<String>,
    },
    /// 停留：期間保持前一組的末姿態。
    Dwell,
    /// 手動合併：子動作依序播放、各自保留時長與延遲，可解除合併。
    Group { children: Vec<AnimAction> },
}

/// 取樣姿態軌的一鍵：動作開始後 `t` 秒時物件的世界矩陣。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampledKey {
    pub t: f64,
    pub world: M4,
}

/// 一個物件的取樣姿態軌（鍵依 `t` 遞增，首鍵通常在 0）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampledTrack {
    pub target: AnimTarget,
    pub keys: Vec<SampledKey>,
}

/// 「碰到就停」：這個動作碰到其他零件就停在接觸姿態。
/// `at` 是動作開始後幾秒碰到（檢查算出來的）；`None` 表示沒有碰到或尚未算。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TouchStop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

/// 動畫段落中的一筆動作。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimAction {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<AnimTarget>,
    #[serde(default)]
    pub frame: RefFrame,
    pub kind: ActionKind,
    /// 時長（秒，>0）；`Group` 以子動作計算，此值不用。
    pub duration: f64,
    #[serde(default)]
    pub start: StartRule,
    /// 延遲（秒，>=0）。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay: f64,
    #[serde(default)]
    pub easing: Easing,
    /// 暫停使用（參照失效時使用者可選）。
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
    /// 反向播放：以原動作 `D(1−u)·D(1)⁻¹` 求值，從原終點回到原起點。
    /// 「關門」等反向段落用這個旗標，結果在相同時刻與原段落精確對應。
    #[serde(default, skip_serializing_if = "is_false")]
    pub reversed: bool,
    /// 「碰到就停」設定（逐動作）。舊檔沒有此欄位 = 不停。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<TouchStop>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl AnimAction {
    /// 這筆動作（含子動作）控制的全部目標。
    pub fn all_targets(&self) -> Vec<AnimTarget> {
        let mut out: Vec<AnimTarget> = Vec::new();
        let mut push = |t: &AnimTarget| {
            if !out.contains(t) {
                out.push(t.clone());
            }
        };
        match &self.kind {
            ActionKind::Group { children } => {
                for c in children {
                    for t in c.all_targets() {
                        push(&t);
                    }
                }
            }
            ActionKind::Pose { items, .. } => {
                for it in items {
                    push(&it.target);
                }
                for t in &self.targets {
                    push(t);
                }
            }
            ActionKind::Sampled { tracks, .. } => {
                for tr in tracks {
                    push(&tr.target);
                }
                for t in &self.targets {
                    push(t);
                }
            }
            _ => {
                for t in &self.targets {
                    push(t);
                }
            }
        }
        out
    }
}
