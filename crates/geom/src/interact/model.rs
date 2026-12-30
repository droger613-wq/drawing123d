//! 節點資料：放置的位置與方向、六個自由度、接在哪個物件上。

use super::camera::CameraSetup;
use super::places::Places;
use super::track::Track;
use crate::anim::AnimTarget;
use crate::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 自由度的數量：X、Y、Z 平移與 X、Y、Z 旋轉。
pub const AXES: usize = 6;

/// 節點 id → 六個自由度的值（平移 mm、旋轉度）。
pub type Values = HashMap<String, [f64; AXES]>;

/// 第 `axis` 個自由度是不是旋轉。
pub fn is_rotation(axis: usize) -> bool {
    axis >= 3
}

/// 一個自由度能怎麼動。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Dof {
    /// 不能動。
    #[default]
    Fixed,
    /// 只能在 `min`～`max` 之間動。
    Range { min: f64, max: f64 },
    /// 沒有限制。
    Free,
}

impl Dof {
    pub fn is_open(&self) -> bool {
        *self != Self::Fixed
    }

    /// 把 `v` 收進範圍；固定與無限制原樣回傳。
    pub fn clamp(&self, v: f64) -> f64 {
        match *self {
            Self::Range { min, max } => v.max(min).min(max),
            _ => v,
        }
    }

    fn check(&self, value: f64) -> Result<(), String> {
        let Self::Range { min, max } = *self else {
            return Ok(());
        };
        if !min.is_finite() || !max.is_finite() {
            return Err("自由度的範圍必須是有限數值".into());
        }
        if min > max {
            return Err("自由度的最小值不能大於最大值".into());
        }
        if self.clamp(value) != value {
            return Err("自由度的範圍要包含目前的位置".into());
        }
        Ok(())
    }
}

/// 常用的自由度組合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// 繞 Z 軸轉。
    Hinge,
    /// 沿 X 軸滑動。
    Slider,
    /// 在 XY 平面滑動。
    Planar,
}

impl Preset {
    pub fn dofs(self) -> [Dof; AXES] {
        let mut out = [Dof::Fixed; AXES];
        match self {
            Self::Hinge => out[5] = Dof::Free,
            Self::Slider => out[0] = Dof::Free,
            Self::Planar => {
                out[0] = Dof::Free;
                out[1] = Dof::Free;
            }
        }
        out
    }
}

fn is_zero(v: &[f64; AXES]) -> bool {
    v.iter().all(|x| *x == 0.0)
}

/// 一個物件的節點。位置與方向跟著物件走：移動物件時節點一起移動。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractNode {
    pub id: String,
    /// 會被帶動的物件。
    pub target: AnimTarget,
    /// 接在哪個物件上；`None` 表示不跟著別的物件動（在群組裡時跟著群組）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AnimTarget>,
    /// 節點原點，以 `target` 的局部座標表示。
    pub p: Vec3,
    /// 節點方向，相對於 `target` 的世界旋轉。
    pub q: Quat,
    /// 依序是 X、Y、Z 平移與 X、Y、Z 旋轉。
    pub dofs: [Dof; AXES],
    /// 模型目前所在位置對應的值。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub value: [f64; AXES],
    /// 沿路徑或面移動；有值時位置與方向由它決定，`p`、`q` 不使用，
    /// `attach` 是路徑所在的物件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
}

impl InteractNode {
    pub fn new(id: impl Into<String>, target: AnimTarget) -> Self {
        Self {
            id: id.into(),
            target,
            attach: None,
            p: [0.0; 3],
            q: [0.0, 0.0, 0.0, 1.0],
            dofs: [Dof::Fixed; AXES],
            value: [0.0; AXES],
            track: None,
        }
    }

    pub fn movable(&self) -> bool {
        self.dofs.iter().any(Dof::is_open)
    }

    /// 只檢查這個節點自己的數值。
    pub fn validate(&self) -> Result<(), String> {
        let finite = self.p.iter().chain(&self.q).chain(&self.value).all(|v| v.is_finite());
        let q_len: f64 = self.q.iter().map(|v| v * v).sum();
        if !finite || q_len < 1e-12 {
            return Err("節點的位置或方向不正確".into());
        }
        if self.attach.as_ref() == Some(&self.target) {
            return Err("節點不能接在自己身上".into());
        }
        if let Some(t) = &self.track {
            t.validate()?;
        }
        self.dofs.iter().zip(self.value).try_for_each(|(d, v)| d.check(v))
    }
}

/// 整份文件的節點。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InteractSetup {
    #[serde(default)]
    pub nodes: Vec<InteractNode>,
    /// 互動積木，Blockly 的 JSON 文字；沒有積木時是空字串。
    /// 存成文字是因為積木接長後巢狀層數會超過一般 JSON 讀取的上限。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub logic: String,
    /// 鏡頭：存下的視角與玩家能不能轉動、縮放。
    #[serde(default, skip_serializing_if = "CameraSetup::is_empty")]
    pub camera: CameraSetup,
    /// 入口與觸發區。
    #[serde(default, skip_serializing_if = "Places::is_empty")]
    pub places: Places,
}

impl InteractSetup {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.logic.is_empty() && self.camera.is_empty() && self.places.is_empty()
    }

    pub fn node(&self, id: &str) -> Option<&InteractNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_for(&self, target: &AnimTarget) -> Option<&InteractNode> {
        self.nodes.iter().find(|n| &n.target == target)
    }

    /// 檢查數值、id 與物件不重複；互相接成一圈由 [`Self::check_attach`] 檢查。
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let mut targets = HashSet::new();
        for n in &self.nodes {
            n.validate()?;
            if !ids.insert(&n.id) || !targets.insert(&n.target) {
                return Err("一個物件只能有一個節點".into());
            }
        }
        Ok(())
    }
}
