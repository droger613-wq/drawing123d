//! `frames`：不需要顯示卡，把一段動畫逐格畫成 PNG 連續圖與 `frames.json`（0.32.0，M3）。
//!
//! 鏡頭先掃過全部影格取範圍再固定，畫面不會跟著物件跳動。每格先寫暫存檔再改名，
//! 之後才更新 `frames.json`；同一份工作重跑時驗證既有影格（可讀、尺寸、校驗值）
//! 並只補缺的格。設定不同時另開 `資料夾-2` 等新資料夾，舊檔保持原狀。

use crate::args::FramesArgs;
use crate::render_engine::{EngineChoice, Quality, RealEngine, engine_arg, render_real_api};
use crate::raster::{Scene, render_framed, screen_extent};
use crate::snapshot::{encode_png, push_sketch, push_solid, sketch_polylines, xform};
use crate::views::view;
use crate::{Api, ApiError, Code, project};
use geom::DisplayMesh;
use geom::anim::eval::Evaluator;
use geom::anim::frames::{Fps, FramePlan, FramesManifest, FramesStatus, checksum, job_digest};
use kernel_api::GeometryKernel;
use doc::Doc;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::path::{Path, PathBuf};

const MIN_SIDE: u32 = 64;
const MAX_SIDE: u32 = 4096;
const DEFAULT_SIZE: (u32, u32) = (1280, 720);
/// 單次最多輸出的格數，避免參數打錯時寫出幾十萬張圖。
pub const MAX_FRAMES: u64 = 100_000;
pub const MANIFEST: &str = "frames.json";
const RENDERER: &str = "cli_raster";

impl Api {
    pub fn frames(&mut self, a: &FramesArgs) -> Result<Value, ApiError> {
        let (width, height, fps, view_name, dir, up) = frames_params(a)?;
        let out_dir = self.paths.output_dir(&a.out)?;

        let loaded = project::load(&self.paths, &a.file)?;
        let doc = &loaded.session.doc;
        let clip_owned = frames_clip(doc, a)?;
        let clip = &clip_owned;
        let plan = frames_plan(clip, fps)?;
        let (out_dir, mut manifest, reused) = self.frames_manifest(
            a, doc, clip, &plan, view_name, width, height, fps, &out_dir,
        )?;

        // 動畫求值只建一次場景；網格依實體 id 快取（動畫只改位置）
        let scene_info = doc.anim_scene();
        let ev = Evaluator::new(&scene_info, clip);
        let diags = ev.diags.clone();
        let mut meshes: HashMap<String, DisplayMesh> = HashMap::new();
        let mut corners: HashMap<String, Vec<[f64; 3]>> = HashMap::new();

        let fit = self.frames_fit(
            doc, &scene_info, &ev, &plan, dir, up, &mut meshes, &mut corners,
        )?;
        if fit.is_none() {
            return Err(ApiError::new(Code::Usage, "沒有可見的物件可以畫"));
        }

        let job = FrameJob {
            a,
            doc,
            scene_info: &scene_info,
            ev: &ev,
            plan: &plan,
            clip,
            meshes: &meshes,
            width,
            height,
            dir,
            up,
            fit,
        };

        // MP4：逐格算繪（CPU 路徑追蹤或光柵）後封裝成影片（0.36.0）
        if a.format.as_deref() == Some("mp4") {
            return self.frames_mp4(&job, &out_dir, fps, view_name, &diags);
        }
        if a.format.as_deref().is_some_and(|f| f != "png") {
            return Err(ApiError::new(Code::Usage, "不認得的輸出格式").with_hint("可用 png 或 mp4"));
        }

        let rendered = self.frames_png(&job, &out_dir, &mut manifest)?;

        Ok(json!({
            "out": out_dir.display().to_string(),
            "manifest": out_dir.join(MANIFEST).display().to_string(),
            "clip_id": clip.id,
            "clip_name": clip.name,
            "fps": fps.label(),
            "frame_count": manifest.frame_count,
            "rendered": rendered,
            "reused": reused,
            "width": width,
            "height": height,
            "view": view_name,
            "render": a.render,
            "duration_seconds": plan.duration,
            "playback_seconds": plan.playback,
            "output_duration_seconds": plan.output_duration(),
            "loop_mode": plan.loop_mode,
            "repeats": plan.repeats,
            "file_pattern": manifest.file_pattern,
            "job_id": manifest.job_id,
            "diagnostics": diags,
        }))
    }
}

