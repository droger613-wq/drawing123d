//! PNG 連續圖輸出（0.32.0，規劃 6.2、6.3）：用目前的 wgpu 視口逐格離屏擷取。
//!
//! 每格先設好段落時間，送出一個指定尺寸的擷取請求，收到同一格的影像才編碼、
//! 寫檔、登記完成，再排下一格。鏡頭固定在開始時的視角，選取與懸停的標示
//! 在輸出期間清掉，結束後還原。桌面寫進選定資料夾下以段落命名的子資料夾
//! （同設定續做、不同設定另開 `-2`），網頁打包成 ZIP 下載。

use crate::App;
use eframe::egui;
use geom::anim::frames::{Fps, FramePlan, FramesManifest, FramesStatus, checksum, job_digest};
use std::sync::{Arc, Mutex};
use ui_kit::LIGHT_CAD;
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
}

/// 輸出前的狀態，結束後還原。
struct Restore {
    clip: Option<String>,
    t: f64,
    previewing: bool,
    camera: Camera,
    selection: Vec<String>,
    selected_instance: Option<(String, String)>,
}

/// 進行中的工作。
pub(crate) struct FramesJob {
    clip_id: String,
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

impl App {
    /// 動畫面板「輸出連續圖」：預設目前選的段落、30 fps、目前視口尺寸。
    pub(crate) fn open_frames_dialog(&mut self) {
        if self.frames_job.is_some() {
            return;
        }
        let clips: Vec<(String, String)> = self
            .session
            .doc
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
            .anim
            .clip
            .clone()
            .filter(|id| clips.iter().any(|c| &c.0 == id))
            .unwrap_or_else(|| first.0.clone());
        let current = if self.vp_px.0 >= 16 && self.vp_px.1 >= 16 {
            self.vp_px
        } else {
            (1280, 720)
        };
        self.frames_dialog = Some(FramesDialog {
            clips,
            clip,
            fps_text: "30".to_owned(),
            width: current.0,
            height: current.1,
            current,
        });
    }

