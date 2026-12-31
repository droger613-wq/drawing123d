//! `export`：把文件裡的實體輸出成 STEP、STL、3MF、GLB，或把目前視角投影成 2D 的 SVG、DXF。

use crate::args::ExportArgs;
use crate::views::{view, VIEW_NAMES};
use crate::{project, Api, ApiError, ApiResult, Code};
use geom::sketch::sample_entity;
use geom::view2d::{format_view_dxf, format_view_svg, project_view_2d, ProjectOpts, ViewSketch, ViewSolid};
use geom::{export_pairs, referenced_textures, DisplayMesh, ExportItem, LengthUnit};
use doc::anim_export::Interactive;
use drawing123d_engine::anim_export::HtmlOpts;
use geom::bevy_project::BevyPart;
use geom::anim::bake::BakeOpts;
use geom::viewer_html::{ViewerLang, ViewerStyle};
use kernel_api::GeometryKernel;
use serde_json::{json, Map};

const EXTS: &[&str] = &["step", "stp", "stl", "3mf", "glb", "svg", "dxf", "html", "htm", "zip"];
/// 平行投影下相機距離不影響結果，取大一點避免近裁切。
const CAMERA_DISTANCE: f64 = 10_000.0;
/// 與 engine 的 `export_view_2d` 相同的 SVG 邊界（mm）。
const SVG_MARGIN_MM: f64 = 2.0;

impl Api {
    pub fn export(&mut self, a: &ExportArgs) -> ApiResult {
        let path = self.paths.output(&a.out, EXTS, a.force)?;
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let loaded = project::load(&self.paths, &a.file)?;
        let session = &loaded.session;

        let flat = session.doc.flatten(false);
        for id in &a.ids {
            if !flat.iter().any(|f| f.top_id == id.as_str() || f.id == id.as_str()) {
                return Err(ApiError::new(Code::NotFound, format!("找不到物件：{id}")));
            }
        }
        let picked = |top: &str, id: &str| a.ids.is_empty() || a.ids.iter().any(|s| s.as_str() == top || s.as_str() == id);
        let items: Vec<ExportItem> = flat
            .iter()
            .filter(|f| picked(f.top_id, f.id))
            .map(|f| {
                let custom = session.doc.resolve_custom(f.mat).cloned();
                let textures = referenced_textures(&session.doc.textures, custom.as_ref());
                ExportItem {
                    name: f.name.clone().into_owned(),
                    world: f.world.to_cols_array(),
                    geom: f.geom.clone().into_owned(),
                    color: f.color.clone().into_owned(),
                    mat: f.mat.cloned(),
                    custom,
                    textures,
                }
            })
            .collect();
        let pairs = export_pairs(&items);

        // 匯出單位：未指定時 STL/3MF 用 mm（切片軟體預期）、SVG/DXF 跟隨文件顯示單位
        let unit_arg = match &a.unit {
            Some(s) => Some(LengthUnit::from_code(s).ok_or_else(|| {
                ApiError::new(Code::Usage, format!("不認得的單位「{s}」，可用：mm、cm、m、km、in、ft、mi"))
            })?),
            None => None,
        };
        let mut extra = Map::new();
        let animated = matches!(ext.as_str(), "html" | "htm" | "zip") || (ext == "glb" && (!a.clips.is_empty() || a.sequence));
        if (!a.clips.is_empty() || a.sequence) && !animated {
            return Err(ApiError::new(Code::Usage, "--clip／--sequence 只用於 GLB、HTML 或 Bevy 專案匯出"));
        }
        if a.scenes.is_some() && !matches!(ext.as_str(), "html" | "htm" | "zip") {
            return Err(ApiError::new(Code::Usage, "--scenes 只用於 HTML 或 Bevy 專案匯出"));
        }
        if a.model_only && ext != "zip" {
            return Err(ApiError::new(Code::Usage, "--model-only 只用於 Bevy 專案（.zip）匯出"));
        }
        if animated {
            return self.export_animated(a, &path, &ext, &session.doc, &picked, unit_arg);
        }
        let bytes: Vec<u8> = match ext.as_str() {
            "step" | "stp" => self.export_step_bytes(&items, &pairs, unit_arg, &mut extra)?,
            "stl" => self.export_stl_bytes(a, &items, &pairs, unit_arg, &mut extra)?,
            "3mf" => self.export_3mf_bytes(a, &items, unit_arg, &mut extra)?,
            "glb" => self.export_glb_bytes(a, &items, unit_arg, &mut extra)?,
            "svg" | "dxf" => self.export_view2d_bytes(
                a,
                &ext,
                &session.doc,
                &items,
                &picked,
                unit_arg,
                &mut extra,
            )?,
            _ => return Err(ApiError::new(Code::Usage, "不支援的匯出格式")),
        };

        project::write_atomic(&path, &bytes)?;
        let mut out = json!({
            "out": path.display().to_string(),
            "format": ext,
            "bytes": bytes.len(),
            "objects": items.len(),
        });
        if let Some(obj) = out.as_object_mut() {
            obj.extend(extra);
        }
        Ok(out)
    }

    // 各格式分開成 method：單位宣告規則各不相同（STEP/3MF 維持 mm、
    // GLB 固定公尺、STL/SVG/DXF 可縮放），改單位規則只動該格式那支。
    fn export_step_bytes(
        &mut self,
        items: &[ExportItem],
        pairs: &[([f64; 16], geom::Geom)],
        unit_arg: Option<LengthUnit>,
        extra: &mut Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        // STEP 維持 mm 宣告（檔案內有單位宣告，讀取端自行換算）
        if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
            return Err(ApiError::new(
                Code::Usage,
                format!("STEP 匯出維持 mm 宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
            ));
        }
        extra.insert("unit".into(), json!("mm"));
        if items.is_empty() {
            return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
        }
        Ok(self.kernel.export_step(&pairs).map_err(|e| ApiError::new(Code::Kernel, e))?)
    }