fn frames_params<'a>(
    a: &'a FramesArgs,
) -> Result<(u32, u32, Fps, &'a str, [f64; 3], [f64; 3]), ApiError> {
    let width = a.width.unwrap_or(DEFAULT_SIZE.0);
    let height = a.height.unwrap_or(DEFAULT_SIZE.1);
    let side_ok = |s: u32| (MIN_SIDE..=MAX_SIDE).contains(&s);
    if !side_ok(width) || !side_ok(height) {
        return Err(ApiError::new(
            Code::Usage,
            format!("圖片尺寸每邊必須在 {MIN_SIDE} 到 {MAX_SIDE} 之間"),
        ));
    }
    let fps_text = match &a.fps {
        None | Some(Value::Null) => "30".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    let fps = Fps::parse(&fps_text).ok_or_else(|| {
        ApiError::new(Code::Usage, format!("幀率不正確：{fps_text}"))
            .with_hint("可用 30、29.97 或 30000/1001，上限 240")
    })?;
    let view_name = a.view.as_deref().unwrap_or("iso");
    let (dir, up) = view(view_name)
        .ok_or_else(|| ApiError::new(Code::Usage, format!("不認得的視圖「{view_name}」")))?;
    Ok((width, height, fps, view_name, dir, up))
}

fn frames_clip(doc: &Doc, a: &FramesArgs) -> Result<geom::anim::AnimClip, ApiError> {
    // 全部段落接續匯出（0.38.1）：全部段落依清單順序合併成一段，
    // 跳過 0 秒空段落；否則照 clip 指定單段。
    if a.sequence {
        Ok(geom::anim::timing::merge_clips_sequential(
            &doc.anim_clips,
            "sequence",
            "全部段落接續",
        )
        .ok_or_else(|| {
            ApiError::new(Code::Usage, "沒有可接續匯出的段落（全部是 0 秒空段落）")
        })?)
    } else {
        Ok(doc.anim_clip(&a.clip)
            .or_else(|| doc.anim_clips.iter().find(|c| c.name == a.clip))
            .ok_or_else(|| {
                let names: Vec<&str> =
                    doc.anim_clips.iter().map(|c| c.name.as_str()).collect();
                let hint = if names.is_empty() {
                    "這個檔案沒有動畫段落".to_owned()
                } else {
                    format!("可用的段落：{}", names.join("、"))
                };
                ApiError::new(Code::NotFound, format!("找不到動畫段落：{}", a.clip))
                    .with_hint(hint)
            })?.clone())
    }
}

fn frames_plan(clip: &geom::anim::AnimClip, fps: Fps) -> Result<FramePlan, ApiError> {
    let plan = FramePlan::new(clip, fps);
    if plan.duration <= 0.0 {
        return Err(ApiError::new(
            Code::Usage,
            format!("段落「{}」沒有可播放的動作", clip.name),
        ));
    }
    if plan.frame_count > MAX_FRAMES {
        return Err(ApiError::new(
            Code::Usage,
            format!("影格數 {} 超過上限 {MAX_FRAMES}", plan.frame_count),
        )
        .with_hint("降低幀率或縮短段落、減少重複次數"));
    }

    Ok(plan)
}

/// 逐格算繪的共用上下文（MP4 與 PNG 兩條路徑共用）。
struct FrameJob<'a> {
    a: &'a FramesArgs,
    doc: &'a Doc,
    scene_info: &'a geom::anim::AnimScene,
    ev: &'a Evaluator<'a>,
    plan: &'a FramePlan,
    clip: &'a geom::anim::AnimClip,
    meshes: &'a HashMap<String, DisplayMesh>,
    width: u32,
    height: u32,
    dir: [f64; 3],
    up: [f64; 3],
    fit: Option<[[f64; 2]; 2]>,
}

