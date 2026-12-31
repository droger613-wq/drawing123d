//! 好幾個場景匯出成一份 HTML。物理資料在這裡補上，桌面版也用同一個 [`html_scenes`]。

use crate::args::ExportArgs;
use crate::export::html_content;
use crate::physics::viewer::attach_physics;
use crate::{Api, ApiError, ApiResult, Code, project};
use doc::Doc;
use doc::anim_export::{AnimExportPlan, Interactive};
use doc::scenes_export::{ScenePlan, ScenesChoice, ScenesPlan};
use drawing123d_engine::anim_export::{HtmlOpts, scene_export};
use drawing123d_engine::scenes_html::{HtmlScene, HtmlScenes};
use geom::anim::bake::BakeOpts;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use kernel_api::GeometryKernel;
use serde_json::{Value, json};
use std::path::Path;

/// 規劃 → 要寫進 HTML 的內容。凹的物件要拆解，可能要幾秒。
pub fn html_scenes<K: GeometryKernel>(kernel: &mut K, plan: ScenesPlan) -> Result<HtmlScenes, ApiError> {
    let list = plan.scenes.into_iter().map(|s| html_scene(kernel, s)).collect::<Result<Vec<_>, _>>()?;
    Ok(HtmlScenes { list, start: plan.start, guide: plan.guide })
}

fn html_scene<K: GeometryKernel>(kernel: &mut K, scene: ScenePlan) -> Result<HtmlScene, ApiError> {
    let ScenePlan { id, name, mut plan, entries, doc } = scene;
    if plan.physics && let Some(interact) = &mut plan.interact {
        attach_physics(&doc, kernel, interact)?;
    }
    Ok(HtmlScene {
        id,
        name,
        meshes: plan.meshes,
        faces: plan.faces,
        nodes: plan.nodes,
        animations: plan.animations,
        interact: plan.interact,
        camera: plan.camera,
        entries,
        acts: plan.acts,
    })
}

/// 只有場景的 HTML 設定；其他欄位是單一場景用的。
pub fn scenes_opts(title: String, lang: ViewerLang, style: ViewerStyle, scenes: HtmlScenes) -> HtmlOpts {
    let scenes = Some(scenes);
    HtmlOpts { title, lang, style, clips: Vec::new(), interact: None, camera: None, guide: None, acts: None, faces: Vec::new(), bevy: None, scenes }
}

/// 還沒取名的場景在檔案裡叫什麼。
pub fn unnamed_scene(lang: ViewerLang) -> &'static str {
    if lang == ViewerLang::ZhTw { doc::DEFAULT_SCENE_NAME } else { "Scene 1" }
}

/// 這次匯出要不要放全部場景。
pub(crate) fn all_scenes(a: &ExportArgs, ext: &str, doc: &Doc) -> Result<bool, ApiError> {
    let usage = |text: &str| Err(ApiError::new(Code::Usage, text));
    let picked = !a.ids.is_empty() || a.clips.iter().any(|c| c != "all");
    match a.scenes.as_deref() {
        Some("all") if picked => usage("--scenes all 會放進全部場景，不能再指定物件或段落"),
        Some("all") => Ok(true),
        Some("current") => Ok(false),
        Some(x) => Err(ApiError::new(Code::Usage, format!("不認得的場景「{x}」，可用：all、current"))),
        None => Ok(matches!(ext, "html" | "htm") && !picked && doc.scenes().list().len() > 1),
    }
}

/// `--include` 指定的內容，至少要有一個場景有。
fn content(a: &ExportArgs, doc: &Doc) -> Result<(bool, Interactive), ApiError> {
    let mut last = html_content(a, true, doc);
    if last.is_err() {
        last = doc.scene_docs().map(|d| html_content(a, true, &d)).find(Result::is_ok).unwrap_or(last);
    }
    let (clips, content) = last?;
    // 「全部」時照各場景自己有沒有會動的物件
    let physics = content.physics || matches!(a.include.as_deref(), None | Some("all"));
    Ok((clips, Interactive { physics, ..content }))
}

