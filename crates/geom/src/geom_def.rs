//! 幾何定義：草圖圖元、輪廓、運算元與 `Geom` 特徵樹。

use crate::{hash_text, nurbs, BoolOp, PrimKind, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SketchEntity {
    Line {
        id: String,
        a: Vec2,
        b: Vec2,
    },
    Circle {
        id: String,
        c: Vec2,
        r: f64,
    },
    Arc {
        id: String,
        c: Vec2,
        r: f64,
        a0: f64,
        a1: f64,
    },
    Ellipse {
        id: String,
        c: Vec2,
        rx: f64,
        ry: f64,
        rot: f64,
    },
    Spline {
        id: String,
        pts: Vec<Vec2>,
        closed: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileRef {
    pub entities: Vec<SketchEntity>,
    pub point: Vec2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Axis3D {
    pub p: Vec3,
    pub d: Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Operand {
    pub geom: Geom,
    pub m: [f64; 16],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Geom {
    Prim {
        kind: PrimKind,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
    Bool {
        op: BoolOp,
        groups: Vec<Vec<Operand>>,
    },
    Extrude {
        profile: ProfileRef,
        dist: f64,
        draft: f64,
    },
    Revolve {
        profile: ProfileRef,
        axis: Axis3D,
        angle: f64,
    },
    FaceExtrude {
        #[serde(default, rename = "nativeIds", skip_serializing_if = "is_false")]
        native_ids: bool,
        /// 正的 `dist` 一律朝實體外。0.40.7 以前的檔案沒有這個欄位（false）：旋轉成形的端面
        /// 可能算成反方向，重算時照舊，後續步驟記錄的面編號才不會錯位。
        #[serde(default, skip_serializing_if = "is_false")]
        outward: bool,
        base: Box<Geom>,
        face: u32,
        dist: f64,
        draft: f64,
    },
    Fillet {
        #[serde(default, rename = "nativeIds", skip_serializing_if = "is_false")]
        native_ids: bool,
        base: Box<Geom>,
        edges: Vec<u32>,
        r: f64,
    },
    Chamfer {
        #[serde(default, rename = "nativeIds", skip_serializing_if = "is_false")]
        native_ids: bool,
        base: Box<Geom>,
        edges: Vec<u32>,
        d: f64,
    },
    /// 微調邊緣／端點。`points` 與 `delta` 都是 `base` 的局部座標：
    /// points 須是 base 的頂點（核心以 0.01mm 容差比對），
    /// 邊選取時 points 留空、由 edges 的端點決定移動集合。
    EdgeTweak {
        #[serde(default, rename = "nativeIds", skip_serializing_if = "is_false")]
        native_ids: bool,
        base: Box<Geom>,
        edges: Vec<u32>,
        #[serde(default)]
        points: Vec<Vec3>,
        delta: Vec3,
    },
    Shell {
        #[serde(default, rename = "nativeIds", skip_serializing_if = "is_false")]
        native_ids: bool,
        base: Box<Geom>,
        faces: Vec<u32>,
        t: f64,
        #[serde(default)]
        dir: Option<String>,
    },
    Imported {
        format: String,
        data: String,
        hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<u32>,
    },
    Mesh {
        data: String,
        hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// UV 座標（0.29.0，GLB 匯入保留）：base64 f32 pairs，與焊接
        /// 頂點等長。舊檔沒有此欄位；含 UV 的檔案升版 9 保護。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uv: Option<String>,
    },
    TextExtrude {
        contours: Vec<Vec<Vec2>>,
        dist: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embed: Option<f64>,
        hash: String,
    },
    /// 自由曲面。`capped` 表示兩端以平面封口成實體。
    Nurbs {
        surface: nurbs::NurbsSurfaceData,
        #[serde(default)]
        capped: bool,
        hash: String,
    },
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Geom {
    /// 由曲面資料建立；雜湊一律在這裡算，避免改了控制點卻沿用舊的網格快取。
    pub fn nurbs(surface: nurbs::NurbsSurfaceData, capped: bool) -> Self {
        let hash = hash_text(&serde_json::to_string(&surface).unwrap_or_default());
        Self::Nurbs {
            surface,
            capped,
            hash,
        }
    }

    pub fn has_nurbs(&self) -> bool {
        match self {
            Self::Nurbs { .. } => true,
            Self::Bool { groups, .. } => groups.iter().flatten().any(|o| o.geom.has_nurbs()),
            Self::FaceExtrude { base, .. }
            | Self::Fillet { base, .. }
            | Self::Chamfer { base, .. }
            | Self::EdgeTweak { base, .. }
            | Self::Shell { base, .. } => base.has_nurbs(),
            _ => false,
        }
    }

    pub fn has_native_ids(&self) -> bool {
        match self {
            Self::Bool { groups, .. } => groups.iter().flatten().any(|o| o.geom.has_native_ids()),
            Self::FaceExtrude {
                native_ids, base, ..
            }
            | Self::Fillet {
                native_ids, base, ..
            }
            | Self::Chamfer {
                native_ids, base, ..
            }
            | Self::EdgeTweak {
                native_ids, base, ..
            }
            | Self::Shell {
                native_ids, base, ..
            } => *native_ids || base.has_native_ids(),
            _ => false,
        }
    }

    pub fn has_mesh(&self) -> bool {
        match self {
            Self::Mesh { .. } => true,
            Self::Bool { groups, .. } => groups.iter().flatten().any(|o| o.geom.has_mesh()),
            Self::FaceExtrude { base, .. }
            | Self::Fillet { base, .. }
            | Self::Chamfer { base, .. }
            | Self::EdgeTweak { base, .. }
            | Self::Shell { base, .. } => base.has_mesh(),
            _ => false,
        }
    }

    /// 是否含 UV 資料（決定 `.d123` 是否需要寫版本 9，0.29.0）。
    pub fn has_uv(&self) -> bool {
        match self {
            Self::Mesh { uv, .. } => uv.is_some(),
            Self::Bool { groups, .. } => groups.iter().flatten().any(|o| o.geom.has_uv()),
            Self::FaceExtrude { base, .. }
            | Self::Fillet { base, .. }
            | Self::Chamfer { base, .. }
            | Self::EdgeTweak { base, .. }
            | Self::Shell { base, .. } => base.has_uv(),
            _ => false,
        }
    }

    /// 該形體的面／邊編號是否在 OCCT 8 原生核心下需標記 `nativeIds`。
    pub fn is_reordered(&self) -> bool {
        match self {
            Self::Bool { .. }
            | Self::Prim {
                kind: PrimKind::Thread,
                ..
            } => true,
            Self::FaceExtrude { base, .. }
            | Self::Fillet { base, .. }
            | Self::Chamfer { base, .. }
            | Self::EdgeTweak { base, .. }
            | Self::Shell { base, .. } => base.is_reordered(),
            _ => false,
        }
    }
}
