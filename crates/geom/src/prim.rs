//! 基本型別與基本體：向量別名、變換、基本體種類與參數、布林種類。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Vec2 = [f64; 2];
pub type Vec3 = [f64; 3];
pub type Quat = [f64; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub p: Vec3,
    pub q: Quat,
    pub s: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            p: [0.0, 0.0, 0.0],
            q: [0.0, 0.0, 0.0, 1.0],
            s: [1.0, 1.0, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrimKind {
    Box,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Wedge,
    Prism,
    Pyramid,
    Hemisphere,
    Thread,
}

impl PrimKind {
    pub fn id(self) -> u8 {
        match self {
            Self::Box => 0,
            Self::Sphere => 1,
            Self::Cylinder => 2,
            Self::Cone => 3,
            Self::Torus => 4,
            Self::Wedge => 5,
            Self::Prism => 6,
            Self::Pyramid => 7,
            Self::Hemisphere => 8,
            Self::Thread => 9,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Box => "方塊",
            Self::Sphere => "球體",
            Self::Cylinder => "圓柱",
            Self::Cone => "圓錐",
            Self::Torus => "圓環",
            Self::Wedge => "楔形",
            Self::Prism => "角柱",
            Self::Pyramid => "角錐",
            Self::Hemisphere => "半球",
            Self::Thread => "螺紋",
        }
    }

    pub fn param_names(self) -> &'static [&'static str] {
        match self {
            Self::Box | Self::Wedge => &["w", "d", "h"],
            Self::Sphere | Self::Hemisphere => &["r"],
            Self::Cylinder => &["r", "h"],
            Self::Cone => &["r1", "r2", "h"],
            Self::Torus => &["R", "r"],
            Self::Prism | Self::Pyramid => &["n", "r", "h"],
            Self::Thread => &["d", "pitch", "h", "clearance", "profile", "hand", "leadIn"],
        }
    }

    /// 屬性面板用的繁體中文欄位中繼資料（鍵名、標籤、是否整數）。
    pub fn param_fields(self) -> &'static [(&'static str, &'static str, bool)] {
        match self {
            Self::Box | Self::Wedge => &[
                ("w", "長 (X)", false),
                ("d", "寬 (Y)", false),
                ("h", "高 (Z)", false),
            ],
            Self::Sphere | Self::Hemisphere => &[("r", "半徑", false)],
            Self::Cylinder => &[("r", "半徑", false), ("h", "高度", false)],
            Self::Cone => &[
                ("r1", "底半徑", false),
                ("r2", "頂半徑", false),
                ("h", "高度", false),
            ],
            Self::Torus => &[("R", "環半徑", false), ("r", "管半徑", false)],
            Self::Prism | Self::Pyramid => &[
                ("n", "邊數", true),
                ("r", "半徑", false),
                ("h", "高度", false),
            ],
            Self::Thread => &[
                ("d", "外徑", false),
                ("pitch", "螺距", false),
                ("h", "高度", false),
                ("clearance", "間隙", false),
            ],
        }
    }

    pub fn validate_params(self, params: &BTreeMap<String, f64>) -> Result<(), String> {
        let defs = self.default_params();
        let get = |k: &str| {
            params
                .get(k)
                .or_else(|| defs.get(k))
                .copied()
                .unwrap_or(0.0)
        };
        for (k, _, _) in self.param_fields() {
            let v = get(k);
            if !v.is_finite() {
                return Err(format!("參數「{k}」必須為有限數值"));
            }
        }
        match self {
            Self::Box | Self::Wedge => {
                for (k, lbl) in [("w", "長"), ("d", "寬"), ("h", "高")] {
                    if get(k) <= 0.0 {
                        return Err(format!("尺寸「{lbl}」必須大於 0"));
                    }
                }
            }
            Self::Sphere | Self::Hemisphere => {
                if get("r") <= 0.0 {
                    return Err("尺寸「半徑」必須大於 0".into());
                }
            }
            Self::Cylinder => {
                if get("r") <= 0.0 || get("h") <= 0.0 {
                    return Err("圓柱的半徑與高度必須大於 0".into());
                }
            }
            Self::Cone => {
                let (r1, r2, h) = (get("r1"), get("r2"), get("h"));
                if r1 < 0.0 || r2 < 0.0 || h <= 0.0 {
                    return Err("圓錐半徑不可小於 0 且高度必須大於 0".into());
                }
                if r1 <= 0.0 && r2 <= 0.0 {
                    return Err("圓錐的底半徑與頂半徑不可同時為 0".into());
                }
            }
            Self::Torus => {
                let (big_r, small_r) = (get("R"), get("r"));
                if big_r <= 0.0 || small_r <= 0.0 {
                    return Err("圓環半徑必須大於 0".into());
                }
                if small_r >= big_r {
                    return Err("圓環的管半徑必須小於環半徑".into());
                }
            }
            Self::Prism | Self::Pyramid => {
                let n = (get("n") + 0.5).floor();
                if !(3.0..=64.0).contains(&n) {
                    return Err("邊數必須介於 3 到 64".into());
                }
                if get("r") <= 0.0 || get("h") <= 0.0 {
                    return Err("半徑與高度必須大於 0".into());
                }
            }
            Self::Thread => {
                let (d, pitch, h, clr, prof) = (
                    get("d"),
                    get("pitch"),
                    get("h"),
                    get("clearance"),
                    get("profile"),
                );
                if (prof - 2.0).abs() < 1e-6 || (prof - 3.0).abs() < 1e-6 {
                    // profile=2/3：內螺紋牙溝刀具（2 三角／3 梯形，
                    // 螺紋孔真牙型切削，doc 組裝、
                    // 非使用者基本形體）。d=公稱徑（大徑）、clearance=牙高
                    // （(公稱徑−底孔徑)/2），小徑半徑 = d/2 − clearance。
                    let minor_r = d / 2.0 - clr;
                    if d <= 0.0
                        || pitch <= 0.0
                        || h <= 0.0
                        || clr <= 0.01
                        || clr > 0.7 * pitch
                        || h / pitch > 200.0
                        || minor_r <= 0.1
                        || pitch > minor_r * 2.0
                    {
                        return Err("螺紋參數不正確（請檢查外徑、螺距、高度與間隙）".into());
                    }
                } else {
                    let depth = if (prof - 1.0).abs() < 1e-6 {
                        0.5
                    } else {
                        0.6134
                    } * pitch;
                    if d <= 0.0
                        || pitch <= 0.0
                        || h <= 0.0
                        || clr < 0.0
                        || h / pitch > 200.0
                        || d / 2.0 - clr - depth <= 0.1
                    {
                        return Err("螺紋參數不正確（請檢查外徑、螺距、高度與間隙）".into());
                    }
                }
            }
        }
        Ok(())
    }

    pub fn default_params(self) -> BTreeMap<String, f64> {
        let pairs: &[(&str, f64)] = match self {
            Self::Box | Self::Wedge => &[("w", 20.0), ("d", 20.0), ("h", 20.0)],
            Self::Sphere | Self::Hemisphere => &[("r", 10.0)],
            Self::Cylinder => &[("r", 10.0), ("h", 20.0)],
            Self::Cone => &[("r1", 10.0), ("r2", 0.0), ("h", 20.0)],
            Self::Torus => &[("R", 10.0), ("r", 3.0)],
            Self::Prism => &[("n", 6.0), ("r", 10.0), ("h", 20.0)],
            Self::Pyramid => &[("n", 4.0), ("r", 10.0), ("h", 20.0)],
            Self::Thread => &[
                ("d", 10.0),
                ("pitch", 1.5),
                ("h", 20.0),
                ("clearance", 0.0),
                ("profile", 0.0),
                ("hand", 1.0),
                ("leadIn", 1.0),
            ],
        };
        pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoolOp {
    Union,
    Cut,
    Common,
}

impl BoolOp {
    pub fn id(self) -> u8 {
        match self {
            Self::Union => 0,
            Self::Cut => 1,
            Self::Common => 2,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Union => "聯集",
            Self::Cut => "差集",
            Self::Common => "交集",
        }
    }
}