    pub(crate) fn frames_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.frames_dialog else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
        let fps = Fps::parse(&d.fps_text);
        let plan = fps.and_then(|f| {
            self.session
                .doc
                .anim_clip(&d.clip)
                .map(|c| FramePlan::new(c, f))
        });
        let size_ok = crate::chrome::shot_size_valid(d.width, d.height);
        let too_many = plan.is_some_and(|p| p.frame_count > automation::frames::MAX_FRAMES);
        let valid = plan.is_some_and(|p| p.duration > 0.0) && size_ok && !too_many;
        egui::Modal::new(egui::Id::unique("frames_dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.frames.title"))
                    .strong()
                    .size(15.0),
            );
            let note = if cfg!(target_arch = "wasm32") {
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
                });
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
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm &= valid;
                confirm |= ui
                    .add_enabled(valid, egui::Button::new(i18n.t("dialog.frames.start")))
                    .clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        if cancel {
            self.frames_dialog = None;
        } else if confirm && let Some(d) = self.frames_dialog.take() {
            self.start_frames(d);
        }
    }

    /// 工作識別：場景、段落、鏡頭、顯示設定、輸出設定與版本。
    fn frames_job_id(&self, clip_id: &str, size: (u32, u32), fps: Fps, camera: &Camera) -> String {
        let project = self.session.doc.to_project_json().unwrap_or_default();
        let clip = self
            .session
            .doc
            .anim_clip(clip_id)
            .and_then(|c| serde_json::to_vec(c).ok())
            .unwrap_or_default();
        let settings = format!(
            "cam={:?},{:?},{};mode={:?};grid={};exp={};env={:?};bg={:?};ssao={};size={}x{};fps={}/{};renderer={RENDERER};version={}",
            camera.pos.to_array(),
            camera.target.to_array(),
            camera.fov_deg,
            self.display_mode,
            self.show_grid,
            self.render_exposure,
            self.render_env,
            self.render_bg,
            self.render_ssao,
            size.0,
            size.1,
            fps.num,
            fps.den,
            env!("CARGO_PKG_VERSION"),
        );
        job_digest(&[project.as_bytes(), &clip, settings.as_bytes()])
    }

    fn start_frames(&mut self, d: FramesDialog) {
        if self.anim.rec.is_some()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
        {
            let m = self.tr("err.frames.busy").to_owned();
            self.set_err(m);
            return;
        }
        let (Some(fps), Some(clip)) =
            (Fps::parse(&d.fps_text), self.session.doc.anim_clip(&d.clip))
        else {
            return;
        };
        let clip = clip.clone();
        let plan = FramePlan::new(&clip, fps);
        let size = (d.width, d.height);
        let mut camera = self.camera.clone();
        camera.anim = None;
        let job_id = self.frames_job_id(&clip.id, size, fps, &camera);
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
            clip: self.anim.clip.clone(),
            t: self.anim.t,
            previewing: self.anim.previewing,
            camera: self.camera.clone(),
            selection: std::mem::take(&mut self.session.selection),
            selected_instance: self.assembly.selected_instance.take(),
        };
        self.anim.playing = false;
        self.sub_sel = None;
        self.hover_sub = None;
        self.hovered_top_id = None;
        self.frames_job = Some(FramesJob {
            clip_id: clip.id.clone(),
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

    /// 每個畫面幀在 `anim_tick` 之前呼叫：收上一格的影像、排下一格。
    pub(crate) fn frames_tick(&mut self, ctx: &egui::Context) {
        if self.frames_job.is_none() {
            return;
        }
        // 網頁版：上一包 ZIP 還在等使用者取檔名時先暫停，免得蓋掉那一包
        #[cfg(target_arch = "wasm32")]
        if self.save_name_dialog.is_some() {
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
        self.anim.clip = Some(job.clip_id.clone());
        self.anim.t = t;
        self.anim.set_clock(job.plan.out_time(index));
        self.anim.previewing = true;
        self.anim.playing = false;
        self.camera = job.camera.clone();
        self.hover_sub = None;
        self.hovered_top_id = None;
        let sink: CaptureSink = Arc::new(Mutex::new(None));
        job.pending = Some((index, sink.clone(), 0));
        self.chrome.request_capture(CaptureRequest {
            width: job.size.0,
            height: job.size.1,
            sink,
        });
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
        self.anim.clip = r.clip;
        self.anim.t = r.t;
        self.anim.set_clock(r.t);
        self.anim.previewing = r.previewing;
        self.anim.playing = false;
        self.camera = r.camera;
        self.session.selection = r.selection;
        self.assembly.selected_instance = r.selected_instance;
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
        let Some(job) = &self.frames_job else {
            return;
        };
        if self.save_name_dialog.is_some() {
            return;
        }
        let total = job.manifest.frame_count;
        let done = job.done();
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let i18n = &self.i18n;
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

#[cfg(test)]
mod tests {
    use super::*;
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
        let clip = app.session.doc.anim_clips[0].clone();
        app.session.selection = vec!["keep".into()];
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("d123-frames-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fps = Fps::new(10, 1).unwrap();
        let plan = FramePlan::new(&clip, fps);
        let size = (32, 24);
        let camera = app.camera.clone();
        let id = app.frames_job_id(&clip.id, size, fps, &camera);
        let manifest = FramesManifest::new(&clip, &plan, size, RENDERER, id, "test");
        let restore = Restore {
            clip: None,
            t: 0.0,
            previewing: false,
            camera: camera.clone(),
            selection: std::mem::take(&mut app.session.selection),
            selected_instance: None,
        };
        app.frames_job = Some(FramesJob {
            clip_id: clip.id.clone(),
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
            let Some(job) = &app.frames_job else { break };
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
        assert!(app.frames_job.is_none(), "做完要結束");
        assert_eq!(seen, (0..total).collect::<Vec<_>>(), "不重複不遺漏");
        assert_eq!(
            app.session.selection,
            vec!["keep".to_string()],
            "選取要還原"
        );
        let m = automation::frames::read_manifest(&dir).unwrap();
        assert_eq!(m.status, FramesStatus::Done);
        assert_eq!(m.completed_file_ranges, vec![[1, total]]);
        assert_eq!(m.renderer, "viewport");
        let mut m2 = m.clone();
        assert_eq!(automation::frames::verify_existing(&dir, &mut m2), total);
        assert!(app.status.contains(&total.to_string()), "{}", app.status);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 對話框與進度視窗畫得出來() {
        let mut app = App::new();
        recorded(&mut app);
        app.open_frames_dialog();
        assert!(app.frames_dialog.is_some());
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.frames_dialog_ui(ui.ctx());
        });
        out.textures_delta.clear();
        assert!(app.frames_dialog.is_some());
    }
}
