//! 匯出用的物件資料（名稱、世界矩陣、幾何、材質）。

use crate::face_paint::box_uv;
use crate::{material, CustomMaterial, FacePaint, Geom, MaterialSpec, SketchEntity, StoredTexture, Vec2, Vec3};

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
    /// 個別的面自己的材質（只有 GLB、網頁與 Bevy 用得到）。
    pub paints: Vec<ExportPaint>,
}

/// 匯出用的單面材質。
#[derive(Clone, Debug)]
pub struct ExportPaint {
    pub look: FacePaint,
    pub custom: Option<CustomMaterial>,
    pub textures: Vec<StoredTexture>,
}

impl ExportPaint {
    pub fn effective_color(&self) -> String {
        shown_color(self.look.mat.as_ref(), &self.look.color)
    }

    /// 面上一點的貼圖座標；`normal` 是那個三角形的朝向，曲面上朝向不同的照方向投影。
    pub fn uv(&self, p: Vec3, normal: Vec3) -> [f32; 2] {
        let tile = tile(self.custom.as_ref());
        let along: f64 = (0..3).map(|k| normal[k] * self.look.normal[k]).sum();
        if along > 0.9999 { self.look.uv(p, tile) } else { box_uv(p, normal, tile) }
    }
}

fn tile(custom: Option<&CustomMaterial>) -> f64 {
    custom.map_or(100.0, |m| f64::from(m.texture_scale_mm))
}

fn shown_color(mat: Option<&MaterialSpec>, color: &str) -> String {
    material::effective_color(mat.map(|m| m.preset.as_str()), mat.is_some_and(|m| m.overlay), color)
}

impl ExportItem {
    /// 實際顯示色：有材質預設且未疊加時用預設色，否則用節點色。
    pub fn effective_color(&self) -> String {
        shown_color(self.mat.as_ref(), &self.color)
    }

    /// 一張貼圖的大小（mm）。
    pub fn tile(&self) -> f64 {
        tile(self.custom.as_ref())
    }

    /// 分辨單面材質一不一樣。
    pub fn painted_as(&self) -> Vec<(&FacePaint, &Option<CustomMaterial>)> {
        self.paints.iter().map(|p| (&p.look, &p.custom)).collect()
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

/// 要輸出的 2D 面；封閉區域由核心依圖元算出。
#[derive(Clone, Debug)]
pub struct ExportFace {
    pub name: String,
    pub entities: Vec<SketchEntity>,
    /// 有內孔的面用輪廓判斷哪些區域要填滿。
    pub contours: Option<Vec<Vec<Vec2>>>,
}