impl Api {
    fn frames_mp4(
        &self,
        job: &FrameJob<'_>,
        out_dir: &Path,
        fps: Fps,
        view_name: &str,
        diags: &[geom::anim::AnimDiag],
    ) -> Result<Value, ApiError> {
        let FrameJob {
            a,
            doc,
            scene_info,
            ev,
            plan,
            clip,
            meshes,
            width,
            height,
            dir,
            up,
            fit,
        } = *job;
        let (engine, choice) = engine_arg(a.engine.as_deref(), "auto")?;
        let quality = Quality::new(a.spp, a.denoise);
        let mut jpegs = Vec::new();
        let mut used = "raster";
        let mut fallback = None;
        for i in 0..plan.frame_count {
            let poses = ev.eval(plan.clip_time(i));
            let mut scene = Scene { triangles: Vec::new(), lines: Vec::new(), render: true };
            for f in doc.flatten_posed(false, &scene_info, &poses) {
                if let Some(m) = meshes.get(f.id) { push_solid(&mut scene, m, &f, doc); }
            }
            let rgba = match choice {
                EngineChoice::Real(e) => {
                    let r = render_real_api(&scene, dir, up, width, height, fit, quality, e)?;
                    (used, fallback) = (r.used, r.fallback.or(fallback));
                    r.rgba
                }
                EngineChoice::Raster => render_framed(&scene, dir, up, width, height, fit),
            };
            jpegs.push(geom::mp4::encode_jpeg(&rgba, width, height)
                .map_err(|e| ApiError::new(Code::Internal, e))?);
        }
        let mp4 = geom::mp4::mux_mjpeg_mp4(&jpegs, width, height, fps.num, fps.den);
        let name = format!("{}.mp4", clip.name.replace(['/', '\\'], "_"));
        let path = out_dir.join(&name);
        project::write_atomic(&path, &mp4)?;
        return Ok(json!({
            "out": path.display().to_string(),
            "format": "mp4", "engine": engine, "engine_used": used, "gpu_fallback": fallback, "spp": quality.spp, "denoise": quality.denoise,
            "clip_id": clip.id, "clip_name": clip.name, "fps": fps.label(),
            "frame_count": plan.frame_count, "width": width, "height": height,
            "view": view_name, "bytes": mp4.len(),
            "duration_seconds": plan.duration,
            "output_duration_seconds": plan.output_duration(),
            "diagnostics": diags,
        }));
    }

    fn frames_png(
        &self,
        job: &FrameJob<'_>,
        out_dir: &Path,
        manifest: &mut FramesManifest,
    ) -> Result<u64, ApiError> {
        let FrameJob {
            a,
            doc,
            scene_info,
            ev,
            plan,
            clip: _clip,
            meshes,
            width,
            height,
            dir,
            up,
            fit,
        } = *job;
        // 第二輪：補畫缺的格
        let mut rendered = 0u64;
        manifest.status = FramesStatus::Running;
        write_manifest(&out_dir, &manifest)?;
        while let Some(i) = manifest.next_missing(0) {
            let poses = ev.eval(plan.clip_time(i));
            let mut scene = Scene {
                triangles: Vec::new(),
                lines: Vec::new(),
                render: a.render,
            };
            for f in doc.flatten_posed(false, &scene_info, &poses) {
                if let Some(m) = meshes.get(f.id) {
                    push_solid(&mut scene, m, &f, doc);
                }
            }
            for s in doc.sketches_posed(false, &scene_info, &poses) {
                push_sketch(&mut scene, &s);
            }
            let rgba = match engine_arg(a.engine.as_deref(), "raster")?.1 {
                EngineChoice::Real(e) => {
                    render_real_api(&scene, dir, up, width, height, fit, Quality::new(a.spp, a.denoise), e)?.rgba
                }
                EngineChoice::Raster => render_framed(&scene, dir, up, width, height, fit),
            };
            let png = encode_png(&rgba, width, height)?;
            project::write_atomic(&out_dir.join(manifest.file_name(i)), &png)?;
            manifest.mark_done(i, checksum(&png));
            write_manifest(&out_dir, &manifest)?;
            rendered += 1;
        }
        manifest.status = FramesStatus::Done;
        write_manifest(&out_dir, &manifest)?;

        Ok(rendered)
    }

