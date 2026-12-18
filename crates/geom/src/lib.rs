//! L0 基礎幾何型別、雜湊鍵與純資料結構（相容 V16 .d123 檔案格式）。
pub mod align;
pub mod anim;
pub mod app_dirs;
pub mod b64;
pub mod dx123;
pub mod face_prim;
pub mod glb;
pub mod import2d;
pub mod material;
pub mod mp4;
pub mod material_lib;
pub mod material_preview;
pub mod mesh3mf;
pub mod mesh_ops;
pub mod mesh_prep;
pub mod msg;
pub mod recognize;
pub mod resize;
pub mod sketch;
pub mod sketch_constraints;
pub mod sketch_diagnosis;
pub mod view2d;
pub mod viewer_html;
pub use sketch_constraints::{DimAxis, EndPoint, PointRef, SketchConstraint, SolveResult};
pub mod stl;
pub mod text;
pub mod texture;
pub mod units;
pub use units::LengthUnit;
pub mod nurbs;
pub mod nurbs_step;
pub mod physics;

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

/// 嚴格布林驗證（0.37.0，概念參考 Sculta strict rollback，自寫實作）：
/// 布林結果必須落在運算元體積的數學界限內、是實體且無壞面；
/// 超出界限代表核心為了成功而移動了工具或產生近似結果，
/// 回 Err 讓呼叫端回滾（文件不變），不接受近似。
/// `operand_volumes` 依序為各組體積（第一組是目標）。
pub fn strict_boolean_check(
    op: BoolOp,
    operand_volumes: &[f64],
    result_volume: f64,
    result_solids: u32,
    bad_faces: u32,
) -> Result<(), String> {
    if operand_volumes.is_empty() || operand_volumes.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err("嚴格布林：運算元體積無效，已回滾".into());
    }
    if !result_volume.is_finite() || result_volume <= 1e-9 {
        return Err("嚴格布林：結果是空的，已回滾（物體之間沒有重疊或已被完全減去）".into());
    }
    if result_solids == 0 {
        return Err("嚴格布林：結果不是實體，已回滾".into());
    }
    if bad_faces > 0 {
        return Err(format!("嚴格布林：結果有 {bad_faces} 個壞面，已回滾"));
    }
    let tol = (operand_volumes.iter().sum::<f64>() * 1e-6).max(1e-6);
    let first = operand_volumes[0];
    let ok = match op {
        BoolOp::Union => {
            let sum: f64 = operand_volumes.iter().sum();
            let max = operand_volumes.iter().copied().fold(0.0, f64::max);
            result_volume <= sum + tol && result_volume >= max - tol
        }
        BoolOp::Cut => result_volume <= first + tol,
        BoolOp::Common => {
            let min = operand_volumes.iter().copied().fold(f64::INFINITY, f64::min);
            result_volume <= min + tol
        }
    };
    if !ok {
        return Err(format!(
            "嚴格布林：結果體積 {result_volume:.3} 超出運算元界限（疑似移動工具的近似結果），已回滾"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialSpec {
    pub preset: String,
    pub overlay: bool,
    /// 自訂材質定義 id（0.29.0，文件級 `custom_materials`，GLB 匯入的
    /// PBR 材質）。有值時渲染/匯出以自訂定義為準，preset 只作後備；
    /// 舊檔沒有此欄位時為 None，None 時不寫入檔案。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

/// glTF alphaMode（0.29.0 自訂材質保留原值，往返不失真）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum AlphaMode {
    #[default]
    Opaque,
    Mask {
        cutoff: f32,
    },
    Blend,
}

/// 自訂材質的一個貼圖槽位引用（0.29.0）：指向文件級 `textures` 的 id，
/// 附 texCoord 索引與 KHR_texture_transform 原值（0.29 只保留不渲染，
/// GLB 再匯出原樣寫回，步驟 5）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextureRef {
    pub texture: String,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub tex_coord: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<TextureTransform>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextureTransform {
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default)]
    pub rotation: f32,
    #[serde(default = "default_tex_scale")]
    pub scale: [f32; 2],
}

fn default_tex_scale() -> [f32; 2] {
    [1.0, 1.0]
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// 自訂材質的五個貼圖槽位（glTF 標準槽位，0.29.0）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MaterialTextures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_color: Option<TextureRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness: Option<TextureRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<TextureRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive: Option<TextureRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<TextureRef>,
}

impl MaterialTextures {
    pub fn is_empty(&self) -> bool {
        self.base_color.is_none()
            && self.metallic_roughness.is_none()
            && self.normal.is_none()
            && self.emissive.is_none()
            && self.occlusion.is_none()
    }
}

/// 自訂材質定義（0.29.0）：GLB 匯入的 PBR 材質存文件級定義，
/// 多物件共用同一 id、改定義全更新（比照零件庫/共用孔）。
/// 數值立即參與渲染；貼圖只保留資料（0.3 渲染）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomMaterial {
    pub id: String,
    pub name: String,
    /// linear RGBA（glTF baseColorFactor 原值，往返不失真）。
    #[serde(default = "default_base_color")]
    pub base_color: [f32; 4],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    #[serde(default, skip_serializing_if = "is_false")]
    pub double_sided: bool,
    #[serde(default)]
    pub alpha_mode: AlphaMode,
    #[serde(default)]
    pub clearcoat: f32,
    #[serde(default)]
    pub clearcoat_roughness: f32,
    #[serde(default, skip_serializing_if = "MaterialTextures::is_empty")]
    pub textures: MaterialTextures,
    /// 內建程序貼圖 id（0.3 階段 C，見 `texture::BUILTIN_TEXTURES`）；
    /// 有值時渲染以程序生成貼圖 triplanar 取樣，GLB 匯出只帶數值（D-R8）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_texture: Option<String>,
    /// triplanar 貼圖比例：mm／一張貼圖（連動單位系統顯示，存 mm）。
    #[serde(
        default = "default_texture_scale_mm",
        skip_serializing_if = "is_default_texture_scale_mm"
    )]
    pub texture_scale_mm: f32,
}

