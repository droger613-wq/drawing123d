//! PNG 連續圖輸出（0.32.0，規劃 6.2、6.3）：用目前的 wgpu 視口逐格離屏擷取。
//! MP4 匯出（0.36.0）共用同一個設定對話框，改走 CPU 路徑追蹤擬真算繪。
//!
//! 每格先設好段落時間，送出一個指定尺寸的擷取請求，收到同一格的影像才編碼、
//! 寫檔、登記完成，再排下一格。鏡頭固定在開始時的視角，選取與懸停的標示
//! 在輸出期間清掉，結束後還原。桌面寫進選定資料夾下以段落命名的子資料夾
//! （同設定續做、不同設定另開 `-2`），網頁打包成 ZIP 下載。
//!
//! 解耦邊界：本檔是 AnimCtrlCtx 的 impl，鏡頭／選取／懸停是明示借入
//! 的欄位（輸出期間清掉、結束還原），擷取請求與狀態訊息走出口回
//! adapter；桌面寫檔與網頁 ZIP 的 cfg 分流位置不變。

use crate::anim_ctrl::AnimCtrlCtx;
use eframe::egui;
use geom::anim::frames::{Fps, FramePlan, FramesManifest, FramesStatus, checksum, job_digest};
use std::sync::{Arc, Mutex};
use ui_kit::LIGHT_CAD;
use crate::app::view_settings::ViewSettings;
use viewport::Camera;
use viewport_gpu::{CaptureRequest, CaptureSink};

/// 擷取等候上限（畫面幀數）。
const WAIT_LIMIT: u32 = 900;
/// 網頁版單一 ZIP 的大小上限，超過就先下載一包。
#[cfg(target_arch = "wasm32")]
const ZIP_LIMIT: usize = 200 * 1024 * 1024;
const RENDERER: &str = "viewport";

/// 設定對話框。
pub(crate) struct FramesDialog {
    clips: Vec<(String, String)>,
    clip: String,
    fps_text: String,
    width: u32,
    height: u32,
    /// 開對話框時的視口實際像素。
    current: (u32, u32),
    /// true = 匯出 MP4（CPU 擬真算繪，0.36.0）；false = PNG 連續圖。
    mp4: bool,
    /// CPU 路徑追蹤每像素取樣數（MP4 用）。
    spp: u32,
    denoise: bool,
    /// 全部段落接續匯出（0.38.1），預設跟接續播放一致。
    sequence: bool,
}

/// MP4 背景算繪工作（桌面；WASM 同步算完直接下載，不建工作）。
pub(crate) struct Mp4Job {
    pub(crate) rx: std::sync::mpsc::Receiver<Result<automation::frames::Mp4Outcome, String>>,
    pub(crate) ctl: Arc<automation::collision::Control>,
    pub(crate) clip_name: String,
    /// 使用者先選好的存檔路徑（桌面）。
    pub(crate) path: Option<std::path::PathBuf>,
}

/// 輸出前的狀態，結束後還原。
struct Restore {
    clip: Option<String>,
    t: f64,
    previewing: bool,
    camera: Camera,
    selection: Vec<String>,
    selected_instance: Option<(String, String)>,
    physics_preview: Option<geom::anim::AnimClip>,
}

/// 進行中的工作。
pub(crate) struct FramesJob {
    clip_id: String,
    /// 接續匯出的合併段落（不在文件裡，逐格用預覽通道顯示）。
    sequence_clip: Option<geom::anim::AnimClip>,
    clip_name: String,
    plan: FramePlan,
    manifest: FramesManifest,
    size: (u32, u32),
    camera: Camera,
    #[cfg(not(target_arch = "wasm32"))]
    dir: std::path::PathBuf,
    #[cfg(target_arch = "wasm32")]
    zip: geom::anim::frames::StoreZip,
    #[cfg(target_arch = "wasm32")]
    parts: u32,
    /// (格號, 回傳槽, 已等的畫面幀數)
    pending: Option<(u64, CaptureSink, u32)>,
    rendered: u64,
    reused: u64,
    cancel: bool,
    restore: Restore,
}

impl FramesJob {
    pub(crate) fn done(&self) -> u64 {
        self.manifest.done_count()
    }
}

