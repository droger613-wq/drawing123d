//! `Op` 欄位用的規格型別：面種類、布林模式、軸與倍率、草圖圖元規格。

use crate::{ApiError, Code};
use geom::{Axis3D, SketchEntity};
use serde::Deserialize;

// 邊界：欄位規格型別與 session／geom 型別的轉換（`to_prim`／
// `to_session`／`to_axis`）放這裡，讓 `op.rs` 只剩 schema 本身；
// untagged 列舉（AxisSpec／Factor 等）是為了讓 JSON 寫法保持
// 簡單（`"x"` 或向量、一個數或逐軸倍率），不要改成 tagged。

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaceKind {
    Rect,
    Circle,
    Ellipse,
    Polygon,
}

impl FaceKind {
    pub fn to_prim(self) -> geom::face_prim::FacePrimKind {
        use geom::face_prim::FacePrimKind as F;
        match self {
            Self::Rect => F::Rect,
            Self::Circle => F::Circle,
            Self::Ellipse => F::Ellipse,
            Self::Polygon => F::Polygon,
        }
    }
}

/// 布林模式。預設 `auto`：有宿主時依距離正負決定聯集或差集。
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    New,
    Union,
    Cut,
    Common,
}

impl Mode {
    pub fn to_session(self) -> session::FeatureBoolMode {
        use session::FeatureBoolMode as M;
        match self {
            Self::Auto => M::Auto,
            Self::New => M::New,
            Self::Union => M::Union,
            Self::Cut => M::Cut,
            Self::Common => M::Common,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    #[default]
    In,
    Out,
    Both,
}

impl Dir {
    pub fn to_session(self) -> session::ShellDir {
        use session::ShellDir as D;
        match self {
            Self::In => D::In,
            Self::Out => D::Out,
            Self::Both => D::Both,
        }
    }
}

/// 旋轉軸：草圖局部座標只有 x、y 有意義；`"z"` 不接受，請用 `line`。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum RevolveAxis {
    Name(AxisName),
    Line { p: [f64; 3], d: [f64; 3] },
}

impl RevolveAxis {
    pub fn to_axis(self) -> Result<Axis3D, ApiError> {
        match self {
            Self::Name(AxisName::X) => Ok(Axis3D { p: [0.0; 3], d: [1.0, 0.0, 0.0] }),
            Self::Name(AxisName::Y) => Ok(Axis3D { p: [0.0; 3], d: [0.0, 1.0, 0.0] }),
            Self::Name(AxisName::Z) => Err(ApiError::new(Code::Schema, "草圖只有 x、y 有意義，z 軸請用 line 指定")),
            Self::Line { p, d } => {
                if d.iter().all(|c| *c == 0.0) {
                    return Err(ApiError::new(Code::Schema, "旋轉軸的方向不能是零向量"));
                }
                Ok(Axis3D { p, d })
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum EntitySpec {
    Line { a: [f64; 2], b: [f64; 2] },
    Circle { c: [f64; 2], r: f64 },
    Arc { c: [f64; 2], r: f64, a0_deg: f64, a1_deg: f64 },
    Ellipse {
        c: [f64; 2],
        rx: f64,
        ry: f64,
        #[serde(default)]
        rot_deg: f64,
    },
    Spline {
        pts: Vec<[f64; 2]>,
        #[serde(default)]
        closed: bool,
    },
}

/// 草圖的圖元：id 依序產生，角度轉成弧度。
pub fn to_entities(specs: &[EntitySpec]) -> Vec<SketchEntity> {
    let mut seq = 0u64;
    specs
        .iter()
        .map(|s| {
            let id = geom::sketch::new_entity_id(&mut seq);
            match *s {
                EntitySpec::Line { a, b } => SketchEntity::Line { id, a, b },
                EntitySpec::Circle { c, r } => SketchEntity::Circle { id, c, r },
                EntitySpec::Arc { c, r, a0_deg, a1_deg } => SketchEntity::Arc {
                    id,
                    c,
                    r,
                    a0: a0_deg.to_radians(),
                    a1: a1_deg.to_radians(),
                },
                EntitySpec::Ellipse { c, rx, ry, rot_deg } => SketchEntity::Ellipse {
                    id,
                    c,
                    rx,
                    ry,
                    rot: rot_deg.to_radians(),
                },
                EntitySpec::Spline { ref pts, closed } => SketchEntity::Spline { id, pts: pts.clone(), closed },
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AxisName {
    X,
    Y,
    Z,
}

/// 旋轉軸：`"x"`、`"y"`、`"z"` 或一個向量。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum AxisSpec {
    Name(AxisName),
    Vector([f64; 3]),
}

impl AxisSpec {
    pub fn vec(self) -> [f64; 3] {
        match self {
            Self::Name(AxisName::X) => [1.0, 0.0, 0.0],
            Self::Name(AxisName::Y) => [0.0, 1.0, 0.0],
            Self::Name(AxisName::Z) => [0.0, 0.0, 1.0],
            Self::Vector(v) => v,
        }
    }
}

/// 倍率：一個數代表三軸等比，或逐軸倍率。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum Factor {
    Uniform(f64),
    Axis([f64; 3]),
}

impl Factor {
    pub fn vec(self) -> [f64; 3] {
        match self {
            Self::Uniform(f) => [f, f, f],
            Self::Axis(v) => v,
        }
    }
}

/// 草圖縮放倍率：一個數代表等比，或 [fx, fy] 非等比。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum SketchFactor {
    Uniform(f64),
    Axis([f64; 2]),
}

impl SketchFactor {
    pub fn vec(self) -> [f64; 2] {
        match self {
            Self::Uniform(f) => [f, f],
            Self::Axis(v) => v,
        }
    }
}
