//! 匯出用的物件資料（名稱、世界矩陣、幾何、材質）。

use crate::{material, CustomMaterial, Geom, MaterialSpec, SketchEntity, StoredTexture, Vec2};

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

/// 要輸出的 2D 面；封閉區域由核心依圖元算出。
#[derive(Clone, Debug)]
pub struct ExportFace {
    pub name: String,
    pub entities: Vec<SketchEntity>,
    /// 有內孔的面用輪廓判斷哪些區域要填滿。
    pub contours: Option<Vec<Vec<Vec2>>>,
}
