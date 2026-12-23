//! 材質資料：節點材質、自訂材質定義、貼圖槽位與保留貼圖。

use serde::{Deserialize, Serialize};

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

fn is_false(b: &bool) -> bool {
    !*b
}

pub fn rgb_to_hex(rgb: [f32; 3]) -> String {
    let ch = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    format!("#{:02x}{:02x}{:02x}", ch(rgb[0]), ch(rgb[1]), ch(rgb[2]))
}