/// 段落名稱轉成資料夾或檔名可用的文字。
pub(crate) fn safe_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_matches(['.', ' ']).to_owned();
    if s.is_empty() { "frames".to_owned() } else { s }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn frames_job_id_for(
    doc: &doc::Doc,
    view: ViewSettings,
    clip: &geom::anim::AnimClip,
    size: (u32, u32),
    fps: Fps,
    camera: &Camera,
) -> String {
    let project = doc.to_project_json().unwrap_or_default();
    let clip = serde_json::to_vec(clip).unwrap_or_default();
    let settings = format!(
        "cam={:?},{:?},{}{};mode={:?};grid={};exp={};env={:?};bg={:?};ssao={};size={}x{};fps={}/{};renderer={RENDERER};version={}",
        camera.pos.to_array(),
        camera.target.to_array(),
        camera.fov_deg,
        if camera.flat { ",2d" } else { "" },
        view.display_mode,
        view.show_grid,
        view.render_exposure,
        view.render_env,
        view.render_bg,
        view.render_ssao,
        size.0,
        size.1,
        fps.num,
        fps.den,
        env!("CARGO_PKG_VERSION"),
    );
    job_digest(&[project.as_bytes(), &clip, settings.as_bytes()])
}


impl<'a> AnimCtrlCtx<'a> {
    /// 動畫面板「輸出連續圖」：預設目前選的段落、30 fps、目前視口尺寸。
    pub(crate) fn open_frames_dialog(&mut self) {
        if self.frames_job.is_some() {
            return;
        }
        let clips: Vec<(String, String)> = self.doc()
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let Some(first) = clips.first() else {
            let m = self.tr("err.frames.no_clip").to_owned();
            self.set_err(m);
            return;
        };
        let clip = self
            .state
            .clip
            .clone()
            .filter(|id| clips.iter().any(|c| &c.0 == id))
            .unwrap_or_else(|| first.0.clone());
        let current = if self.core.vp_px.0 >= 16 && self.core.vp_px.1 >= 16 {
            self.core.vp_px
        } else {
            (1280, 720)
        };
        *self.frames_dialog = Some(FramesDialog {
            clips,
            clip,
            fps_text: "30".to_owned(),
            width: current.0,
            height: current.1,
            current,
            mp4: false,
            spp: 16,
            denoise: true,
            sequence: !self.state.play_next_off,
        });
    }

    /// 動畫面板「匯出 MP4（CPU 擬真）」：預設目前選的段落、30 fps。
    /// CPU 算繪慢，預設尺寸保守一點（桌面 1280×720、網頁 640×360）。
    pub(crate) fn open_mp4_dialog(&mut self) {
        if self.frames_job.is_some() || self.state.mp4_job.is_some() {
            return;
        }
        self.open_frames_dialog();
        if let Some(d) = &mut self.frames_dialog {
            d.mp4 = true;
            #[cfg(not(target_arch = "wasm32"))]
            {
                d.width = 1280;
                d.height = 720;
                d.spp = 16;
            }
            #[cfg(target_arch = "wasm32")]
            {
                d.width = 640;
                d.height = 360;
                d.spp = 4;
            }
        }
    }

    pub(crate) fn frames_dialog_ui(&mut self, ctx: &egui::Context) {
        // 先抽出算 plan 需要的值：doc() 借整個 self，不能與 &mut dialog 交錯
        let Some((sequence, clip_id, fps_text, width, height, mp4)) =
            self.frames_dialog.as_ref().map(|d| {
                (
                    d.sequence,
                    d.clip.clone(),
                    d.fps_text.clone(),
                    d.width,
                    d.height,
                    d.mp4,
                )
            })
        else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let fps = Fps::parse(&fps_text);
        let plan = fps.and_then(|f| {
            if sequence {
                geom::anim::timing::merge_clips_sequential(
                    &self.doc().anim_clips,
                    "sequence",
                    "sequence",
                )
                .map(|c| FramePlan::new(&c, f))
            } else {
                self.doc()
                    .anim_clip(&clip_id)
                    .map(|c| FramePlan::new(c, f))
            }
        });
        let size_ok = crate::chrome::shot_size_valid(width, height)
            && (!mp4 || (width <= 4096 && height <= 4096));
        let too_many = plan.is_some_and(|p| p.frame_count > automation::frames::MAX_FRAMES);
        let valid = plan.is_some_and(|p| p.duration > 0.0) && size_ok && !too_many;
        let Some(mut d) = self.frames_dialog.take() else {
            return;
        };
        let i18n = self.i18n();
        egui::Modal::new(egui::Id::unique("frames_dialog")).show(ctx, |ui| {
            frames_dialog_head(ui, &d, i18n);
            frames_dialog_grid(ui, &mut d, i18n);
            frames_dialog_presets(ui, &mut d, i18n);
            frames_dialog_status(ui, i18n, fps, plan, size_ok, too_many);
            frames_dialog_buttons(ui, &d, i18n, valid, &mut confirm, &mut cancel);
        });
        if cancel {
            // 對話框已 take 出來，丟棄即關閉
        } else if confirm {
            if d.mp4 {
                self.start_mp4(d, ctx);
            } else {
                self.start_frames(d);
            }
        } else {
            *self.frames_dialog = Some(d);
        }
    }

