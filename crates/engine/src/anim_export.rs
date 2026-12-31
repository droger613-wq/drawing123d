//! 含動畫的 GLB／離線 HTML 匯出（0.32.0，規劃 6.1）：依文件層給的節點
//! 階層與關鍵影格，三角化每個不重複的網格後交給 `geom::glb::write_glb_scene`。
//! 桌面、網頁（背景工作）與 CLI／MCP 共用這一份。

use geom::figure::{Bounds, Script};
use geom::glb::{GlbAnimation, GlbItem, GlbSceneNode, write_glb_figures};
use geom::bevy_project::BevyPart;
use crate::bevy_scenes::bevy_scenes;
use crate::scenes_html::{HtmlScenes, scenes_html};
use geom::viewer_html::{ViewerLang, ViewerParts, ViewerStyle, viewer_html};
use geom::import2d::in_face;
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
    /// 有值時把 `scenes` 包成 Bevy 專案的 zip，不是 HTML。
    pub bevy: Option<BevyOpts>,
    /// 有值時放進好幾個場景；上面的 `clips`、`interact`、`camera`、`guide`、`acts`、`faces` 與另外給的網格都不用。Bevy 專案一定有。
    pub scenes: Option<HtmlScenes>,
}

/// Bevy 專案另外要的東西。
#[derive(Clone, Debug)]
pub struct BevyOpts {
    pub part: BevyPart,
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

/// 三角化好的網格與面。
pub(crate) struct Shapes {
    tris: Vec<Vec<f32>>,
    uv: Vec<Option<Vec<f32>>>,
    colors: Vec<String>,
}

impl Shapes {
    pub(crate) fn new<K: GeometryKernel + ?Sized>(
        kernel: &mut K,
        meshes: &[ExportItem],
        faces: &[ExportFace],
        linear: f64,
    ) -> Result<Self, String> {
        let mut out = Self { tris: Vec::new(), uv: Vec::new(), colors: Vec::new() };
        for item in meshes {
            let (tris, uv) = match geom::glb::mesh_uv_soup(item) {
                Some((tris, uv)) => (tris, Some(uv)),
                None => (kernel.export_stl(&export_pairs(std::slice::from_ref(item)), linear)?, None),
            };
            out.tris.push(tris);
            out.uv.push(uv);
            out.colors.push(item.effective_color());
        }
        for face in faces {
            out.tris.push(face_tris(kernel, face)?);
        }
        Ok(out)
    }

    /// 每個網格的外框，面接在後面。
    pub(crate) fn boxes(&self) -> Vec<Option<Bounds>> {
        self.tris.iter().map(|t| bounds(t)).collect()
    }

    pub(crate) fn items<'a>(&'a self, meshes: &'a [ExportItem], faces: &'a [ExportFace]) -> Vec<GlbItem<'a>> {
        let solid = |(i, item): (usize, &'a ExportItem)| GlbItem {
            tris: &self.tris[i],
            name: &item.name,
            color: &self.colors[i],
            mat: item.mat.as_ref(),
            custom: item.custom.as_ref(),
            double_sided: matches!(&item.geom, Geom::Nurbs { capped: false, .. }),
            uv: self.uv[i].as_deref(),
            textures: &item.textures,
        };
        let flat = |(i, face): (usize, &'a ExportFace)| GlbItem {
            tris: &self.tris[meshes.len() + i],
            name: &face.name,
            color: FACE_COLOR,
            mat: None,
            custom: None,
            double_sided: true,
            uv: None,
            textures: &[],
        };
        meshes.iter().enumerate().map(solid).chain(faces.iter().enumerate().map(flat)).collect()
    }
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
    let shapes = Shapes::new(kernel, meshes, faces, linear)?;
    let items = shapes.items(meshes, faces);
    let Some(script) = acts else {
        return Ok((write_glb_figures(&items, nodes, animations, &[], &[0], None)?, None));
    };
    let (shows, list) = script.bake(nodes, &shapes.boxes());
    let all: Vec<GlbAnimation> = animations.iter().cloned().chain(shows).collect();
    Ok((write_glb_figures(&items, nodes, &all, &script.skins, &[0], None)?, Some(list)))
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
        return match &h.bevy {
            Some(bevy) => bevy_scenes(kernel, h, bevy, scenes, linear),
            None => scenes_html(kernel, h, scenes, linear),
        };
    }
    let faces = html.map_or(&[][..], |h| h.faces.as_slice());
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
