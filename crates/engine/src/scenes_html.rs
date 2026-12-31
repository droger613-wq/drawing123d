//! 好幾個場景放進同一份離線 HTML：每個場景各做一份 GLB，再交給 `geom::viewer_scenes` 去掉重複的。

use crate::anim_export::{HtmlOpts, scene_glb};
use geom::figure::Script;
use geom::interact::PlayData;
use geom::glb::{GlbAnimation, GlbSceneNode};
use geom::viewer_html::viewer_html_scenes;
use geom::viewer_scenes::ViewerScene;
use geom::{ExportFace, ExportItem};
use kernel_api::GeometryKernel;
use serde_json::Value;

/// 一個場景的內容，由 `Doc::scenes_export_plan` 規劃。
#[derive(Clone, Debug)]
pub struct HtmlScene {
    pub id: String,
    pub name: String,
    pub meshes: Vec<ExportItem>,
    pub faces: Vec<ExportFace>,
    pub nodes: Vec<GlbSceneNode>,
    pub animations: Vec<GlbAnimation>,
    pub interact: Option<Value>,
    pub camera: Option<Value>,
    pub entries: Vec<Value>,
    /// 解說裡人物的演出。
    pub acts: Option<Script>,
    /// Bevy 專案用的節點與積木，由 `Doc::play_data` 產生；HTML 用 `interact`。
    pub play: Option<PlayData>,
}

#[derive(Clone, Debug)]
pub struct HtmlScenes {
    pub list: Vec<HtmlScene>,
    /// 從第幾個開始。
    pub start: usize,
    /// 解說步驟，跨場景。
    pub guide: Option<Value>,
}

pub(crate) fn scenes_html<K: GeometryKernel + ?Sized>(
    kernel: &mut K,
    html: &HtmlOpts,
    scenes: &HtmlScenes,
    linear: f64,
) -> Result<Vec<u8>, String> {
    let glbs = (scenes.list.iter())
        .map(|s| scene_glb(kernel, &s.meshes, &s.nodes, &s.animations, linear, &s.faces, s.acts.as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    let clips: Vec<Vec<Value>> = scenes.list.iter().map(|s| s.animations.iter().map(|a| a.extras.clone()).collect()).collect();
    let list: Vec<ViewerScene<'_>> = (scenes.list.iter())
        .zip(&glbs)
        .zip(&clips)
        .map(|((s, (glb, acts)), clips)| ViewerScene {
            id: &s.id,
            name: &s.name,
            glb,
            clips,
            interact: s.interact.as_ref(),
            camera: s.camera.as_ref(),
            entries: &s.entries,
            acts: acts.as_ref(),
        })
        .collect();
    Ok(viewer_html_scenes(&html.title, html.lang, html.style, &list, scenes.start, scenes.guide.as_ref()).into_bytes())
}