impl Api {
    pub(crate) fn export_scenes(
        &mut self,
        a: &ExportArgs,
        path: &Path,
        doc: &Doc,
        lang: ViewerLang,
        style: ViewerStyle,
    ) -> ApiResult {
        let linear = a.linear.unwrap_or(0.1);
        if !(linear > 0.0) {
            return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
        }
        let (clips, content) = content(a, doc)?;
        let sequence = a.sequence.then_some("全部段落接續");
        let choice = ScenesChoice { clips, sequence, content, unnamed: unnamed_scene(lang) };
        let plan = doc.scenes_export_plan(choice, &BakeOpts::default()).map_err(|e| ApiError::new(Code::Op, e))?;
        let empty = plan.empty.clone();
        let diags: Vec<Value> = plan.scenes.iter().flat_map(|s| &s.plan.diags).map(|d| json!(d)).collect();
        let scenes = html_scenes(&mut self.kernel, plan)?;
        let list: Vec<Value> = scenes.list.iter().map(scene_report).collect();
        let start = scenes.list[scenes.start].id.clone();
        let guide = scenes.guide.clone();
        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Drawing123D").to_owned();
        let html = scenes_opts(title, lang, style, scenes);
        let bytes = scene_export(&mut self.kernel, &[], &[], &[], linear, Some(&html)).map_err(|e| ApiError::new(Code::Kernel, e))?;
        project::write_atomic(path, &bytes)?;
        Ok(json!({
            "out": path.display().to_string(),
            "format": "html",
            "bytes": bytes.len(),
            "unit": "m",
            "scenes": list,
            "guide_steps": guide_steps(guide.as_ref()),
            "start": start,
            "empty_scenes": empty,
            "diagnostics": diags,
            "viewer": format!("three.js {}", geom::viewer_html::THREE_VERSION),
            "lang": if lang == ViewerLang::ZhTw { "zh-TW" } else { "en" },
            "style": style.code(),
        }))
    }
}

/// 只匯出目前的場景時要不要放解說；Bevy 專案還沒有解說。
pub(crate) fn with_guide(a: &ExportArgs, content: Interactive, bevy: bool) -> Result<bool, ApiError> {
    if bevy && a.include.as_deref() == Some("guide") {
        return Err(ApiError::new(Code::Usage, "Bevy 專案還不能放解說；請匯出 .html"));
    }
    Ok(content.guide && !bevy)
}

/// 目前場景的解說步驟。
pub(crate) fn current_guide(a: &ExportArgs, content: Interactive, doc: &Doc, plan: &mut AnimExportPlan) -> Result<Option<Value>, ApiError> {
    let guide = if content.guide { doc.guide_viewer(&mut [(doc.scenes().active(), plan)]) } else { None };
    if guide.is_none() && a.include.as_deref() == Some("guide") {
        return Err(ApiError::new(Code::Usage, "目前的場景沒有解說步驟；不要加 --scenes current 就會放進全部場景"));
    }
    Ok(guide)
}

/// 放進檔案的解說有幾步。
pub(crate) fn guide_steps(guide: Option<&Value>) -> usize {
    guide.and_then(|g| g["steps"].as_array()).map_or(0, Vec::len)
}

fn scene_report(s: &HtmlScene) -> Value {
    let has = |key: &str| s.interact.as_ref().is_some_and(|v| v.get(key).is_some());
    json!({
        "id": s.id,
        "name": s.name,
        "nodes": s.nodes.len(),
        "meshes": s.meshes.len() + s.faces.len(),
        "clips": s.animations.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        "interact_nodes": s.interact.as_ref().and_then(|v| v["nodes"].as_array()).map_or(0, Vec::len),
        "logic": has("logic"),
        "physics": has("physics"),
        "camera": s.camera.is_some(),
        "entries": s.entries.len(),
    })
}

#[cfg(test)]
#[path = "export_scenes_tests.rs"]
mod tests;