    #[allow(clippy::too_many_arguments)]
    // 第一輪先掃全部影格取畫面範圍聯集定構圖；meshes/corners 快取
    // 給第二輪算繪共用——動畫只改位置，不必逐格重算網格。
    fn frames_fit(
        &mut self,
        doc: &Doc,
        scene_info: &geom::anim::AnimScene,
        ev: &Evaluator<'_>,
        plan: &FramePlan,
        dir: [f64; 3],
        up: [f64; 3],
        meshes: &mut HashMap<String, DisplayMesh>,
        corners: &mut HashMap<String, Vec<[f64; 3]>>,
    ) -> Result<Option<[[f64; 2]; 2]>, ApiError> {
        // 第一輪：全部影格的畫面範圍取聯集，固定構圖
        let mut fit: Option<[[f64; 2]; 2]> = None;
        let mut grow = |e: Option<[[f64; 2]; 2]>| {
            if let Some([lo, hi]) = e {
                fit = Some(match fit {
                    None => [lo, hi],
                    Some([a, b]) => [
                        [a[0].min(lo[0]), a[1].min(lo[1])],
                        [b[0].max(hi[0]), b[1].max(hi[1])],
                    ],
                });
            }
        };
        for i in 0..plan.frame_count {
            let poses = ev.eval(plan.clip_time(i));
            let flats = doc.flatten_posed(false, &scene_info, &poses);
            let mut pts: Vec<[f64; 3]> = Vec::new();
            for f in &flats {
                if !meshes.contains_key(f.id) {
                    let out = self
                        .kernel
                        .mesh(&f.geom)
                        .map_err(|e| ApiError::new(Code::Kernel, e))?;
                    corners.insert(f.id.to_owned(), aabb_corners(&out.mesh));
                    meshes.insert(f.id.to_owned(), out.mesh);
                }
                let w = f.world.to_cols_array();
                pts.extend(corners[f.id].iter().map(|p| xform(&w, *p)));
            }
            for s in doc.sketches_posed(false, &scene_info, &poses) {
                let w = s.world.to_cols_array();
                for pl in sketch_polylines(&s) {
                    pts.extend(pl.iter().map(|p| xform(&w, [p[0], p[1], 0.0])));
                }
            }
            grow(screen_extent(pts, dir, up));
        }
        Ok(fit)
    }

    #[allow(clippy::too_many_arguments)]
    fn frames_manifest(
        &self,
        a: &FramesArgs,
        doc: &Doc,
        clip: &geom::anim::AnimClip,
        plan: &FramePlan,
        view_name: &str,
        width: u32,
        height: u32,
        fps: Fps,
        out_dir: &Path,
    ) -> Result<(PathBuf, FramesManifest, u64), ApiError> {
        // 工作識別：場景、段落、視角、算繪與輸出設定、版本
        let project_json = doc
            .to_project_json()
            .map_err(|e| ApiError::new(Code::Internal, e))?;
        let clip_json =
            serde_json::to_vec(clip).map_err(|e| ApiError::new(Code::Internal, e.to_string()))?;
        let settings = format!(
            "view={view_name};render={};engine={:?};{:?};size={width}x{height};fps={}/{};renderer={RENDERER};version={}",
            a.render,
            a.engine,
            Quality::new(a.spp, a.denoise),
            fps.num,
            fps.den,
            env!("CARGO_PKG_VERSION"),
        );
        let job_id = job_digest(&[project_json.as_bytes(), &clip_json, settings.as_bytes()]);
        let generator = format!("Drawing123D CLI {}", env!("CARGO_PKG_VERSION"));
        let fresh = FramesManifest::new(clip, &plan, (width, height), RENDERER, job_id, &generator);
        let (out_dir, mut manifest, reused) =
            choose_frames_dir(&out_dir, fresh, a.force, |b, n| {
                self.paths.sibling_dir(b, n)
            })?;
        std::fs::create_dir_all(&out_dir).map_err(|e| {
            ApiError::new(
                Code::Io,
                format!("無法建立資料夾 {}：{e}", out_dir.display()),
            )
        })?;

        Ok((out_dir, manifest, reused))
    }
}


/// GUI「匯出 MP4（CPU 擬真）」的參數（0.36.0）：直接用文件副本算繪，
/// 不需要先存檔；鏡頭方向由呼叫端給（目前視角）。
pub struct Mp4Options {
    pub clip_id: String,
    /// 全部段落接續匯出（0.38.1）：全部段落依清單順序合併成一段。
    pub sequence: bool,
    pub fps: Fps,
    pub width: u32,
    pub height: u32,
    /// CPU 路徑追蹤每像素取樣數（1..=256）。
    pub spp: u32,
    pub denoise: bool,
    /// 從目標指向相機的方向與畫面上方（同 `views::view`）。
    pub dir: [f64; 3],
    pub up: [f64; 3],
    pub control: Option<Arc<crate::collision::Control>>,
}

