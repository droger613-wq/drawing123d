//! 含動畫的 GLB／離線 HTML 匯出（0.32.0，規劃 6.1）：依文件層給的節點
//! 階層與關鍵影格，三角化每個不重複的網格後交給 `geom::glb::write_glb_scene`。
//! 桌面、網頁（背景工作）與 CLI／MCP 共用這一份。

use geom::glb::{GlbAnimation, GlbItem, GlbSceneNode, write_glb_scene};
use geom::viewer_html::{ViewerLang, ViewerStyle, viewer_html};
use geom::{ExportItem, Geom, export_pairs};
use kernel_api::GeometryKernel;
use serde_json::Value;

/// 匯出 HTML 時的附加設定。
#[derive(Clone, Debug)]
pub struct HtmlOpts {
    pub title: String,
    pub lang: ViewerLang,
    /// 一般模式／渲染樣式（0.33.5）。
    pub style: ViewerStyle,
    /// 依 `animations` 順序的各段附加資料。
    pub clips: Vec<Value>,
    /// 互動節點的資料，有值時可在瀏覽器直接拖動物件。
    pub interact: Option<Value>,
}

/// 三角化網格（各零件自己的座標系）並寫出含階層與動畫的 GLB。
pub fn scene_glb<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    meshes: &[ExportItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    linear: f64,
) -> Result<Vec<u8>, String> {
    let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(meshes.len());
    let mut uv_list: Vec<Option<Vec<f32>>> = Vec::with_capacity(meshes.len());
    for item in meshes {
        if let Some((tris, uv)) = geom::glb::mesh_uv_soup(item) {
            tris_list.push(tris);
            uv_list.push(Some(uv));
        } else {
            tris_list.push(kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear)?);
            uv_list.push(None);
        }
    }
    let colors: Vec<String> = meshes.iter().map(|i| i.effective_color()).collect();
    let items: Vec<GlbItem<'_>> = meshes
        .iter()
        .zip(&tris_list)
        .zip(&uv_list)
        .zip(&colors)
        .map(|(((item, tris), uv), color)| GlbItem {
            tris,
            name: &item.name,
            color: color.as_str(),
            mat: item.mat.as_ref(),
            custom: item.custom.as_ref(),
            double_sided: matches!(&item.geom, Geom::Nurbs { capped: false, .. }),
            uv: uv.as_deref(),
            textures: &item.textures,
        })
        .collect();
    write_glb_scene(&items, nodes, animations, None)
}

/// 同 [`scene_glb`]，`html` 有值時包成離線單檔 HTML。
pub fn scene_export<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    meshes: &[ExportItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    linear: f64,
    html: Option<&HtmlOpts>,
) -> Result<Vec<u8>, String> {
    let glb = scene_glb(kernel, meshes, nodes, animations, linear)?;
    Ok(match html {
        Some(h) => viewer_html(&glb, &h.title, h.lang, h.style, &h.clips, h.interact.as_ref()).into_bytes(),
        None => glb,
    })
}