    fn export_stl_bytes(
        &mut self,
        a: &ExportArgs,
        items: &[ExportItem],
        pairs: &[([f64; 16], geom::Geom)],
        unit_arg: Option<LengthUnit>,
        extra: &mut Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        if items.is_empty() {
            return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
        }
        let linear = a.linear.unwrap_or(0.1);
        if !(linear > 0.0) {
            return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
        }
        let tris = self.kernel.export_stl(&pairs, linear).map_err(|e| ApiError::new(Code::Kernel, e))?;
        let unit = unit_arg.unwrap_or(LengthUnit::Mm);
        extra.insert("unit".into(), json!(unit.code()));
        Ok(geom::stl::write_binary_stl_unit(&tris, unit))
    }

    fn export_3mf_bytes(
        &mut self,
        a: &ExportArgs,
        items: &[ExportItem],
        unit_arg: Option<LengthUnit>,
        extra: &mut Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        // 3MF 維持 mm 宣告（model unit="millimeter"，讀取端自行換算），比照 STEP
        if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
            return Err(ApiError::new(
                Code::Usage,
                format!("3MF 匯出維持 mm 宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
            ));
        }
        extra.insert("unit".into(), json!("mm"));
        if items.is_empty() {
            return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
        }
        let linear = a.linear.unwrap_or(0.1);
        if !(linear > 0.0) {
            return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
        }
        // 逐物件網格＋名稱＋實際顯示色（多物件 3MF，切片軟體可分辨）
        let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
        for item in items {
            let tris = self
                .kernel
                .export_stl(&export_pairs(std::slice::from_ref(item)), linear)
                .map_err(|e| ApiError::new(Code::Kernel, e))?;
            tris_list.push(tris);
        }
        let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
        let mf_items: Vec<geom::mesh3mf::ThreeMfItem<'_>> = items
            .iter()
            .zip(&tris_list)
            .zip(&colors)
            .map(|((item, tris), color)| geom::mesh3mf::ThreeMfItem {
                tris,
                name: &item.name,
                color: Some(color.as_str()),
            })
            .collect();
        Ok(geom::mesh3mf::write_3mf_items(&mf_items).map_err(|e| ApiError::new(Code::Op, e))?)
    }

    fn export_glb_bytes(
        &mut self,
        a: &ExportArgs,
        items: &[ExportItem],
        unit_arg: Option<LengthUnit>,
        extra: &mut Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        // GLB 固定公尺 Y-up（glTF 規格），比照 STEP/3MF：非 mm --unit 報錯
        if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
            return Err(ApiError::new(
                Code::Usage,
                format!("GLB 匯出固定公尺宣告，不支援 --unit {}；請省略 --unit 或改用 stl/svg/dxf", u.code()),
            ));
        }
        extra.insert("unit".into(), json!("m"));
        if items.is_empty() {
            return Err(ApiError::new(Code::Op, "沒有可以輸出的實體"));
        }
        let linear = a.linear.unwrap_or(0.1);
        if !(linear > 0.0) {
            return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
        }
        // 逐物件網格＋名稱＋PBR 材質（顏色/金屬度/粗糙度/透明度/清漆）
        let mut tris_list: Vec<Vec<f32>> = Vec::with_capacity(items.len());
        let mut uv_list: Vec<Option<Vec<f32>>> = Vec::with_capacity(items.len());
        for item in items {
            // 含 UV 的網格走 soup＋UV 路徑保留 TEXCOORD_0，其餘走 kernel
            if let Some((tris, uv)) = geom::glb::mesh_uv_soup(item) {
                tris_list.push(tris);
                uv_list.push(Some(uv));
            } else {
                let tris = self
                    .kernel
                    .export_stl(&export_pairs(std::slice::from_ref(item)), linear)
                    .map_err(|e| ApiError::new(Code::Kernel, e))?;
                tris_list.push(tris);
                uv_list.push(None);
            }
        }
        let colors: Vec<String> = items.iter().map(|i| i.effective_color()).collect();
        let glb_items: Vec<geom::glb::GlbItem<'_>> = items
            .iter()
            .zip(&tris_list)
            .zip(&uv_list)
            .zip(&colors)
            .map(|(((item, tris), uv), color)| geom::glb::GlbItem {
                tris,
                name: &item.name,
                color: color.as_str(),
                mat: item.mat.as_ref(),
                custom: item.custom.as_ref(),
                double_sided: matches!(&item.geom, geom::Geom::Nurbs { capped: false, .. }),
                uv: uv.as_deref(),
                textures: &item.textures,
            })
            .collect();
        Ok(geom::glb::write_glb(&glb_items).map_err(|e| ApiError::new(Code::Op, e))?)
    }

    #[allow(clippy::too_many_arguments)]
    fn export_view2d_bytes(
        &mut self,
        a: &ExportArgs,
        ext: &str,
        doc: &doc::Doc,
        items: &[ExportItem],
        picked: &dyn Fn(&str, &str) -> bool,
        unit_arg: Option<LengthUnit>,
        extra: &mut Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        let name = a.view.as_deref().unwrap_or("front");
        let (dir, up) = view(name).ok_or_else(|| {
            ApiError::new(Code::Usage, format!("不認得的視圖「{name}」，可用：{}", VIEW_NAMES.join("、")))
        })?;
        let mut meshes: Vec<(DisplayMesh, [f64; 16])> = Vec::with_capacity(items.len());
        for item in items {
            let out = self.kernel.mesh(&item.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
            meshes.push((out.mesh, item.world));
        }
        let solids: Vec<ViewSolid> = meshes.iter().map(|(mesh, world)| ViewSolid { mesh, world: *world }).collect();
        let sketches: Vec<ViewSketch> = doc
            .sketches(false)
            .into_iter()
            .filter(|s| picked(s.top_id, s.node.id.as_str()))
            .filter_map(|s| {
                // 2D 面用輪廓並把第一點接回結尾；一般草圖取樣每個實體
                let polylines: Vec<Vec<geom::Vec2>> = match &s.node.face_contours {
                    Some(cs) => cs
                        .iter()
                        .filter(|c| c.len() >= 2)
                        .map(|c| c.iter().copied().chain(std::iter::once(c[0])).collect())
                        .collect(),
                    None => s.node.entities.iter().map(|e| sample_entity(e, 64)).filter(|p| p.len() >= 2).collect(),
                };
                (!polylines.is_empty()).then(|| ViewSketch { polylines, world: s.world.to_cols_array() })
            })
            .collect();
        if solids.is_empty() && sketches.is_empty() {
            return Err(ApiError::new(Code::Op, "沒有可以輸出的實體或草圖"));
        }
        let cam_pos = [dir[0] * CAMERA_DISTANCE, dir[1] * CAMERA_DISTANCE, dir[2] * CAMERA_DISTANCE];
        let p = project_view_2d(
            &solids,
            &sketches,
            cam_pos,
            [0.0, 0.0, 0.0],
            up,
            ProjectOpts { perspective: Some(false), ..Default::default() },
        );
        if p.is_empty() {
            return Err(ApiError::new(Code::Op, "目前視角沒有可投影的線段"));
        }
        extra.insert("size_mm".into(), json!(p.size));
        let unit = unit_arg.unwrap_or(doc.display_unit);
        // SVG 後綴只支援 mm/cm/in，不支援時退回 mm 並在結果標明
        let effective = if ext == "svg" && !unit.svg_supported() { LengthUnit::Mm } else { unit };
        extra.insert("unit".into(), json!(effective.code()));
        let text = if ext == "svg" { format_view_svg(&p, SVG_MARGIN_MM, unit) } else { format_view_dxf(&p, unit) };
        Ok(text.into_bytes())
    }

}