pub struct Mp4Outcome {
    pub bytes: Vec<u8>,
    pub clip_name: String,
    pub frame_count: u64,
}

/// 把一段動畫用 CPU 路徑追蹤逐格算繪並封裝成 MP4（Motion JPEG）。
/// 構圖先掃全部影格固定；進度與取消走 `control`（done／total 以格計）。
pub fn render_mp4_doc<K: GeometryKernel>(
    doc: &Doc,
    kernel: &mut K,
    opts: &Mp4Options,
) -> Result<Mp4Outcome, ApiError> {
    let (width, height) = (opts.width, opts.height);
    let side_ok = |s: u32| (MIN_SIDE..=MAX_SIDE).contains(&s);
    if !side_ok(width) || !side_ok(height) {
        return Err(ApiError::new(
            Code::Usage,
            format!("圖片尺寸每邊必須在 {MIN_SIDE} 到 {MAX_SIDE} 之間"),
        ));
    }
    let clip_owned;
    let clip = if opts.sequence {
        clip_owned = geom::anim::timing::merge_clips_sequential(
            &doc.anim_clips,
            "sequence",
            "全部段落接續",
        )
        .ok_or_else(|| {
            ApiError::new(Code::Usage, "沒有可接續匯出的段落（全部是 0 秒空段落）")
        })?;
        &clip_owned
    } else {
        doc.anim_clip(&opts.clip_id).ok_or_else(|| {
            ApiError::new(Code::NotFound, format!("找不到動畫段落：{}", opts.clip_id))
        })?
    };
    let plan = FramePlan::new(clip, opts.fps);
    if plan.duration <= 0.0 {
        return Err(ApiError::new(
            Code::Usage,
            format!("段落「{}」沒有可播放的動作", clip.name),
        ));
    }
    if plan.frame_count > MAX_FRAMES {
        return Err(ApiError::new(
            Code::Usage,
            format!("影格數 {} 超過上限 {MAX_FRAMES}", plan.frame_count),
        )
        .with_hint("降低幀率或縮短段落、減少重複次數"));
    }
    let cancelled = || {
        opts.control
            .as_ref()
            .is_some_and(|c| c.cancel.load(Ordering::Relaxed))
    };
    if let Some(c) = &opts.control {
        c.total.store(plan.frame_count as usize, Ordering::Relaxed);
        c.done.store(0, Ordering::Relaxed);
    }

    let scene_info = doc.anim_scene();
    let ev = Evaluator::new(&scene_info, clip);
    let mut meshes: HashMap<String, DisplayMesh> = HashMap::new();
    let mut corners: HashMap<String, Vec<[f64; 3]>> = HashMap::new();
    let mut fit: Option<[[f64; 2]; 2]> = None;
    for i in 0..plan.frame_count {
        if cancelled() {
            return Err(ApiError::new(Code::Usage, "已取消"));
        }
        let poses = ev.eval(plan.clip_time(i));
        let flats = doc.flatten_posed(false, &scene_info, &poses);
        let mut pts: Vec<[f64; 3]> = Vec::new();
        for f in &flats {
            if !meshes.contains_key(f.id) {
                let out = kernel.mesh(&f.geom).map_err(|e| ApiError::new(Code::Kernel, e))?;
                corners.insert(f.id.to_owned(), aabb_corners(&out.mesh));
                meshes.insert(f.id.to_owned(), out.mesh);
            }
            let w = f.world.to_cols_array();
            pts.extend(corners[f.id].iter().map(|p| xform(&w, *p)));
        }
        if let Some([lo, hi]) = screen_extent(pts, opts.dir, opts.up) {
            fit = Some(match fit {
                None => [lo, hi],
                Some([a, b]) => [
                    [a[0].min(lo[0]), a[1].min(lo[1])],
                    [b[0].max(hi[0]), b[1].max(hi[1])],
                ],
            });
        }
    }
    if fit.is_none() {
        return Err(ApiError::new(Code::Usage, "沒有可見的物件可以畫"));
    }

    let quality = Quality { spp: opts.spp, denoise: opts.denoise };
    let mut jpegs = Vec::new();
    for i in 0..plan.frame_count {
        if cancelled() {
            return Err(ApiError::new(Code::Usage, "已取消"));
        }
        let poses = ev.eval(plan.clip_time(i));
        let mut scene = Scene {
            triangles: Vec::new(),
            lines: Vec::new(),
            render: true,
        };
        for f in doc.flatten_posed(false, &scene_info, &poses) {
            if let Some(m) = meshes.get(f.id) {
                push_solid(&mut scene, m, &f, doc);
            }
        }
        let rgba = render_real_api(&scene, opts.dir, opts.up, width, height, fit, quality, RealEngine::Auto)?.rgba;
        jpegs.push(
            geom::mp4::encode_jpeg(&rgba, width, height)
                .map_err(|e| ApiError::new(Code::Internal, e))?,
        );
        if let Some(c) = &opts.control {
            c.done.store((i + 1) as usize, Ordering::Relaxed);
        }
    }
    Ok(Mp4Outcome {
        bytes: geom::mp4::mux_mjpeg_mp4(&jpegs, width, height, opts.fps.num, opts.fps.den),
        clip_name: clip.name.clone(),
        frame_count: plan.frame_count,
    })
}