fn default_texture_scale_mm() -> f32 {
    100.0
}

fn is_default_texture_scale_mm(v: &f32) -> bool {
    (*v - 100.0).abs() < 1e-6
}

impl Default for CustomMaterial {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_color: default_base_color(),
            metallic: 0.0,
            roughness: default_roughness(),
            emissive: [0.0; 3],
            double_sided: false,
            alpha_mode: AlphaMode::Opaque,
            clearcoat: 0.0,
            clearcoat_roughness: 0.0,
            textures: MaterialTextures::default(),
            builtin_texture: None,
            texture_scale_mm: default_texture_scale_mm(),
        }
    }
}

fn default_base_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_roughness() -> f32 {
    1.0
}

impl CustomMaterial {
    /// 顯示用 sRGB hex（色票與節點 color 同步用）。
    pub fn display_hex(&self) -> String {
        fn ch(c: f32) -> u8 {
            let s = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round() as u8
        }
        format!(
            "#{:02x}{:02x}{:02x}",
            ch(self.base_color[0]),
            ch(self.base_color[1]),
            ch(self.base_color[2])
        )
    }

    /// 渲染不透明度：alphaMode Opaque 時忽略 base_color alpha（glTF 語意）。
    pub fn opacity(&self) -> f32 {
        match self.alpha_mode {
            AlphaMode::Opaque => 1.0,
            _ => self.base_color[3].clamp(0.0, 1.0),
        }
    }
}

/// 文件級保留的貼圖本體（0.29.0）：base64 原樣保存、不重新編碼，
/// GLB 再匯出無損往返（步驟 5）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredTexture {
    pub id: String,
    /// "image/png" 或 "image/jpeg"。
    pub mime: String,
    /// base64 編碼的圖片位元組。
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// 匯出用的一個物件（0.29.0）：世界矩陣＋幾何之外帶名稱、節點顏色與材質引用，
/// 供 3MF（多物件＋顏色）與 GLB（名稱＋PBR）共用；STEP/STL 只取矩陣與幾何。
#[derive(Clone, Debug)]
pub struct ExportItem {
    pub name: String,
    pub world: [f64; 16],
    pub geom: Geom,
    /// 節點顏色 hex（未套材質預設色）。
    pub color: String,
    pub mat: Option<MaterialSpec>,
    /// 已解析的自訂材質定義（0.29.0，mat.custom 查表結果）；GLB 匯出
    /// 以此數值為準，沒有時退回 preset。
    pub custom: Option<CustomMaterial>,
    /// custom 材質槽位引用的保留貼圖本體（GLB 匯出原樣嵌入）。
    pub textures: Vec<StoredTexture>,
}

