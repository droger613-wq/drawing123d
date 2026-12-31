//! 含動畫的 GLB／離線 HTML 匯出（0.32.0，規劃 6.1）：依文件層給的節點
//! 階層與關鍵影格，三角化每個不重複的網格後交給 `geom::glb::write_glb_scene`。
//! 桌面、網頁（背景工作）與 CLI／MCP 共用這一份。

use geom::figure::{Bounds, Script};
use geom::glb::{GlbAnimation, GlbItem, GlbSceneNode, write_glb_figures};
use geom::bevy_project::{BevyInput, BevyPart, bevy_project, named};
use crate::scenes_html::{HtmlScenes, scenes_html};
use geom::viewer_html::{ViewerLang, ViewerParts, ViewerStyle, viewer_html};
use geom::import2d::in_face;
use geom::interact::PlayData;
use geom::{ExportFace, ExportItem, Geom, export_pairs};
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
    /// 開場鏡頭與玩家的操作限制。
    pub camera: Option<Value>,
    /// 解說步驟。
    pub guide: Option<Value>,
    /// 解說裡人物的演出。
    pub acts: Option<Script>,
    /// 2D 面；`nodes` 的網格編號接在 `meshes` 後面。
    pub faces: Vec<ExportFace>,
    /// 有值時包成 Bevy 專案的 zip，不是 HTML。
    pub bevy: Option<BevyOpts>,
    /// 有值時放進好幾個場景；上面的 `clips`、`interact`、`camera`、`guide`、`acts`、`faces` 與另外給的網格都不用。
    pub scenes: Option<HtmlScenes>,
}

/// Bevy 專案另外要的東西。
#[derive(Clone, Debug)]
pub struct BevyOpts {
    pub part: BevyPart,
    /// 節點與積木，由 `Doc::play_data` 產生。
    pub play: Option<PlayData>,
    /// 原來的專案檔，放進去讓人找得回來。
    pub source: String,
}

/// 2D 面的顏色，接近程式裡的填色。
const FACE_COLOR: &str = "#8fbfee";

/// 2D 面的三角形（局部座標，z = 0），填滿的區域和程式畫面相同。
fn face_tris<K: GeometryKernel + ?Sized>(kernel: &mut K, face: &ExportFace) -> Result<Vec<f32>, String> {
    let regions = kernel.sketch_regions(&face.entities)?;
    Ok(regions
        .iter()
        .filter(|r| face.contours.as_ref().is_none_or(|c| in_face(c, r.point)))
        .flat_map(|r| r.tris.chunks_exact(2))
        .flat_map(|p| [p[0], p[1], 0.0])
        .collect())
}

/// 三角形的外框。
fn bounds(tris: &[f32]) -> Option<Bounds> {
    let grow = |(lo, hi): Bounds, p: &[f32]| {
        (std::array::from_fn(|k| lo[k].min(p[k].into())), std::array::from_fn(|k| hi[k].max(p[k].into())))
    };
    (tris.len() >= 3).then(|| tris.chunks_exact(3).fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), grow))
}

/// 三角化網格（各零件自己的座標系）並寫出含階層與動畫的 GLB。
/// 有 `acts` 時把人物的演出排進動畫，另外回傳檢視器挑演法用的清單。
pub fn scene_glb<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    meshes: &[ExportItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    linear: f64,
    faces: &[ExportFace],
    acts: Option<&Script>,
) -> Result<(Vec<u8>, Option<Value>), String> {
    let face_list = faces.iter().map(|f| face_tris(kernel, f)).collect::<Result<Vec<_>, _>>()?;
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
        .chain(faces.iter().zip(&face_list).map(|(face, tris)| GlbItem {
            tris,
            name: &face.name,
            color: FACE_COLOR,
            mat: None,
            custom: None,
            double_sided: true,
            uv: None,
            textures: &[],
        }))
        .collect();
    let Some(script) = acts else {
        return Ok((write_glb_figures(&items, nodes, animations, &[], None)?, None));
    };
    let boxes: Vec<Option<Bounds>> = tris_list.iter().chain(&face_list).map(|t| bounds(t)).collect();
    let (shows, list) = script.bake(nodes, &boxes);
    let all: Vec<GlbAnimation> = animations.iter().cloned().chain(shows).collect();
    Ok((write_glb_figures(&items, nodes, &all, &script.skins, None)?, Some(list)))
}

/// 同 [`scene_glb`]，`html` 有值時包成離線單檔 HTML 或 Bevy 專案。
pub fn scene_export<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    meshes: &[ExportItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    linear: f64,
    html: Option<&HtmlOpts>,
) -> Result<Vec<u8>, String> {
    if let Some((h, scenes)) = html.and_then(|h| Some((h, h.scenes.as_ref()?))) {
        return scenes_html(kernel, h, scenes, linear);
    }
    let faces = html.map_or(&[][..], |h| h.faces.as_slice());
    if let Some((h, bevy)) = html.and_then(|h| Some((h, h.bevy.as_ref()?))) {
        let glb = scene_glb(kernel, meshes, &named(nodes), animations, linear, faces, None)?.0;
        return bevy_project(&BevyInput {
            glb: &glb,
            title: &h.title,
            lang: h.lang,
            part: bevy.part,
            clips: animations,
            camera: h.camera.as_ref(),
            play: bevy.play.as_ref(),
            source: &bevy.source,
        });
    }
    let (glb, acts) = scene_glb(kernel, meshes, nodes, animations, linear, faces, html.and_then(|h| h.acts.as_ref()))?;
    Ok(match html {
        Some(h) => {
            let parts = ViewerParts {
                clips: &h.clips,
                interact: h.interact.as_ref(),
                camera: h.camera.as_ref(),
                guide: h.guide.as_ref(),
                acts: acts.as_ref(),
            };
            viewer_html(&glb, &h.title, h.lang, h.style, parts).into_bytes()
        }
        None => glb,
    })
}