    /// 工作識別：場景、段落、鏡頭、顯示設定、輸出設定與版本。
    pub(crate) fn frames_job_id(&self, clip: &geom::anim::AnimClip, size: (u32, u32), fps: Fps, camera: &Camera) -> String {
        frames_job_id_for(
            self.doc(),
            self.core.view,
            clip,
            size,
            fps,
            camera,
        )
    }

    fn start_frames(&mut self, d: FramesDialog) {
        if self.state.rec.is_some()
            || self.core.sketch_active
            || self.core.feature_active
        {
            let m = self.tr("err.frames.busy").to_owned();
            self.set_err(m);
            return;
        }
        let Some(fps) = Fps::parse(&d.fps_text) else {
            return;
        };
        let clip = if d.sequence {
            let name = self.tr("dialog.frames.sequence").to_owned();
            match geom::anim::timing::merge_clips_sequential(
                &self.doc().anim_clips,
                "sequence",
                &name,
            ) {
                Some(c) => c,
                None => return,
            }
        } else {
            let Some(c) = self.doc().anim_clip(&d.clip) else {
                return;
            };
            c.clone()
        };
        let sequence_clip = d.sequence.then(|| clip.clone());
        let plan = FramePlan::new(&clip, fps);
        let size = (d.width, d.height);
        let mut camera = self.camera.clone();
        camera.anim = None;
        let job_id = self.frames_job_id(&clip, size, fps, &camera);
        let generator = format!("Drawing123D {}", env!("CARGO_PKG_VERSION"));
        let fresh = FramesManifest::new(&clip, &plan, size, RENDERER, job_id, &generator);

        #[cfg(not(target_arch = "wasm32"))]
        let (dir, manifest, reused) = {
            let Some(parent) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            let base = parent.join(safe_name(&clip.name));
            let picked = automation::frames::choose_frames_dir(&base, fresh, false, |b, n| {
                Ok(b.with_file_name(n))
            })
            .and_then(|(dir, m, reused)| {
                std::fs::create_dir_all(&dir)
                    .map_err(|e| automation::ApiError::new(automation::Code::Io, e.to_string()))?;
                Ok((dir, m, reused))
            });
            match picked {
                Ok(v) => v,
                Err(e) => {
                    let msg = self.tr_args("err.frames.failed", &[("error", &e.message)]);
                    self.set_err(msg);
                    return;
                }
            }
        };
        #[cfg(target_arch = "wasm32")]
        let (manifest, reused) = (fresh, 0);

        let restore = Restore {
            clip: self.state.clip.clone(),
            t: self.state.t,
            previewing: self.state.previewing,
            camera: self.camera.clone(),
            selection: std::mem::take(self.selection),
            selected_instance: self.selected_instance.take(),
            physics_preview: self.state.physics_preview.take(),
        };
        self.state.playing = false;
        *self.sub_sel = None;
        *self.hover_sub = None;
        *self.hovered_top_id = None;
        *self.frames_job = Some(FramesJob {
            clip_id: clip.id.clone(),
            sequence_clip,
            clip_name: clip.name.clone(),
            plan,
            manifest,
            size,
            camera,
            #[cfg(not(target_arch = "wasm32"))]
            dir,
            #[cfg(target_arch = "wasm32")]
            zip: Default::default(),
            #[cfg(target_arch = "wasm32")]
            parts: 0,
            pending: None,
            rendered: 0,
            reused,
            cancel: false,
            restore,
        });
    }

/// 匯出 MP4（CPU 擬真，0.36.0）：用目前鏡頭方向、文件副本算繪，
    /// 不需要先存檔。桌面先選存檔路徑再背景算繪（可取消、看進度），
    /// 網頁版同步算完直接下載（算繪期間畫面會停住，對話框已提醒）。
    fn start_mp4(&mut self, d: FramesDialog, ctx: &egui::Context) {
        if self.state.rec.is_some()
            || self.core.sketch_active
            || self.core.feature_active
            || self.frames_job.is_some()
            || self.state.mp4_job.is_some()
        {
            let m = self.tr("err.frames.busy").to_owned();
            self.set_err(m);
            return;
        }
        let Some(fps) = Fps::parse(&d.fps_text) else {
            return;
        };
        let clip_name = if d.sequence {
            self.tr("dialog.frames.sequence").to_owned()
        } else {
            let Some(clip) = self.doc().anim_clip(&d.clip) else {
                return;
            };
            clip.name.clone()
        };
        let (dir, up) = camera_dir_up(&self.camera);
        let ctl = Arc::new(automation::collision::Control::default());
        let opts = automation::frames::Mp4Options {
            clip_id: d.clip.clone(),
            sequence: d.sequence,
            fps,
            width: d.width,
            height: d.height,
            spp: d.spp,
            denoise: d.denoise,
            dir,
            up,
            control: Some(ctl.clone()),
        };
        let doc = self.doc().clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter("MP4", &["mp4"])
                .set_file_name(format!("{}.mp4", safe_name(&clip_name)))
                .save_file()
            else {
                return;
            };
            let (tx, rx) = std::sync::mpsc::channel();
            self.state.mp4_job = Some(Mp4Job {
                rx,
                ctl,
                clip_name,
                path: Some(path),
            });
            std::thread::spawn(move || {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                let r = automation::frames::render_mp4_doc(&doc, &mut api.kernel, &opts)
                    .map_err(|e| e.message);
                let _ = tx.send(r);
            });
            let m = self.tr("msg.mp4.running").to_owned();
            self.set_ok(m);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            match automation::frames::render_mp4_doc(&doc, &mut api.kernel, &opts) {
                Ok(out) => {
                    let name = format!("{}.mp4", safe_name(&out.clip_name));
                    let count = out.frame_count.to_string();
                    let msg = self.tr_args(
                        "msg.mp4.done_web",
                        &[("count", &count), ("path", &name)],
                    );
                    crate::web::save_bytes(ctx.clone(), name, out.bytes, false, Some(msg));
                }
                Err(e) => {
                    let msg = self.tr_args("err.mp4.failed", &[("error", &e.message)]);
                    self.set_err(msg);
                }
            }
        }
    }

    /// MP4 進度視窗與完成處理（桌面背景工作）；有工作時回 true。
    fn mp4_progress_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(job) = &self.state.mp4_job else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let job = self.state.mp4_job.take().unwrap();
                match result {
                    Ok(out) => {
                        let path = job.path.clone().unwrap_or_default();
                        match std::fs::write(&path, &out.bytes) {
                            Ok(()) => {
                                let count = out.frame_count.to_string();
                                let shown = path.display().to_string();
                                let msg = self.tr_args(
                                    "msg.mp4.done",
                                    &[("count", &count), ("path", &shown)],
                                );
                                self.set_ok(msg);
                            }
                            Err(e) => {
                                let msg = self.tr_args(
                                    "err.mp4.failed",
                                    &[("error", &e.to_string())],
                                );
                                self.set_err(msg);
                            }
                        }
                    }
                    Err(e) => {
                        if job.ctl.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            let m = self.tr("msg.mp4.cancelled").to_owned();
                            self.set_ok(m);
                        } else {
                            let msg =
                                self.tr_args("err.mp4.failed", &[("error", &e)]);
                            self.set_err(msg);
                        }
                    }
                }
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.state.mp4_job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let done = job.ctl.done.load(std::sync::atomic::Ordering::Relaxed);
                let total = job.ctl.total.load(std::sync::atomic::Ordering::Relaxed);
                let clip_name = job.clip_name.clone();
                let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                let i18n = self.i18n();
                egui::Modal::new(egui::Id::unique("mp4_progress")).show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(
                        egui::RichText::new(i18n.t("dialog.mp4.progress_title"))
                            .strong()
                            .size(15.0),
                    );
                    ui.label(clip_name.as_str());
                    let frac = if total > 0 {
                        done as f32 / total as f32
                    } else {
                        0.0
                    };
                    ui.add(egui::ProgressBar::new(frac).text(i18n.t_args(
                        "dialog.frames.progress",
                        &[("done", &done.to_string()), ("total", &total.to_string())],
                    )));
                    ui.add_space(4.0);
                    cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
                });
                if cancel && let Some(job) = &self.state.mp4_job {
                    job.ctl
                        .cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        true
    }

    /// 每個畫面幀在 `anim_tick` 之前呼叫：收上一格的影像、排下一格。
    pub(crate) fn frames_tick(&mut self, ctx: &egui::Context) {
        if self.frames_job.is_none() {
            return;
        }
        // 網頁版：上一包 ZIP 還在等使用者取檔名時先暫停，免得蓋掉那一包
        #[cfg(target_arch = "wasm32")]
        if self.core.save_name_open {
            ctx.request_repaint();
            return;
        }
        let Some(job) = &mut self.frames_job else {
            return;
        };
        if job.cancel {
            self.finish_frames(FramesStatus::Cancelled, None, ctx);
            return;
        }
        if let Some((index, sink, waited)) = &mut job.pending {
            let index = *index;
            let got = sink.lock().ok().and_then(|mut s| s.take());
            let Some(result) = got else {
                *waited += 1;
                if *waited > WAIT_LIMIT {
                    let e = self.tr("err.frames.timeout").to_owned();
                    self.finish_frames(FramesStatus::Paused, Some(e), ctx);
                } else {
                    ctx.request_repaint();
                }
                return;
            };
            job.pending = None;
            let stored = result.and_then(|img| {
                if (img.width, img.height) != job.size {
                    return Err(format!(
                        "size {}x{} != {}x{}",
                        img.width, img.height, job.size.0, job.size.1
                    ));
                }
                let png = crate::chrome::encode_png_bytes(&img, "empty")?;
                let name = job.manifest.file_name(index);
                #[cfg(not(target_arch = "wasm32"))]
                automation::project::write_atomic(&job.dir.join(&name), &png)
                    .map_err(|e| e.message)?;
                #[cfg(target_arch = "wasm32")]
                job.zip.add(&name, &png);
                job.manifest.mark_done(index, checksum(&png));
                #[cfg(not(target_arch = "wasm32"))]
                automation::frames::write_manifest(&job.dir, &job.manifest)
                    .map_err(|e| e.message)?;
                Ok(())
            });
            if let Err(e) = stored {
                self.finish_frames(FramesStatus::Paused, Some(e), ctx);
                return;
            }
            job.rendered += 1;
        }
        #[cfg(target_arch = "wasm32")]
        if job.zip.len() > ZIP_LIMIT {
            self.flush_frames_zip(ctx, false);
            ctx.request_repaint();
            return;
        }
        let Some(job) = &mut self.frames_job else {
            return;
        };
        let Some(index) = job.manifest.next_missing(0) else {
            self.finish_frames(FramesStatus::Done, None, ctx);
            return;
        };
        // 這一格：段落時間、固定鏡頭、清掉懸停，再送出擷取請求
        let t = job.plan.clip_time(index);
        self.state.clip = Some(job.clip_id.clone());
        if let Some(seq) = &job.sequence_clip {
            self.state.physics_preview = Some(seq.clone());
        }
        self.state.t = t;
        self.state.set_clock(job.plan.out_time(index));
        self.state.previewing = true;
        self.state.playing = false;
        *self.camera = job.camera.clone();
        *self.hover_sub = None;
        *self.hovered_top_id = None;
        let sink: CaptureSink = Arc::new(Mutex::new(None));
        job.pending = Some((index, sink.clone(), 0));
        let (width, height) = job.size;
        // job 借自 self.frames_job，擷取請求要 &mut self 排出口，先釋放借用。
        drop(job);
        self.request_capture(CaptureRequest { width, height, sink });
        ctx.request_repaint();
    }

    /// 網頁版：把目前累積的影格與 frames.json 打包下載。
    #[cfg(target_arch = "wasm32")]
    fn flush_frames_zip(&mut self, ctx: &egui::Context, last: bool) {
        let Some(job) = &mut self.frames_job else {
            return;
        };
        if job.zip.is_empty() {
            return;
        }
        let mut zip = std::mem::take(&mut job.zip);
        if let Ok(json) = serde_json::to_vec_pretty(&job.manifest) {
            zip.add(automation::frames::MANIFEST, &json);
        }
        job.parts += 1;
        let base = safe_name(&job.clip_name);
        let name = if last && job.parts == 1 {
            format!("{base}_frames.zip")
        } else {
            format!("{base}_frames_part{}.zip", job.parts)
        };
        crate::web::save_bytes(ctx.clone(), name, zip.finish(), false, None);
    }

    /// 結束工作（完成、取消或出錯暫停），寫紀錄並還原畫面狀態。
    fn finish_frames(&mut self, status: FramesStatus, error: Option<String>, ctx: &egui::Context) {
        if let Some(job) = &mut self.frames_job {
            job.manifest.status = status;
        }
        #[cfg(target_arch = "wasm32")]
        self.flush_frames_zip(ctx, true);
        let Some(job) = self.frames_job.take() else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let _ = automation::frames::write_manifest(&job.dir, &job.manifest);
        let r = job.restore;
        self.state.clip = r.clip;
        self.state.physics_preview = r.physics_preview;
        self.state.t = r.t;
        self.state.set_clock(r.t);
        self.state.previewing = r.previewing;
        self.state.playing = false;
        *self.camera = r.camera;
        *self.selection = r.selection;
        *self.selected_instance = r.selected_instance;
        let count = job.manifest.frame_count.to_string();
        let done = job.manifest.done_count().to_string();
        let rendered = job.rendered.to_string();
        let reused = job.reused.to_string();
        #[cfg(not(target_arch = "wasm32"))]
        let path = job.dir.display().to_string();
        #[cfg(target_arch = "wasm32")]
        let path = String::new();
        #[cfg(target_arch = "wasm32")]
        let parts = job.parts.to_string();
        #[cfg(not(target_arch = "wasm32"))]
        let parts = String::new();
        if let Some(e) = error {
            let msg = self.tr_args("err.frames.failed", &[("error", &e)]);
            self.set_err(msg);
        } else {
            let key = match (status, cfg!(target_arch = "wasm32")) {
                (FramesStatus::Done, false) => "msg.frames.done",
                (FramesStatus::Done, true) => "msg.frames.done_web",
                (_, false) => "msg.frames.cancelled",
                (_, true) => "msg.frames.cancelled_web",
            };
            let msg = self.tr_args(
                key,
                &[
                    ("count", &count),
                    ("done", &done),
                    ("path", &path),
                    ("rendered", &rendered),
                    ("reused", &reused),
                    ("parts", &parts),
                ],
            );
            self.set_ok(msg);
        }
        ctx.request_repaint();
    }

    /// 進度視窗：完成格數、總格數與取消。
    pub(crate) fn frames_progress_ui(&mut self, ctx: &egui::Context) {
        if self.mp4_progress_ui(ctx) {
            return;
        }
        let Some(job) = &self.frames_job else {
            return;
        };
        if self.core.save_name_open {
            return;
        }
        let total = job.manifest.frame_count;
        let done = job.done();
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = self.i18n();
        egui::Modal::new(egui::Id::unique("frames_progress")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.frames.progress_title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(job.clip_name.as_str());
            ui.add(
                egui::ProgressBar::new(done as f32 / total.max(1) as f32).text(i18n.t_args(
                    "dialog.frames.progress",
                    &[("done", &done.to_string()), ("total", &total.to_string())],
                )),
            );
            #[cfg(not(target_arch = "wasm32"))]
            ui.label(
                egui::RichText::new(i18n.t_args(
                    "dialog.frames.folder",
                    &[("path", &job.dir.display().to_string())],
                ))
                .size(11.0)
                .color(LIGHT_CAD.muted),
            );
            #[cfg(target_arch = "wasm32")]
            ui.label(
                egui::RichText::new(i18n.t("dialog.frames.zip_note"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
        });
        if cancel && let Some(job) = &mut self.frames_job {
            job.cancel = true;
            ctx.request_repaint();
        }
    }
}

/// 連續圖/MP4 對話框標題與說明（依模式與平台換文案）。
fn frames_dialog_head(ui: &mut egui::Ui, d: &FramesDialog, i18n: &i18n::I18n) {
        ui.set_width(420.0);
        ui.label(
            egui::RichText::new(i18n.t(if d.mp4 {
                "dialog.mp4.title"
            } else {
                "dialog.frames.title"
            }))
            .strong()
            .size(15.0),
        );
        let note = if d.mp4 {
            if cfg!(target_arch = "wasm32") {
                "dialog.mp4.note_web"
            } else {
                "dialog.mp4.note"
            }
        } else if cfg!(target_arch = "wasm32") {
            "dialog.frames.note_web"
        } else {
            "dialog.frames.note"
        };
        ui.label(
            egui::RichText::new(i18n.t(note))
                .size(11.5)
                .color(LIGHT_CAD.muted),
        );
        ui.add_space(4.0);
}

/// 對話框表單：段落、接續匯出、fps、尺寸、MP4 取樣數。
fn frames_dialog_grid(ui: &mut egui::Ui, d: &mut FramesDialog, i18n: &i18n::I18n) {
        egui::Grid::new("frames_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(i18n.t("dialog.frames.clip"));
                let shown = d
                    .clips
                    .iter()
                    .find(|c| c.0 == d.clip)
                    .map(|c| c.1.clone())
                    .unwrap_or_default();
                egui::ComboBox::from_id_salt("frames_clip")
                    .selected_text(shown)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        for (id, name) in &d.clips {
                            ui.selectable_value(&mut d.clip, id.clone(), name.as_str());
                        }
                    });
                ui.end_row();

                ui.label("");
                ui.checkbox(&mut d.sequence, i18n.t("dialog.frames.sequence"))
                    .on_hover_text(i18n.t("dialog.frames.sequence_tip"));
                ui.end_row();

                ui.label(i18n.t("dialog.frames.fps"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut d.fps_text).desired_width(90.0))
                        .on_hover_text(i18n.t("dialog.frames.fps_tip"));
                    for p in ["24", "25", "30", "60"] {
                        if ui.small_button(p).clicked() {
                            d.fps_text = p.to_owned();
                        }
                    }
                });
                ui.end_row();

                ui.label(i18n.t("dialog.frames.size"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut d.width)
                            .range(16..=8192)
                            .speed(4.0),
                    );
                    ui.label("×");
                    ui.add(
                        egui::DragValue::new(&mut d.height)
                            .range(16..=8192)
                            .speed(4.0),
                    );
                    ui.label("px");
                });
                ui.end_row();

                if d.mp4 {
                    ui.label(i18n.t("dialog.mp4.spp"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut d.spp)
                                .range(1..=256)
                                .speed(1.0),
                        )
                        .on_hover_text(i18n.t("dialog.mp4.spp_tip"));
                        for p in [4u32, 16, 64] {
                            if ui.small_button(p.to_string()).clicked() {
                                d.spp = p;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut d.denoise, i18n.t("dialog.mp4.denoise"))
                        .on_hover_text(i18n.t("dialog.mp4.denoise_tip"));
                    ui.end_row();
                }
            });
}