impl ExportItem {
    /// 實際顯示色：有材質預設且未疊加時用預設色，否則用節點色。
    pub fn effective_color(&self) -> String {
        let (preset, overlay) = match &self.mat {
            Some(m) => (Some(m.preset.as_str()), m.overlay),
            None => (None, false),
        };
        material::effective_color(preset, overlay, &self.color)
    }
}

/// 自訂材質槽位引用的保留貼圖（匯出 GLB 時原樣嵌入）。
pub fn referenced_textures(
    all: &[StoredTexture],
    custom: Option<&CustomMaterial>,
) -> Vec<StoredTexture> {
    let Some(custom) = custom else {
        return Vec::new();
    };
    let ids: Vec<&str> = [
        custom.textures.base_color.as_ref(),
        custom.textures.metallic_roughness.as_ref(),
        custom.textures.normal.as_ref(),
        custom.textures.emissive.as_ref(),
        custom.textures.occlusion.as_ref(),
    ]
    .into_iter()
    .flatten()
    .map(|r| r.texture.as_str())
    .collect();
    all.iter()
        .filter(|t| ids.contains(&t.id.as_str()))
        .cloned()
        .collect()
}

/// ExportItem 清單轉成 kernel 匯出介面用的 (世界矩陣, 幾何) 清單。
pub fn export_pairs(items: &[ExportItem]) -> Vec<([f64; 16], Geom)> {
    items.iter().map(|i| (i.world, i.geom.clone())).collect()
}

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

