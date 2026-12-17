//! 動作錄製與播放的純資料與計算（0.40.0，規劃 M1a–M3）。
//!
//! 這一層只放資料型別、時間計算、姿態求值、路徑串接與取樣、反向等
//! 純函式；文件層（`doc`）負責解析階層、草圖與實例，提供 [`AnimScene`]。
//! 預覽、時間軸拖曳、GLB 取樣與 PNG 逐格輸出全部共用 [`eval::evaluate`]，
//! 結果只取決於段落、場景資料與時間 `t`，和先前播放過哪些影格無關。
//!
//! 單位：長度 mm、時間秒、角度存度數（可超過 360°，保留圈數與方向）。

pub mod bake;
pub mod edit;
pub mod eval;
pub mod frames;
pub mod math;
pub mod path;
pub mod record;
pub mod timing;
pub mod validate;

use crate::Vec3;
use math::M4;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    Sampled { tracks: Vec<SampledTrack> },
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
            ActionKind::Sampled { tracks } => {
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

/// 文件層解析好的一個場景節點：父層與靜止時的局部矩陣。
#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, Default, PartialEq)]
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