impl Api {
    /// 含階層與動畫的 GLB，或離線單檔 HTML（0.32.0，規劃 6.1）。
    fn export_animated(
        &mut self,
        a: &ExportArgs,
        path: &std::path::Path,
        ext: &str,
        doc: &doc::Doc,
        picked: &dyn Fn(&str, &str) -> bool,
        unit_arg: Option<LengthUnit>,
    ) -> ApiResult {
        if let Some(u) = unit_arg.filter(|u| !u.is_mm()) {
            return Err(ApiError::new(
                Code::Usage,
                format!("GLB／HTML 匯出固定公尺宣告，不支援 --unit {}；請省略 --unit", u.code()),
            ));
        }
        let html = ext != "glb";
        let bevy = ext == "zip";
        let lang = viewer_lang(a, html)?;
        let style = viewer_style(a, html && !bevy)?;
        let opts = crate::export_scenes::bevy_opts(a, ext, doc)?;
        if crate::export_scenes::all_scenes(a, ext, doc)? {
            return self.export_scenes(a, path, doc, lang, style, opts);
        }
        let (with_clips, content) = html_content(a, html, doc)?;
        let clip_ids: Vec<String> = if !with_clips {
            Vec::new()
        } else if (html && a.clips.is_empty()) || a.clips.iter().any(|c| c == "all") {
            doc.anim_clips.iter().map(|c| c.id.clone()).collect()
        } else {
            a.clips.clone()
        };
        // 全部段落接續匯出（0.38.1）：選取段落依清單順序合併成一段，
        // 跳過 0 秒空段落，匯出只含一條接續動畫。
        let merged_doc;
        let (doc, clip_ids) = if a.sequence && with_clips {
            let selected: Vec<geom::anim::AnimClip> = doc
                .anim_clips
                .iter()
                .filter(|c| clip_ids.iter().any(|id| id == &c.id || id == &c.name))
                .cloned()
                .collect();
            if selected.len() != clip_ids.len() {
                let missing = clip_ids
                    .iter()
                    .find(|id| !doc.anim_clips.iter().any(|c| &c.id == *id || &c.name == *id))
                    .cloned()
                    .unwrap_or_default();
                return Err(ApiError::new(
                    Code::NotFound,
                    format!("找不到動畫段落：{missing}"),
                ));
            }
            let merged = geom::anim::timing::merge_clips_sequential(
                &selected,
                "sequence",
                "全部段落接續",
            )
            .ok_or_else(|| {
                ApiError::new(Code::Usage, "沒有可接續匯出的段落（全部是 0 秒空段落）")
            })?;
            let mut d = doc.clone();
            d.anim_clips.push(merged);
            merged_doc = d;
            (&merged_doc, vec!["sequence".to_owned()])
        } else {
            (doc, clip_ids)
        };
        let linear = a.linear.unwrap_or(0.1);
        if !(linear > 0.0) {
            return Err(ApiError::new(Code::Usage, "--linear 必須大於 0"));
        }
        let mut plan = doc.scene_export_plan(&clip_ids, picked, &BakeOpts::default(), content).map_err(|e| {
            let code = if e.starts_with("找不到動畫段落") { Code::NotFound } else { Code::Op };
            ApiError::new(code, e)
        })?;
        if !bevy && plan.physics && let Some(interact) = &mut plan.interact {
            crate::physics::viewer::attach_physics(doc, &mut self.kernel, interact)?;
        }
        let guide = crate::export_scenes::current_guide(a, content, doc, &mut plan)?;
        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Drawing123D").to_owned();
        let scenes = if bevy {
            let one = doc.one_scene_plan(plan.clone(), content, guide.clone(), crate::export_scenes::unnamed_scene(lang));
            Some(crate::export_scenes::html_scenes(&mut self.kernel, one, true)?)
        } else {
            None
        };
        let play = scenes.as_ref().and_then(|s| s.list[0].play.clone());
        let html_opts = html.then(|| HtmlOpts {
            title,
            lang,
            style,
            clips: plan.animations.iter().map(|x| x.extras.clone()).collect(),
            interact: plan.interact.clone(),
            faces: plan.faces.clone(),
            camera: plan.camera.clone(),
            guide: guide.clone(),
            acts: plan.acts.clone(),
            bevy: opts.clone(),
            scenes,
        });
        let bytes = drawing123d_engine::anim_export::scene_export(
            &mut self.kernel,
            &plan.meshes,
            &plan.nodes,
            &plan.animations,
            linear,
            html_opts.as_ref(),
        )
        .map_err(|e| ApiError::new(Code::Kernel, e))?;
        project::write_atomic(path, &bytes)?;
        let clips: Vec<serde_json::Value> = plan
            .clips
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "name": c.name,
                    "length": c.source_length,
                    "export_length": c.length,
                    "loop_mode": c.loop_mode,
                    "keys": c.keys,
                    "skipped": c.skipped,
                })
            })
            .collect();
        let mut out = json!({
            "out": path.display().to_string(),
            "format": ext,
            "bytes": bytes.len(),
            "unit": "m",
            "nodes": plan.nodes.len(),
            "meshes": plan.meshes.len() + plan.faces.len(),
            "clips": clips,
            "diagnostics": plan.diags,
        });
        if let Some(obj) = out.as_object_mut().filter(|_| html) {
            obj.insert("guide_steps".into(), json!(crate::export_scenes::guide_steps(guide.as_ref())));
        }
        if let (Some(bevy), Some(obj)) = (&opts, out.as_object_mut()) {
            obj.insert("format".into(), json!("bevy"));
            obj.insert("model_only".into(), json!(bevy.part == BevyPart::Model));
            obj.insert("camera".into(), json!(plan.camera.is_some()));
            let nodes = play.as_ref().map_or(0, |p| p.setup.nodes.len());
            obj.insert("interact_nodes".into(), json!(nodes));
            obj.insert("logic".into(), json!(play.as_ref().is_some_and(|p| p.logic.is_some())));
            obj.insert("physics".into(), json!(play.as_ref().is_some_and(|p| p.physics.is_some())));
        } else if html && let Some(obj) = out.as_object_mut() {
            obj.insert("viewer".into(), json!(format!("three.js {}", geom::viewer_html::THREE_VERSION)));
            obj.insert("lang".into(), json!(if lang == ViewerLang::ZhTw { "zh-TW" } else { "en" }));
            obj.insert("style".into(), json!(style.code()));
            let nodes = plan.interact.as_ref().and_then(|v| v["nodes"].as_array()).map_or(0, Vec::len);
            obj.insert("interact_nodes".into(), json!(nodes));
            let logic = plan.interact.as_ref().is_some_and(|v| v.get("logic").is_some());
            obj.insert("logic".into(), json!(logic));
            let physics = plan.interact.as_ref().is_some_and(|v| v.get("physics").is_some());
            obj.insert("physics".into(), json!(physics));
            obj.insert("camera".into(), json!(plan.camera.is_some()));
        }
        Ok(out)
    }
}