/// 尺寸預設列（目前視口與常用解析度）。
fn frames_dialog_presets(ui: &mut egui::Ui, d: &mut FramesDialog, i18n: &i18n::I18n) {
        ui.horizontal_wrapped(|ui| {
            let (cw, ch) = d.current;
            if ui
                .small_button(i18n.t_args(
                    "dialog.frames.current",
                    &[("w", &cw.to_string()), ("h", &ch.to_string())],
                ))
                .clicked()
            {
                d.width = cw;
                d.height = ch;
            }
            for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
                if ui.small_button(format!("{w}×{h}")).clicked() {
                    d.width = w;
                    d.height = h;
                }
            }
        });
}

/// 對話框狀態列：fps/尺寸/格數錯誤或輸出摘要。
fn frames_dialog_status(ui: &mut egui::Ui, i18n: &i18n::I18n, fps: Option<Fps>, plan: Option<FramePlan>, size_ok: bool, too_many: bool) {
        ui.add_space(2.0);
        let red = egui::Color32::from_rgb(190, 40, 40);
        if fps.is_none() {
            ui.label(
                egui::RichText::new(i18n.t("dialog.frames.invalid_fps"))
                    .size(11.5)
                    .color(red),
            );
        } else if !size_ok {
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.invalid"))
                    .size(11.5)
                    .color(red),
            );
        } else if too_many {
            let max = automation::frames::MAX_FRAMES.to_string();
            ui.label(
                egui::RichText::new(i18n.t_args("dialog.frames.too_many", &[("max", &max)]))
                    .size(11.5)
                    .color(red),
            );
        } else if let Some(p) = plan {
            let count = p.frame_count.to_string();
            let seconds = format!("{:.3}", p.output_duration())
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned();
            ui.label(
                egui::RichText::new(i18n.t_args(
                    "dialog.frames.summary",
                    &[("count", &count), ("seconds", &seconds)],
                ))
                .size(11.5),
            );
        }
}