/// 選輸出資料夾：同一份工作就續做（驗證既有影格），空資料夾就開新工作，
/// 其他情況往 `名稱-2`、`名稱-3`… 找。`force` 清掉原資料夾的影格重做。
/// `sibling` 產生同層的另一個資料夾（MCP 用來限制範圍）。回傳 (資料夾, 紀錄, 沿用格數)。
pub fn choose_frames_dir(
    base: &Path,
    fresh: FramesManifest,
    force: bool,
    sibling: impl Fn(&Path, &str) -> Result<PathBuf, ApiError>,
) -> Result<(PathBuf, FramesManifest, u64), ApiError> {
    if force {
        clear_frames(base)?;
        return Ok((base.to_path_buf(), fresh, 0));
    }
    let stem = base
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "frames".to_owned());
    for k in 1..=99u32 {
        let dir = if k == 1 {
            base.to_path_buf()
        } else {
            sibling(base, &format!("{stem}-{k}"))?
        };
        if !dir.exists() || !has_frame_files(&dir)? {
            return Ok((dir, fresh, 0));
        }
        let Some(old) = read_manifest(&dir) else {
            continue;
        };
        if old.same_job(&fresh) {
            let mut m = old;
            m.generator = fresh.generator.clone();
            let reused = verify_existing(&dir, &mut m);
            return Ok((dir, m, reused));
        }
    }
    Err(ApiError::new(
        Code::Exists,
        format!("{} 及相鄰資料夾都有其他影格", base.display()),
    )
    .with_hint("換一個輸出資料夾，或清掉重做"))
}

fn aabb_corners(m: &DisplayMesh) -> Vec<[f64; 3]> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in m.positions.chunks_exact(3) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k] as f64);
            hi[k] = hi[k].max(p[k] as f64);
        }
    }
    if lo[0] > hi[0] {
        return Vec::new();
    }
    (0..8)
        .map(|b| {
            [
                if b & 1 == 0 { lo[0] } else { hi[0] },
                if b & 2 == 0 { lo[1] } else { hi[1] },
                if b & 4 == 0 { lo[2] } else { hi[2] },
            ]
        })
        .collect()
}

fn is_frame_file(name: &str) -> bool {
    name == MANIFEST
        || (name.starts_with("frame_")
            && name.ends_with(".png")
            && name["frame_".len()..name.len() - 4]
                .bytes()
                .all(|b| b.is_ascii_digit()))
}

fn has_frame_files(dir: &Path) -> Result<bool, ApiError> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| ApiError::new(Code::Io, format!("無法讀取資料夾 {}：{e}", dir.display())))?;
    Ok(rd
        .flatten()
        .any(|e| is_frame_file(&e.file_name().to_string_lossy())))
}

/// 只刪影格與 frames.json，資料夾裡的其他檔案保留。
fn clear_frames(dir: &Path) -> Result<(), ApiError> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for e in rd.flatten() {
        if is_frame_file(&e.file_name().to_string_lossy()) {
            std::fs::remove_file(e.path()).map_err(|err| {
                ApiError::new(Code::Io, format!("無法刪除 {}：{err}", e.path().display()))
            })?;
        }
    }
    Ok(())
}

pub fn read_manifest(dir: &Path) -> Option<FramesManifest> {
    let text = std::fs::read(dir.join(MANIFEST)).ok()?;
    serde_json::from_slice(&text).ok()
}