fn viewer_lang(a: &ExportArgs, allowed: bool) -> Result<ViewerLang, ApiError> {
    if a.lang.is_some() && !allowed {
        return Err(ApiError::new(Code::Usage, "--lang 只用於 HTML 或 Bevy 專案匯出"));
    }
    match a.lang.as_deref() {
        None => Ok(ViewerLang::ZhTw),
        Some(l) if l.eq_ignore_ascii_case("zh-tw") || l.eq_ignore_ascii_case("zh") => Ok(ViewerLang::ZhTw),
        Some(l) if l.eq_ignore_ascii_case("en") => Ok(ViewerLang::En),
        Some(l) => Err(ApiError::new(Code::Usage, format!("不認得的語言「{l}」，可用：zh-TW、en"))),
    }
}

fn viewer_style(a: &ExportArgs, allowed: bool) -> Result<ViewerStyle, ApiError> {
    let Some(s) = a.style.as_deref() else { return Ok(ViewerStyle::Render) };
    let style = ViewerStyle::from_code(s)
        .ok_or_else(|| ApiError::new(Code::Usage, format!("不認得的匯出樣式「{s}」，可用：normal、render")))?;
    if !allowed {
        return Err(ApiError::new(Code::Usage, "--style 只用於 HTML 匯出"));
    }
    Ok(style)
}