/// 開始/取消按鈕；Enter 確認受 valid 閘門控制。
fn frames_dialog_buttons(ui: &mut egui::Ui, d: &FramesDialog, i18n: &i18n::I18n, valid: bool, confirm: &mut bool, cancel: &mut bool) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            *confirm &= valid;
            *confirm |= ui
                .add_enabled(
                    valid,
                    egui::Button::new(i18n.t(if d.mp4 {
                        "dialog.mp4.start"
                    } else {
                        "dialog.frames.start"
                    })),
                )
                .clicked();
            *cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
        });
}

/// 目前鏡頭的方向（目標→相機）與畫面上方，供 CPU 算繪取景。
pub(crate) fn camera_dir_up(camera: &Camera) -> ([f64; 3], [f64; 3]) {
    let d = camera.pos - camera.target;
    let len = d.length() as f64;
    let dir = if len > 1e-9 {
        [
            d.x as f64 / len,
            d.y as f64 / len,
            d.z as f64 / len,
        ]
    } else {
        [0.0, -1.0, 0.0]
    };
    let f = [-dir[0], -dir[1], -dir[2]];
    let z = if dir[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 1e-12 {
            [v[0] / l, v[1] / l, v[2] / l]
        } else {
            v
        }
    };
    let r = norm(cross(f, z));
    (dir, norm(cross(r, f)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use viewport_gpu::CapturedImage;

    fn recorded(app: &mut App) {
        crate::anim_export_ui::tests::recorded(app);
    }

    #[test]
    fn 名稱轉成可用的資料夾名() {
        assert_eq!(safe_name("開門/抽屜: 1"), "開門_抽屜_ 1");
        assert_eq!(safe_name("  ..  "), "frames");
        assert_eq!(safe_name("Door"), "Door");
    }

    #[test]
    fn 逐格擷取_寫檔_續做_取消() {
        let mut app = App::new();
        recorded(&mut app);
        let clip = app.doc().anim_clips[0].clone();
        *app.selection_mut() = vec!["keep".into()];
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("d123-frames-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fps = Fps::new(10, 1).unwrap();
        let plan = FramePlan::new(&clip, fps);
        let size = (32, 24);
        let camera = app.camera.clone();
        let id = app.frames_job_id(&clip, size, fps, &camera);
        let manifest = FramesManifest::new(&clip, &plan, size, RENDERER, id, "test");
        let restore = Restore {
            clip: None,
            t: 0.0,
            previewing: false,
            camera: camera.clone(),
            selection: std::mem::take(app.selection_mut()),
            selected_instance: None,
            physics_preview: None,
        };
        app.anim_output.frames_job = Some(FramesJob {
            clip_id: clip.id.clone(),
            sequence_clip: None,
            clip_name: clip.name.clone(),
            plan,
            manifest,
            size,
            camera,
            dir: dir.clone(),
            pending: None,
            rendered: 0,
            reused: 0,
            cancel: false,
            restore,
        });
        let total = plan.frame_count;
        assert!(total >= 2);
        let mut out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            app.frames_progress_ui(ui.ctx());
        });
        out.textures_delta.clear();
        let mut seen = Vec::new();
        for _ in 0..(total * 2 + 4) {
            app.frames_tick(&ctx);
            // 擷取請求要給視口；測試裡直接把影像放進回傳槽
            let req = app.chrome.take_shot_request();
            let Some(job) = &app.anim_output.frames_job else { break };
            let Some((i, _, _)) = &job.pending else {
                continue;
            };
            let req = req.expect("每格都要送出擷取請求");
            assert_eq!((req.width, req.height), size);
            assert!((app.anim.t - plan.clip_time(*i)).abs() < 1e-12);
            assert!(app.anim.previewing);
            seen.push(*i);
            let shade = (*i * 7 % 255) as u8;
            *req.sink.lock().unwrap() = Some(Ok(CapturedImage {
                width: 32,
                height: 24,
                rgba: vec![shade; 32 * 24 * 4],
            }));
        }
        assert!(app.anim_output.frames_job.is_none(), "做完要結束");
        assert_eq!(seen, (0..total).collect::<Vec<_>>(), "不重複不遺漏");
        assert_eq!(
            *app.selection(),
            vec!["keep".to_string()],
            "選取要還原"
        );
        let m = automation::frames::read_manifest(&dir).unwrap();
        assert_eq!(m.status, FramesStatus::Done);
        assert_eq!(m.completed_file_ranges, vec![[1, total]]);
        assert_eq!(m.renderer, "viewport");
        let mut m2 = m.clone();
        assert_eq!(automation::frames::verify_existing(&dir, &mut m2), total);
        assert!(app.status().contains(&total.to_string()), "{}", app.status());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 對話框與進度視窗畫得出來() {
        let mut app = App::new();
        recorded(&mut app);
        app.open_frames_dialog();
        assert!(app.anim_output.frames_dialog.is_some());
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.frames_dialog_ui(ui.ctx());
        });
        out.textures_delta.clear();
        assert!(app.anim_output.frames_dialog.is_some());
    }
    #[test]
    fn mp4_對話框畫得出來() {
        let mut app = App::new();
        recorded(&mut app);
        app.open_mp4_dialog();
        let d = app.anim_output.frames_dialog.as_ref().expect("MP4 對話框要開得出來");
        assert!(d.mp4);
        assert_eq!((d.width, d.height, d.spp), (1280, 720, 16));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.frames_dialog_ui(ui.ctx());
        });
        out.textures_delta.clear();
        assert!(app.anim_output.frames_dialog.is_some());
    }

}