pub fn write_manifest(dir: &Path, m: &FramesManifest) -> Result<(), ApiError> {
    let text =
        serde_json::to_vec_pretty(m).map_err(|e| ApiError::new(Code::Internal, e.to_string()))?;
    project::write_atomic(&dir.join(MANIFEST), &text)
}

/// 檢查已登記的影格：讀得到、PNG 可解碼、尺寸相符、校驗值相符；不符的取消登記重畫。
/// 回傳沿用的格數。
pub fn verify_existing(dir: &Path, m: &mut FramesManifest) -> u64 {
    for i in 0..m.frame_count {
        if !m.is_done(i) {
            continue;
        }
        let name = m.file_name(i);
        let ok = std::fs::read(dir.join(&name)).ok().is_some_and(|bytes| {
            m.checksums
                .get(&name)
                .is_some_and(|c| *c == checksum(&bytes))
                && png_size(&bytes) == Some((m.width, m.height))
        });
        if !ok {
            m.unmark(i);
        }
    }
    m.done_count()
}

pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    Some((info.width, info.height))
}

#[cfg(test)]
mod tests {
    use crate::args::{FramesArgs, RunArgs};
    use crate::export::tests::ANIM_OPS;
    use crate::{Api, Code, Paths, project, test_dir};
    use geom::anim::frames::FramesManifest;
    use serde_json::json;

    /// 比對回傳的輸出資料夾（macOS 的暫存目錄 /var 實際是 /private/var）。
    fn assert_same_dir(v: &serde_json::Value, expected: &std::path::Path) {
        let got = std::path::PathBuf::from(v["out"].as_str().unwrap());
        assert_eq!(
            got.canonicalize().unwrap(),
            expected.canonicalize().unwrap(),
            "{v}"
        );
    }

    fn anim_project(dir: &std::path::Path) {
        project::save(&session::Session::default(), &dir.join("p.d123")).unwrap();
        let mut api = Api::new(Paths::rooted(dir).unwrap());
        let ops: Vec<serde_json::Value> = serde_json::from_str(ANIM_OPS).unwrap();
        api.run(&RunArgs {
            file: "p.d123".into(),
            ops,
            out: Some("v.d123".into()),
            ..Default::default()
        })
        .unwrap();
    }

    fn args(clip: &str, out: &str) -> FramesArgs {
        FramesArgs {
            file: "v.d123".into(),
            clip: clip.into(),
            out: out.into(),
            fps: Some(json!(10)),
            width: Some(160),
            height: Some(120),
            ..Default::default()
        }
    }