/// HTML 與 Bevy 專案要不要放動畫段落，以及放哪些互動內容；其他格式只有動畫。
pub(crate) fn html_content(a: &ExportArgs, html: bool, doc: &doc::Doc) -> Result<(bool, Interactive), ApiError> {
    let only = Interactive::default();
    let bevy = a.out.to_lowercase().ends_with(".zip");
    if a.include.is_some() && !html {
        return Err(ApiError::new(Code::Usage, "--include 只用於 HTML 與 Bevy 匯出"));
    }
    match a.include.as_deref() {
        None | Some("all") => Ok((true, Interactive { nodes: html, logic: html, physics: html && doc.physics_moves(), camera: html, guide: html, motions: bevy })),
        Some("animation") => Ok((true, only)),
        Some(x @ ("interact" | "logic" | "physics" | "camera" | "guide" | "figures")) if !a.clips.is_empty() || a.sequence => {
            Err(ApiError::new(Code::Usage, format!("--include {x} 不含動畫，不能再指定段落")))
        }
        Some("interact") => Ok((false, Interactive { nodes: true, ..only })),
        Some("logic") => Ok((false, Interactive { logic: true, ..only })),
        Some("physics") if !doc.physics_moves() => {
            Err(ApiError::new(Code::Usage, "沒有會動的物理物件；先把物件的物理角色設成動態或碰撞後動態"))
        }
        Some("physics") => Ok((false, Interactive { physics: true, ..only })),
        Some("camera") if doc.interact.camera.is_empty() => {
            Err(ApiError::new(Code::Usage, "沒有鏡頭設定；先用 interact_camera_set 加上鏡頭"))
        }
        Some("camera") => Ok((false, Interactive { camera: true, ..only })),
        Some("guide") if doc.guide.is_empty() => Err(ApiError::new(Code::Usage, "沒有解說步驟；先用 guide_set 加上步驟")),
        Some("guide") => Ok((false, Interactive { guide: true, ..only })),
        Some("figures") if !bevy => {
            Err(ApiError::new(Code::Usage, "--include figures 只用於 Bevy 專案（.zip）匯出"))
        }
        Some("figures") if !doc.has_motions() => Err(ApiError::new(Code::Usage, "沒有可以播放動作的人物")),
        Some("figures") => Ok((false, Interactive { motions: true, ..only })),
        Some(x) => Err(ApiError::new(Code::Usage, format!("不認得的內容「{x}」，可用：all、animation、interact、logic、physics、camera、guide、figures"))),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::args::{ExportArgs, RunArgs};
    use crate::{project, test_dir, Api, ApiResult, Code, Paths};
    use serde_json::json;
    use std::path::Path;

    /// 10 × 20 × 30 的方塊專案（X、Y、Z 方向的寬、深、高）。
    fn box_project(dir: &Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let ops = vec![json!({"op": "add_prim", "kind": "box", "params": {"w": 10, "d": 20, "h": 30}})];
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("box.d123".into()), ..Default::default() }).unwrap();
    }

    fn export(dir: &Path, out: &str, view: Option<&str>) -> ApiResult {
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        api.export(&ExportArgs { file: "box.d123".into(), out: out.into(), view: view.map(str::to_owned), ..Default::default() })
    }

    #[test]
    fn 匯出_step_開頭是_iso_標頭() {
        let dir = test_dir("export-step");
        box_project(&dir);
        export(&dir, "a.step", None).unwrap();
        let text = std::fs::read_to_string(dir.join("a.step")).unwrap();
        assert!(text.starts_with("ISO-10303-21"), "開頭：{}", &text[..text.len().min(20)]);
        // STEP 維持 mm 宣告（SI milli metre），不跟隨顯示/匯出單位
        assert!(text.contains("MILLI"), "STEP 應宣告 mm 單位");
    }

    #[test]
    fn 匯出_stl_讀回_12_個三角形() {
        let dir = test_dir("export-stl");
        box_project(&dir);
        export(&dir, "a.stl", None).unwrap();
        let bytes = std::fs::read(dir.join("a.stl")).unwrap();
        let tris = geom::stl::parse_stl_any(&bytes).unwrap();
        assert_eq!(tris.len(), 12 * 9);
    }

    #[test]
    fn svg_三個視圖的尺寸正確() {
        let dir = test_dir("export-svg-views");
        box_project(&dir);
        for (view, expect) in [("front", [10.0, 30.0]), ("top", [10.0, 20.0]), ("right", [20.0, 30.0])] {
            let v = export(&dir, &format!("{view}.svg"), Some(view)).unwrap();
            let size = v["size_mm"].as_array().unwrap();
            for i in 0..2 {
                let got = size[i].as_f64().unwrap();
                assert!((got - expect[i]).abs() < 0.5, "{view} 第 {i} 軸應約 {}，實際 {got}", expect[i]);
            }
        }
    }

    #[test]
    fn dxf_含有線段實體() {
        let dir = test_dir("export-dxf");
        box_project(&dir);
        export(&dir, "a.dxf", None).unwrap();
        let text = std::fs::read_to_string(dir.join("a.dxf")).unwrap();
        assert!(text.contains("LINE") || text.contains("POLYLINE"));
    }

    #[test]
    fn 匯出單位_stl_縮放_step_非_mm_報錯_svg_退回() {
        let dir = test_dir("export-unit");
        box_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let run = |api: &mut Api, out: &str, unit: &str| {
            api.export(&ExportArgs { file: "box.d123".into(), out: out.into(), unit: Some(unit.into()), ..Default::default() })
        };
        // STL 以 m 匯出：10mm 邊跨度應為 0.01（box XY 置中，x 為 -5..5mm）
        let v = run(&mut api, "m.stl", "m").unwrap();
        assert_eq!(v["unit"], "m");
        let tris = geom::stl::parse_stl_any(&std::fs::read(dir.join("m.stl")).unwrap()).unwrap();
        let max_x = tris.iter().step_by(3).fold(f32::MIN, |a, &b| a.max(b));
        let min_x = tris.iter().step_by(3).fold(f32::MAX, |a, &b| a.min(b));
        assert!((max_x - min_x - 0.01).abs() < 1e-6, "span_x={}", max_x - min_x);
        // STEP 指定非 mm 報錯、mm 可
        assert_eq!(run(&mut api, "a.step", "in").unwrap_err().code, Code::Usage);
        run(&mut api, "b.step", "mm").unwrap();
        // SVG 指定 m 退回 mm 並標明；DXF 指定 in 宣告 INSUNITS=1
        let v = run(&mut api, "a.svg", "m").unwrap();
        assert_eq!(v["unit"], "mm");
        assert!(std::fs::read_to_string(dir.join("a.svg")).unwrap().contains("mm\""));
        let v = run(&mut api, "a.dxf", "in").unwrap();
        assert_eq!(v["unit"], "in");
        assert!(std::fs::read_to_string(dir.join("a.dxf")).unwrap().contains("$INSUNITS"));
        // 不認得的單位
        assert_eq!(run(&mut api, "x.stl", "yd").unwrap_err().code, Code::Usage);
    }

    #[test]
    fn 匯出_3mf_是_zip_且非_mm_單位報錯() {
        let dir = test_dir("export-3mf");
        box_project(&dir);
        let v = export(&dir, "a.3mf", None).unwrap();
        assert_eq!(v["format"], "3mf");
        assert_eq!(v["unit"], "mm");
        let bytes = std::fs::read(dir.join("a.3mf")).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert!(bytes.windows(15).any(|w| w == b"3D/3dmodel.mode"));
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .export(&ExportArgs { file: "box.d123".into(), out: "b.3mf".into(), unit: Some("in".into()), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    #[test]
    fn 匯出_glb_是_gltf_且非_mm_單位報錯() {
        let dir = test_dir("export-glb");
        box_project(&dir);
        let v = export(&dir, "a.glb", None).unwrap();
        assert_eq!(v["format"], "glb");
        assert_eq!(v["unit"], "m");
        let bytes = std::fs::read(dir.join("a.glb")).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let root: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
        // 10×20×30mm 方塊 → 公尺 Y-up：y（原 z）0..0.03
        let max = &root["accessors"][0]["max"];
        assert!((max[1].as_f64().unwrap() - 0.03).abs() < 1e-6, "{max}");
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let err = api
            .export(&ExportArgs { file: "box.d123".into(), out: "b.glb".into(), unit: Some("in".into()), ..Default::default() })
            .unwrap_err();
        assert_eq!(err.code, Code::Usage);
    }

    pub(crate) const ANIM_OPS: &str = r#"[
  {"op": "add_prim", "kind": "box", "params": {"w": 500, "d": 20, "h": 800}, "pos": [0, 0, 0], "as": "door"},
  {"op": "add_prim", "kind": "box", "params": {"w": 100, "d": 20, "h": 20}, "pos": [800, 0, 0], "as": "spinner"},
  {"op": "add_prim", "kind": "box", "params": {"w": 60, "d": 60, "h": 10}, "pos": [800, 300, 0], "as": "wheel"},
  {"op": "add_prim", "kind": "box", "params": {"w": 120, "d": 40, "h": 30}, "pos": [0, 600, 0], "as": "mirror"},
  {"op": "set_transform", "id": "$mirror", "scale": [-1, 1, 1]},
  {"op": "add_prim", "kind": "box", "params": {"w": 20, "d": 20, "h": 20}, "pos": [-300, -400, 0], "as": "cart"},
  {"op": "add_sketch", "name": "Rail", "pos": [-300, -400, 0], "entities": [{"type": "line", "a": [0, 0], "b": [200, 0]}], "as": "rail"},
  {"op": "add_sketch", "name": "Bend", "pos": [-300, -400, 0], "rot_deg": [90, 0, 0],
   "entities": [{"type": "arc", "c": [200, 100], "r": 100, "a0_deg": -90, "a1_deg": 0}], "as": "bend"},
  {"op": "anim_clip_add", "name": "Door", "as": "c_door"},
  {"op": "anim_action_add", "clip_id": "$c_door", "targets": [{"id": "$door"}],
   "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": -90, "pivot": [-250, -10, 0]}, "duration": 1.5, "easing": "ease_in_out"},
  {"op": "anim_clip_add", "name": "Spin", "as": "c_spin"},
  {"op": "anim_action_add", "clip_id": "$c_spin", "targets": [{"id": "$spinner"}],
   "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": 720, "pivot": [760, 0, 0]}, "duration": 2},
  {"op": "anim_action_add", "clip_id": "$c_spin", "targets": [{"id": "$wheel"}], "start": "with_previous",
   "motion": {"type": "rotate", "axis": [1, 0, 0], "angle_deg": 360, "pivot": [800, 300, 0]}, "duration": 1},
  {"op": "anim_action_add", "clip_id": "$c_spin", "targets": [{"id": "$mirror"}], "start": "with_previous",
   "motion": {"type": "rotate", "axis": [0, 0, 1], "angle_deg": 180, "pivot": [0, 600, 0]}, "duration": 2},
  {"op": "anim_clip_add", "name": "Path", "as": "c_path"},
  {"op": "anim_path_add", "clip_id": "$c_path", "targets": [{"id": "$cart"}],
   "segments": [{"sketch_id": "$rail", "entity_id": "e_1"}, {"sketch_id": "$bend", "entity_id": "e_1"}],
   "align_start": true, "orient": {"mode": "tangent", "forward": [1, 0, 0], "up": [0, 0, 1]}, "duration": 3, "easing": "ease_in_out"}
]"#;

    /// 讀 GLB 的 JSON 與 BIN。
    fn glb_parts(bytes: &[u8]) -> (serde_json::Value, Vec<u8>) {
        assert_eq!(&bytes[..4], b"glTF");
        let jl = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let root: serde_json::Value = serde_json::from_slice(&bytes[20..20 + jl]).unwrap();
        let bo = 20 + jl;
        let bl = u32::from_le_bytes(bytes[bo..bo + 4].try_into().unwrap()) as usize;
        (root, bytes[bo + 8..bo + 8 + bl].to_vec())
    }

    fn floats(root: &serde_json::Value, bin: &[u8], acc: usize) -> Vec<f64> {
        let a = &root["accessors"][acc];
        let v = &root["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        let off = v["byteOffset"].as_u64().unwrap() as usize;
        let len = v["byteLength"].as_u64().unwrap() as usize;
        bin[off..off + len].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64).collect()
    }

    /// 獨立的 glTF 取樣：節點 TRS 套上動畫軌道（LINEAR），回傳世界矩陣（公尺 Y-up）。
    fn gltf_world(root: &serde_json::Value, bin: &[u8], anim: usize, t: f64, node: usize) -> glam::DMat4 {
        use glam::{DMat4, DQuat, DVec3};
        let nodes = root["nodes"].as_array().unwrap();
        let mut parent = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for c in n["children"].as_array().into_iter().flatten() {
                parent[c.as_u64().unwrap() as usize] = Some(i);
            }
        }
        let arr = |v: &serde_json::Value, d: &[f64]| -> Vec<f64> {
            v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap()).collect()).unwrap_or_else(|| d.to_vec())
        };
        let local = |i: usize| -> DMat4 {
            let n = &nodes[i];
            if let Some(m) = n["matrix"].as_array() {
                let m: Vec<f64> = m.iter().map(|x| x.as_f64().unwrap()).collect();
                return DMat4::from_cols_slice(&m);
            }
            let mut tr = arr(&n["translation"], &[0.0; 3]);
            let mut rot = arr(&n["rotation"], &[0.0, 0.0, 0.0, 1.0]);
            let mut sc = arr(&n["scale"], &[1.0; 3]);
            let a = &root["animations"][anim];
            for ch in a["channels"].as_array().unwrap() {
                if ch["target"]["node"].as_u64().unwrap() as usize != i {
                    continue;
                }
                let smp = &a["samplers"][ch["sampler"].as_u64().unwrap() as usize];
                let times = floats(root, bin, smp["input"].as_u64().unwrap() as usize);
                let vals = floats(root, bin, smp["output"].as_u64().unwrap() as usize);
                let path = ch["target"]["path"].as_str().unwrap();
                let w = if path == "rotation" { 4 } else { 3 };
                let k = times.partition_point(|x| *x <= t).clamp(1, times.len().max(1)) - 1;
                let k1 = (k + 1).min(times.len() - 1);
                let u = if k1 > k && t > times[k] { ((t - times[k]) / (times[k1] - times[k])).min(1.0) } else { 0.0 };
                let a0 = &vals[k * w..k * w + w];
                let a1 = &vals[k1 * w..k1 * w + w];
                let out: Vec<f64> = if w == 4 {
                    let q0 = DQuat::from_xyzw(a0[0], a0[1], a0[2], a0[3]);
                    let q1 = DQuat::from_xyzw(a1[0], a1[1], a1[2], a1[3]);
                    let q = q0.slerp(q1, u);
                    vec![q.x, q.y, q.z, q.w]
                } else {
                    (0..3).map(|c| a0[c] + (a1[c] - a0[c]) * u).collect()
                };
                match path {
                    "translation" => tr = out,
                    "rotation" => rot = out,
                    _ => sc = out,
                }
            }
            DMat4::from_scale_rotation_translation(
                DVec3::new(sc[0], sc[1], sc[2]),
                DQuat::from_xyzw(rot[0], rot[1], rot[2], rot[3]).normalize(),
                DVec3::new(tr[0], tr[1], tr[2]),
            )
        };
        let mut m = local(node);
        let mut cur = parent[node];
        while let Some(p) = cur {
            m = local(p) * m;
            cur = parent[p];
        }
        m
    }

    #[test]
    fn 動畫_glb_偏心門軸_多圈_鏡射_曲線路徑_中途姿態與總時間對得上() {
        let dir = test_dir("export-anim");
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let ops: Vec<serde_json::Value> = serde_json::from_str(ANIM_OPS).unwrap();
        api.run(&RunArgs { file: "p.d123".into(), ops, out: Some("v.d123".into()), ..Default::default() }).unwrap();
        let v = api
            .export(&ExportArgs { file: "v.d123".into(), out: "v.glb".into(), clips: vec!["all".into()], ..Default::default() })
            .unwrap();
        assert_eq!(v["format"], "glb");
        assert_eq!(v["clips"].as_array().unwrap().len(), 3);
        assert_eq!(v["meshes"], 5);
        assert!(v["diagnostics"].as_array().unwrap().is_empty(), "{v}");
        let bytes = std::fs::read(dir.join("v.glb")).unwrap();
        let (root, bin) = glb_parts(&bytes);
        let loaded = project::load(&Paths::rooted(&dir).unwrap(), "v.d123").unwrap();
        let doc = &loaded.session.doc;
        let conv = |p: glam::DVec3| glam::DVec3::new(p.x / 1000.0, p.z / 1000.0, -p.y / 1000.0);
        let probes = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 0.0, 100.0], [250.0, -10.0, 400.0]];
        let mut worst = 0.0f64;
        for (ai, clip) in doc.anim_clips.iter().enumerate() {
            let anim = &root["animations"][ai];
            assert_eq!(anim["name"], clip.name.as_str());
            // 總時間：每段最大關鍵影格時間 = 段長
            let total = geom::anim::timing::clip_duration(clip);
            let mut max_t = 0.0f64;
            for smp in anim["samplers"].as_array().unwrap() {
                let acc = &root["accessors"][smp["input"].as_u64().unwrap() as usize];
                max_t = max_t.max(acc["max"][0].as_f64().unwrap());
            }
            assert!((max_t - total).abs() < 1e-6, "{} {max_t} {total}", clip.name);
            for f in [0.0, 0.13, 0.37, 0.5, 0.71, 0.93, 1.0] {
                let t = total * f;
                let (scene, poses, _) = doc.anim_pose(&clip.id, t).unwrap();
                for target in poses.local.keys() {
                    let name = &scene.nodes[target].name;
                    let node = root["nodes"].as_array().unwrap().iter().position(|n| n["name"] == name.as_str()).unwrap();
                    let want = glam::DMat4::from_cols_array(&poses.world(&scene, target).unwrap());
                    let got = gltf_world(&root, &bin, ai, t, node);
                    for p in probes {
                        let p = glam::DVec3::from_array(p);
                        let e = (conv(want.transform_point3(p)) - got.transform_point3(conv(p))).length() * 1000.0;
                        worst = worst.max(e);
                        assert!(e < 0.1, "{} t={t} {name} 誤差 {e} mm", clip.name);
                    }
                }
            }
        }
        assert!(worst > 0.0);

        // HTML：同一份 GLB 內嵌，英文介面，離線（無外部資源）
        let v = api
            .export(&ExportArgs { file: "v.d123".into(), out: "v.html".into(), lang: Some("en".into()), style: Some("normal".into()), ..Default::default() })
            .unwrap();
        assert_eq!(v["format"], "html");
        assert_eq!(v["lang"], "en");
        assert_eq!(v["style"], "normal");
        assert_eq!(v["clips"].as_array().unwrap().len(), 3);
        let html = std::fs::read_to_string(dir.join("v.html")).unwrap();
        let tag = "type=\"application/octet-stream\">";
        let start = html.find(tag).unwrap() + tag.len();
        let end = start + html[start..].find("</script>").unwrap();
        let embedded = geom::b64::decode(&html[start..end]).unwrap();
        let (eroot, _) = glb_parts(&embedded);
        assert_eq!(eroot["animations"].as_array().unwrap().len(), 3);
        assert!(html.contains("\"d123_loop_mode\":\"once\""));
        assert!(html.contains("\"style\":\"normal\""), "匯出樣式寫進 HTML 設定");
        assert!(!html.contains("src=\"http"));

        // Bevy 專案：編號、段落與原稿都在；只更新時不含自己的程式
        let mut bevy = |include: Option<&str>, model_only: bool| {
            let args = ExportArgs { file: "v.d123".into(), out: "v.zip".into(), include: include.map(str::to_owned), model_only, force: true, ..Default::default() };
            let v = api.export(&args)?;
            Ok::<_, crate::ApiError>((v, geom::dx123::read_zip(&std::fs::read(dir.join("v.zip")).unwrap()).unwrap()))
        };
        let (v, files) = bevy(None, false).unwrap();
        assert_eq!((&v["format"], v["clips"].as_array().unwrap().len()), (&json!("bevy"), 3));
        let file = |name: &str| &files.iter().find(|f| f.name == name).unwrap().data;
        let (broot, _) = glb_parts(file("drawing123d/src/scene.glb"));
        assert_eq!(broot["animations"].as_array().unwrap().len(), 3);
        let names: std::collections::HashSet<_> = broot["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), broot["nodes"].as_array().unwrap().len(), "Bevy 用名稱認動畫，不能重複");
        assert!(broot["nodes"].as_array().unwrap().iter().any(|n| n["extras"]["d123"]["id"].is_string()));
        assert_eq!(file("drawing123d/source.d123"), doc.to_project_json().unwrap().as_bytes());
        assert!(files.iter().any(|f| f.name == "src/game.rs"));
        assert!(files.iter().all(|f| f.name != "drawing123d/src/play.json"), "沒有節點與積木時不附");
        assert!(bevy(None, true).unwrap().1.iter().all(|f| f.name.starts_with("drawing123d/")));
        assert_eq!(bevy(Some("physics"), false).err().unwrap().code, Code::Usage);

        // 錯誤：段落只用於 GLB/HTML、找不到段落、--lang 只用於 HTML
        let e = api
            .export(&ExportArgs { file: "v.d123".into(), out: "v.stl".into(), clips: vec!["all".into()], ..Default::default() })
            .unwrap_err();
        assert_eq!(e.code, Code::Usage);
        let e = api
            .export(&ExportArgs { file: "v.d123".into(), out: "w.glb".into(), clips: vec!["nope".into()], ..Default::default() })
            .unwrap_err();
        assert_eq!(e.code, Code::NotFound);
        let e = api
            .export(&ExportArgs {
                file: "v.d123".into(),
                out: "w.glb".into(),
                clips: vec!["Door".into()],
                lang: Some("en".into()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(e.code, Code::Usage);
        // 依名稱選一段
        let v = api
            .export(&ExportArgs { file: "v.d123".into(), out: "door.glb".into(), clips: vec!["Door".into()], ..Default::default() })
            .unwrap();
        assert_eq!(v["clips"][0]["name"], "Door");
        assert_eq!(v["clips"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn 已存在的檔案不加_force_回傳_exists() {
        let dir = test_dir("export-exists");
        box_project(&dir);
        export(&dir, "a.step", None).unwrap();
        let err = export(&dir, "a.step", None).unwrap_err();
        assert_eq!(err.code, Code::Exists);
    }

    #[test]
    fn 空專案匯出_step_回傳_op() {
        let dir = test_dir("export-empty");
        project::save(&session::Session::default(), &dir.join("box.d123")).unwrap();
        let err = export(&dir, "a.step", None).unwrap_err();
        assert_eq!(err.code, Code::Op);
    }
}