/// 2D 草圖的封閉區域（由核心剖分後回傳，供畫面填色預覽與點選擠出／旋轉）。
#[derive(Clone, Debug, PartialEq)]
pub struct SketchRegion {
    pub area: f64,
    pub point: Vec2,
    pub tris: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceRange {
    pub start: u32,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for BBox {
    fn default() -> Self {
        Self {
            min: [0.0; 3],
            max: [0.0; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeldedMesh {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct DisplayMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// 每頂點 UV（0.3 階段 C，GLB 匯入網格保留）；無 UV 時為空，
    /// 渲染改走 triplanar。長度為頂點數×2（positions/3×2）。
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
    pub faces: Vec<FaceRange>,
    pub edges: Vec<f32>,
    pub edge_ranges: Vec<FaceRange>,
    pub volume: f64,
    pub bbox: BBox,
}

#[derive(Clone, Debug)]
pub struct StepAssemblyInstance {
    pub proto_id: u32,
    pub matrix: [f64; 16],
    pub color: Option<String>,
    /// 預留：STEP 階層／名稱讀取鏈尚未擴充（見 V0.19 規劃 2.4 備案），目前一律為 `None`。
    pub name: Option<String>,
    /// 預留：父實例在 `StepAssembly::instances` 中的索引，目前一律為 `None`。
    pub parent: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct StepAssembly {
    pub proto_count: u32,
    pub instances: Vec<StepAssemblyInstance>,
}

/// 已由核心解析、待寫入文件的一個 STEP 零件。
#[derive(Clone, Debug)]
pub struct StepImport {
    pub name: String,
    pub data: String,
    pub hash: String,
    /// 零件顏色；有值時覆蓋 STEP 內各實例的顏色。
    pub color: Option<String>,
    pub asm: StepAssembly,
}

#[derive(Clone, Debug)]
pub struct MeshBoolResult {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub volume: f64,
}

fn round9(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

fn fmt_num(v: f64) -> String {
    let r = round9(v);
    if r == 0.0 {
        "0".to_owned()
    } else {
        format!("{r}")
    }
}

/// 與 V16 geomKey.ts 相容的穩定快取鍵（相同幾何會共用網格與 GPU 幾何緩衝）。
pub fn geom_key(g: &Geom) -> String {
    let base = plain_key(g);
    let native = matches!(
        g,
        Geom::FaceExtrude {
            native_ids: true,
            ..
        } | Geom::Fillet {
            native_ids: true,
            ..
        } | Geom::Chamfer {
            native_ids: true,
            ..
        } | Geom::EdgeTweak {
            native_ids: true,
            ..
        } | Geom::Shell {
            native_ids: true,
            ..
        }
    );
    if native { format!("{base}#n") } else { base }
}

fn plain_key(g: &Geom) -> String {
    match g {
        Geom::Prim { kind, params } => {
            let kstr = serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let parts: Vec<String> = params
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_num(*v)))
                .collect();
            format!("{kstr}({})", parts.join(","))
        }
        Geom::Bool { op, groups } => {
            let op_s = match op {
                BoolOp::Union => "union",
                BoolOp::Cut => "cut",
                BoolOp::Common => "common",
            };
            let gs: Vec<String> = groups
                .iter()
                .map(|grp| {
                    grp.iter()
                        .map(|o| {
                            let ms: Vec<String> = o.m.iter().map(|x| fmt_num(*x)).collect();
                            format!("{}@{}", geom_key(&o.geom), ms.join(" "))
                        })
                        .collect::<Vec<_>>()
                        .join(";")
                })
                .collect();
            format!("{op_s}[{}]", gs.join("|"))
        }
        Geom::Imported { hash, part, .. } => match part {
            Some(p) => format!("step({hash}#p{p})"),
            None => format!("step({hash})"),
        },
        Geom::Mesh { hash, .. } => format!("mesh({hash})"),
        Geom::TextExtrude {
            hash, dist, embed, ..
        } => {
            format!(
                "textExtrude({hash};{};{})",
                fmt_num(*dist),
                fmt_num(embed.unwrap_or(0.0))
            )
        }
        Geom::Nurbs { hash, capped, .. } => format!("nurbs({hash};{capped})"),
        Geom::FaceExtrude {
            base,
            face,
            dist,
            draft,
            ..
        } => {
            format!(
                "pushpull({};{};{};{})",
                geom_key(base),
                face,
                fmt_num(*dist),
                fmt_num(*draft)
            )
        }
        Geom::Fillet { base, edges, r, .. } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            format!(
                "fillet({};{};{})",
                geom_key(base),
                es.join(","),
                fmt_num(*r)
            )
        }
        Geom::Chamfer { base, edges, d, .. } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            format!(
                "chamfer({};{};{})",
                geom_key(base),
                es.join(","),
                fmt_num(*d)
            )
        }
        Geom::EdgeTweak {
            base,
            edges,
            points,
            delta,
            ..
        } => {
            let es: Vec<String> = edges.iter().map(ToString::to_string).collect();
            let pts = if points.is_empty() {
                String::new()
            } else {
                let ps: Vec<String> = points
                    .iter()
                    .map(|p| p.iter().map(|x| fmt_num(*x)).collect::<Vec<_>>().join(","))
                    .collect();
                format!(";p={}", ps.join("|"))
            };
            let ds: Vec<String> = delta.iter().map(|x| fmt_num(*x)).collect();
            format!(
                "edgeTweak({};{}{pts};{})",
                geom_key(base),
                es.join(","),
                ds.join(",")
            )
        }
        Geom::Shell {
            base,
            faces,
            t,
            dir,
            ..
        } => {
            let fs: Vec<String> = faces.iter().map(ToString::to_string).collect();
            format!(
                "shell({};{};{};{})",
                geom_key(base),
                fs.join(","),
                fmt_num(*t),
                dir.as_deref().unwrap_or("in")
            )
        }
        Geom::Extrude {
            profile,
            dist,
            draft,
        } => {
            format!(
                "extrude({};{},{};{};{})",
                sketch_entities_sig(&profile.entities),
                fmt_num(profile.point[0]),
                fmt_num(profile.point[1]),
                fmt_num(*dist),
                fmt_num(*draft)
            )
        }
        Geom::Revolve {
            profile,
            axis,
            angle,
        } => {
            format!(
                "revolve({};{},{};{};{};{})",
                sketch_entities_sig(&profile.entities),
                fmt_num(profile.point[0]),
                fmt_num(profile.point[1]),
                axis.p
                    .iter()
                    .map(|v| fmt_num(*v))
                    .collect::<Vec<_>>()
                    .join(","),
                axis.d
                    .iter()
                    .map(|v| fmt_num(*v))
                    .collect::<Vec<_>>()
                    .join(","),
                fmt_num(*angle)
            )
        }
    }
}

/// 依草圖圖元幾何建立穩定快取鍵（忽略圖元 `id`）。
pub fn sketch_entities_sig(entities: &[SketchEntity]) -> String {
    entities
        .iter()
        .map(|e| sketch::entity_stable_sig(e, &fmt_num))
        .collect::<Vec<_>>()
        .join("|")
}

/// FNV-1a 雜湊（與 V16 hashText 一致）。
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut h1: u32 = 0x811c_9dc5;
    let mut h2: u32 = 0x0100_0193;
    for &b in bytes {
        h1 = (h1 ^ b as u32).wrapping_mul(1677_7619);
        h2 = (h2 ^ b as u32).wrapping_mul(2246_822519);
    }
    format!("{h1:08x}{h2:08x}{:x}", bytes.len())
}

pub fn hash_text(s: &str) -> String {
    hash_bytes(s.as_bytes())
}

pub fn rgb_to_hex(rgb: [f32; 3]) -> String {
    let ch = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    format!("#{:02x}{:02x}{:02x}", ch(rgb[0]), ch(rgb[1]), ch(rgb[2]))
}

pub fn encode_mesh_b64(m: &WeldedMesh) -> String {
    let nv = (m.positions.len() / 3) as u32;
    let nt = (m.indices.len() / 3) as u32;
    let mut bytes = Vec::with_capacity(8 + (m.positions.len() + m.indices.len()) * 4);
    bytes.extend_from_slice(&nv.to_le_bytes());
    bytes.extend_from_slice(&nt.to_le_bytes());
    for &v in &m.positions {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    for &i in &m.indices {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    b64::encode(&bytes)
}

pub fn decode_mesh_b64(data: &str) -> Result<WeldedMesh, String> {
    let bytes = b64::decode(data)?;
    if bytes.len() < 8 {
        return Err("網格資料長度不足".into());
    }
    let nv = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let nt = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let need = 8 + nv * 12 + nt * 12;
    if bytes.len() < need {
        return Err("網格資料截斷".into());
    }
    let mut positions = Vec::with_capacity(nv * 3);
    let mut off = 8;
    for _ in 0..(nv * 3) {
        positions.push(f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
        off += 4;
    }
    let mut indices = Vec::with_capacity(nt * 3);
    for _ in 0..(nt * 3) {
        indices.push(u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
        off += 4;
    }
    Ok(WeldedMesh { positions, indices })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_b64_and_key_roundtrip() {
        let m = WeldedMesh {
            positions: vec![
                0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0,
            ],
            indices: vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3],
        };
        let b64 = encode_mesh_b64(&m);
        let back = decode_mesh_b64(&b64).unwrap();
        assert_eq!(back.positions, m.positions);
        assert_eq!(back.indices, m.indices);

        let g = Geom::Imported {
            format: "step".into(),
            data: String::new(),
            hash: "abc".into(),
            name: None,
            part: Some(2),
        };
        assert_eq!(geom_key(&g), "step(abc#p2)");
    }

    #[test]
    fn prim_param_validation_and_fields() {
        assert_eq!(PrimKind::Box.param_fields().len(), 3);
        let mut p = PrimKind::Box.default_params();
        assert!(PrimKind::Box.validate_params(&p).is_ok());
        p.insert("w".into(), 0.0);
        assert!(PrimKind::Box.validate_params(&p).is_err());

        let mut torus = PrimKind::Torus.default_params();
        assert!(PrimKind::Torus.validate_params(&torus).is_ok());
        torus.insert("r".into(), 12.0);
        assert!(PrimKind::Torus.validate_params(&torus).is_err());
    }

    #[test]
    fn nurbs_geom_key_and_hash() {
        let s = nurbs::NurbsSurfaceData {
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            count_u: 2,
            count_v: 2,
            points: vec![
                [0.0, 0.0, 0.0],
                [0.0, 20.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 20.0, 0.0],
            ],
            weights: vec![1.0; 4],
        };
        let a = Geom::nurbs(s.clone(), false);
        assert_eq!(geom_key(&a), geom_key(&Geom::nurbs(s.clone(), false)));
        let mut moved = s.clone();
        moved.set_point(1, 1, [10.0, 21.0, 0.0]);
        assert_ne!(geom_key(&a), geom_key(&Geom::nurbs(moved, false)));
        assert_ne!(geom_key(&a), geom_key(&Geom::nurbs(s, true)));
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains("\"type\":\"nurbs\""));
        let back: Geom = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }
}