    fn pngs(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".png"))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn 逐格輸出_不重複不遺漏_紀錄與檔案一致() {
        let dir = test_dir("frames-basic");
        anim_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        // Door 1.5 秒、10 fps → 15 格
        let v = api.frames(&args("Door", "door")).unwrap();
        assert_eq!(v["frame_count"], 15, "{v}");
        assert_eq!(v["rendered"], 15);
        assert_eq!(v["reused"], 0);
        assert!(v["diagnostics"].as_array().unwrap().is_empty());
        let out = dir.join("door");
        let files = pngs(&out);
        let expect: Vec<String> = (1..=15).map(|n| format!("frame_{n:04}.png")).collect();
        assert_eq!(files, expect);
        let m: FramesManifest =
            serde_json::from_slice(&std::fs::read(out.join("frames.json")).unwrap()).unwrap();
        assert_eq!(m.completed_file_ranges, vec![[1, 15]]);
        assert_eq!(m.status, geom::anim::frames::FramesStatus::Done);
        assert_eq!(m.renderer, "cli_raster");
        assert_eq!((m.width, m.height), (160, 120));
        assert_eq!(m.file_pattern, "frame_%04d.png");
        for name in &files {
            let bytes = std::fs::read(out.join(name)).unwrap();
            assert_eq!(m.checksums[name], geom::anim::frames::checksum(&bytes));
        }
        // 門會轉，第一格與最後一格不同
        assert_ne!(
            std::fs::read(out.join(&files[0])).unwrap(),
            std::fs::read(out.join(&files[14])).unwrap()
        );
        // 沒有暫存檔留下
        assert!(
            std::fs::read_dir(&out)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp"))
        );
    }

    #[test]
    fn 同設定續做_只補遺失與損壞的格_不同設定另開資料夾() {
        let dir = test_dir("frames-resume");
        anim_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        api.frames(&args("Door", "door")).unwrap();
        let out = dir.join("door");
        let keep = std::fs::read(out.join("frame_0001.png")).unwrap();
        std::fs::remove_file(out.join("frame_0005.png")).unwrap();
        std::fs::write(out.join("frame_0009.png"), b"broken").unwrap();
        let v = api.frames(&args("Door", "door")).unwrap();
        assert_eq!(v["reused"], 13, "{v}");
        assert_eq!(v["rendered"], 2);
        assert_same_dir(&v, &out);
        assert_eq!(pngs(&out).len(), 15);
        assert_eq!(std::fs::read(out.join("frame_0001.png")).unwrap(), keep);

        // 換幀率：另開 door-2，舊資料夾不動
        let mut b = args("Door", "door");
        b.fps = Some(json!("20"));
        let v = api.frames(&b).unwrap();
        assert_same_dir(&v, &dir.join("door-2"));
        assert_eq!(v["frame_count"], 30);
        assert_eq!(pngs(&out).len(), 15);

        // force：原資料夾清掉重做
        let mut c = args("Door", "door");
        c.fps = Some(json!("5"));
        c.force = true;
        let v = api.frames(&c).unwrap();
        assert_same_dir(&v, &out);
        assert_eq!(pngs(&out).len(), 8);
    }

    #[test]
    fn 往返與循環次數_格數與名稱() {
        let dir = test_dir("frames-loop");
        anim_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let doc = project::load(&Paths::rooted(&dir).unwrap(), "v.d123")
            .unwrap()
            .session
            .doc;
        let spin = doc
            .anim_clips
            .iter()
            .find(|c| c.name == "Spin")
            .unwrap()
            .id
            .clone();
        let ops = vec![
            json!({"op": "anim_clip_play", "clip_id": spin, "loop_mode": "ping_pong", "export_repeats": 2}),
        ];
        api.run(&RunArgs {
            file: "v.d123".into(),
            ops,
            out: Some("w.d123".into()),
            ..Default::default()
        })
        .unwrap();
        let mut a = args("Spin", "spin");
        a.file = "w.d123".into();
        let v = api.frames(&a).unwrap();
        // 2 秒、往返 ×2 → 8 秒、10 fps → 80 格
        assert_eq!(v["frame_count"], 80, "{v}");
        assert_eq!(v["loop_mode"], "ping_pong");
        assert_eq!(pngs(&dir.join("spin")).len(), 80);
    }

    #[test]
    fn 錯誤參數() {
        let dir = test_dir("frames-errors");
        anim_project(&dir);
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        assert_eq!(
            api.frames(&args("nope", "x")).unwrap_err().code,
            Code::NotFound
        );
        let mut a = args("Door", "x");
        a.fps = Some(json!("abc"));
        assert_eq!(api.frames(&a).unwrap_err().code, Code::Usage);
        let mut a = args("Door", "x");
        a.width = Some(10);
        assert_eq!(api.frames(&a).unwrap_err().code, Code::Usage);
        std::fs::write(dir.join("file.txt"), b"x").unwrap();
        assert_eq!(
            api.frames(&args("Door", "file.txt")).unwrap_err().code,
            Code::Usage
        );
        assert_eq!(
            api.frames(&args("Door", "../outside")).unwrap_err().code,
            Code::Io
        );
    }
    #[test]
    fn 文件副本直接算繪_mp4() {
        let dir = test_dir("frames-mp4-doc");
        anim_project(&dir);
        let doc = project::load(&Paths::rooted(&dir).unwrap(), "v.d123")
            .unwrap()
            .session
            .doc;
        let clip_id = doc
            .anim_clips
            .iter()
            .find(|c| c.name == "Door")
            .unwrap()
            .id
            .clone();
        let mut api = Api::new(Paths::rooted(&dir).unwrap());
        let (dir_v, up) = crate::views::view("iso").unwrap();
        let out = super::render_mp4_doc(
            &doc,
            &mut api.kernel,
            &super::Mp4Options {
                clip_id,
                sequence: false,
                fps: geom::anim::frames::Fps::parse("10").unwrap(),
                width: 160,
                height: 120,
                spp: 1,
                denoise: true,
                dir: dir_v,
                up,
                control: None,
            },
        )
        .unwrap();
        assert_eq!(out.clip_name, "Door");
        assert_eq!(out.frame_count, 15);
        assert_eq!(&out.bytes[4..8], b"ftyp", "MP4 檔頭");
    }

}
