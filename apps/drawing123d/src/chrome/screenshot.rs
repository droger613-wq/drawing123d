//! 截圖與單張擬真渲染：解析度對話框、離屏擷取流程與 PNG 編碼。
//!
//! Shot/ShotDialog/StillJob 與尺寸上限同檔：狀態形狀和推進它的
//! 流程一起看，ChromeState 只持有它們。

use super::ChromeCtx;
use egui::Color32;
use egui::Context;
use egui::Rect;
use std::sync::Arc;
use std::sync::Mutex;
use viewport_egui::CaptureRequest;
use viewport_egui::{CaptureSink, CapturedImage};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shot {
    #[default]
    Idle,
    /// 已確認解析度，等離屏擷取讀回（期間隱藏浮動控制項）。
    Waiting,
}

/// 截圖解析度對話框狀態（0.30.6）。
pub(super) struct ShotDialog {
    pub(super) width: u32,
    pub(super) height: u32,
    /// 開對話框時的目前顯示解析度（實體像素），預設值與比例基準。
    pub(super) current: (u32, u32),
    pub(super) keep_aspect: bool,
    /// true = 單張圖 CPU 路徑追蹤擬真渲染（0.36.0）；false = GPU 截圖。
    pub(super) cpu: bool,
    pub(super) spp: u32,
    pub(super) denoise: bool,
}

/// 單張 CPU 擬真渲染背景工作（桌面；WASM 同步算完直接下載）。
pub(super) struct StillJob {
    pub(super) rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
    pub(super) path: std::path::PathBuf,
}

pub(super) const SHOT_MIN: u32 = 16;
pub(super) const SHOT_MAX: u32 = 8192;
/// 總像素上限（32MP，含 7680×4320）：MSAA 離屏目標記憶體考量，
/// 實際還受 GPU max_texture_dimension_2d 限制（擷取時再檢查）。
const SHOT_MAX_PIXELS: u64 = 33_554_432;

pub(crate) fn shot_size_valid(width: u32, height: u32) -> bool {
    (SHOT_MIN..=SHOT_MAX).contains(&width)
        && (SHOT_MIN..=SHOT_MAX).contains(&height)
        && u64::from(width) * u64::from(height) <= SHOT_MAX_PIXELS
}


impl ChromeCtx<'_> {
    /// 截圖流程（0.30.6）：解析度對話框 → 離屏重算擷取 → 存 PNG。
    /// 對話框開著時只畫對話框；確認後把請求交給下一幀視口 callback
    /// 以請求解析度重算（超過顯示解析度也清晰），讀回完成再存檔。
    // 截圖是跨幀流程：請求先登記、下一幀擷取、再編碼存檔，
    // drive 每幀推進一步，避免在 UI 繪製中途同步等 GPU。
    pub(crate) fn drive_screenshot(&mut self, ctx: &Context, stage: Rect) {
        if self.still_progress_ui(ctx) {
            return;
        }
        if self.state.shot_dialog.is_some() {
            self.shot_dialog_ui(ctx);
            return;
        }
        if self.state.shot != Shot::Waiting {
            return;
        }
        let result = self
            .state
            .shot_sink
            .as_ref()
            .and_then(|sink| sink.lock().ok().and_then(|mut s| s.take()));
        let Some(result) = result else {
            // WASM 讀回是非同步 callback；等太久（GPU 遺失等）就報錯，
            // 不要永遠卡在隱藏浮動控制項的狀態。
            self.state.shot_wait_frames += 1;
            if self.state.shot_wait_frames > 900 {
                self.state.shot = Shot::Idle;
                self.state.shot_sink = None;
                let msg =
                    self.tr_args("err.shot.failed", &[("error", self.tr("err.shot.timeout"))]);
                self.queue_set_err(msg);
            } else {
                ctx.request_repaint();
            }
            return;
        };
        self.state.shot = Shot::Idle;
        self.state.shot_sink = None;
        let image = match result {
            Ok(image) => image,
            Err(e) => {
                let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                self.queue_set_err(msg);
                return;
            }
        };
        let empty = self.tr("err.shot.empty");
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.shot.filter"), &["png"])
                .set_file_name("Drawing123D.png")
                .save_file()
            else {
                return;
            };
            match encode_png_bytes(&image, empty)
                .and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()))
            {
                Ok(()) => {
                    let shown = path.display().to_string();
                    let msg = self.tr_args("msg.shot.saved", &[("path", &shown)]);
                    self.queue_set_ok(msg);
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                    self.queue_set_err(msg);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            match encode_png_bytes(&image, empty) {
                Ok(bytes) => {
                    let msg = self.tr_args("msg.shot.saved", &[("path", "Drawing123D.png")]);
                    crate::web::save_bytes(
                        ctx.clone(),
                        "Drawing123D.png".into(),
                        bytes,
                        false,
                        Some(msg),
                    );
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                    self.queue_set_err(msg);
                }
            }
        }
        let _ = stage;
    }

    /// 截圖解析度對話框：寬高可改、預設目前顯示解析度、常用預設。
    fn shot_dialog_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.state.shot_dialog.take() else {
            return;
        };
        let mut confirm = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let valid = shot_size_valid(d.width, d.height)
            && (!d.cpu || (d.width <= 4096 && d.height <= 4096 && d.width >= 64 && d.height >= 64));
        let i18n = self.i18n();
        egui::Modal::new(egui::Id::unique("shot_dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.title"))
                    .strong()
                    .size(15.0),
            );
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.note"))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(i18n.t("dialog.shot.width"));
                let w_resp = ui.add(
                    egui::DragValue::new(&mut d.width)
                        .range(SHOT_MIN..=SHOT_MAX)
                        .speed(4.0),
                );
                ui.label("×");
                ui.label(i18n.t("dialog.shot.height"));
                let h_resp = ui.add(
                    egui::DragValue::new(&mut d.height)
                        .range(SHOT_MIN..=SHOT_MAX)
                        .speed(4.0),
                );
                ui.label("px");
                if d.keep_aspect && d.current.0 > 0 && d.current.1 > 0 {
                    let aspect = d.current.0 as f32 / d.current.1 as f32;
                    if w_resp.changed() {
                        d.height =
                            ((d.width as f32 / aspect).round() as u32).clamp(SHOT_MIN, SHOT_MAX);
                    } else if h_resp.changed() {
                        d.width =
                            ((d.height as f32 * aspect).round() as u32).clamp(SHOT_MIN, SHOT_MAX);
                    }
                }
            });
            ui.checkbox(&mut d.keep_aspect, i18n.t("dialog.shot.keep_aspect"));
            ui.add_space(2.0);
            // 可見按鈕：切換成單張 CPU 擬真渲染（再按一次回 GPU 截圖）
            if ui
                .selectable_label(d.cpu, i18n.t("dialog.shot.cpu"))
                .on_hover_text(i18n.t("dialog.shot.cpu_tip"))
                .clicked()
            {
                d.cpu = !d.cpu;
                if d.cpu {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        d.width = d.width.min(1920);
                        d.height = d.height.min(1080);
                        d.spp = 16;
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        d.width = d.width.min(640);
                        d.height = d.height.min(360);
                        d.spp = 4;
                    }
                }
            }
            if d.cpu {
                ui.horizontal(|ui| {
                    ui.label(i18n.t("dialog.mp4.spp"));
                    ui.add(egui::DragValue::new(&mut d.spp).range(1..=256).speed(1.0))
                        .on_hover_text(i18n.t("dialog.mp4.spp_tip"));
                    for p in [4u32, 16, 64] {
                        if ui.small_button(p.to_string()).clicked() {
                            d.spp = p;
                        }
                    }
                });
                ui.checkbox(&mut d.denoise, i18n.t("dialog.mp4.denoise"))
                    .on_hover_text(i18n.t("dialog.mp4.denoise_tip"));
                ui.label(
                    egui::RichText::new(i18n.t(if cfg!(target_arch = "wasm32") {
                        "dialog.shot.cpu_note_web"
                    } else {
                        "dialog.shot.cpu_note"
                    }))
                    .size(11.5)
                    .color(ui_kit::LIGHT_CAD.muted),
                );
            }
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(i18n.t("dialog.shot.presets"))
                    .size(11.0)
                    .weak(),
            );
            ui.horizontal_wrapped(|ui| {
                let (cw, ch) = d.current;
                if ui
                    .button(i18n.t_args(
                        "dialog.shot.current",
                        &[("w", &cw.to_string()), ("h", &ch.to_string())],
                    ))
                    .clicked()
                {
                    d.width = cw;
                    d.height = ch;
                }
                for (w, h) in [
                    (1280, 720),
                    (1920, 1080),
                    (2560, 1440),
                    (3840, 2160),
                    (1080, 1080),
                ] {
                    if ui.button(format!("{w}×{h}")).clicked() {
                        d.width = w;
                        d.height = h;
                    }
                }
            });
            if !valid {
                ui.label(
                    egui::RichText::new(i18n.t("dialog.shot.invalid"))
                        .size(11.5)
                        .color(Color32::from_rgb(190, 40, 40)),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                confirm |= ui
                    .add_enabled(
                        valid,
                        egui::Button::new(i18n.t(if d.cpu {
                            "dialog.shot.cpu_start"
                        } else {
                            "dialog.confirm.ok"
                        })),
                    )
                    .clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        let valid = shot_size_valid(d.width, d.height)
            && (!d.cpu
                || (d.width <= 4096 && d.height <= 4096 && d.width >= 64 && d.height >= 64));
        if cancel {
            // 對話框已 take 出來，丟棄即關閉
        } else if confirm && valid {
            if d.cpu {
                self.start_still(d, ctx);
                return;
            }
            let sink: CaptureSink = Arc::new(Mutex::new(None));
            self.state.shot_sink = Some(sink.clone());
            self.state.shot_request = Some(CaptureRequest {
                width: d.width,
                height: d.height,
                sink,
            });
            self.state.shot = Shot::Waiting;
            self.state.shot_wait_frames = 0;
            ctx.request_repaint();
        } else {
            self.state.shot_dialog = Some(d);
        }
    }

    /// 單張圖 CPU 擬真渲染（0.36.0）：目前鏡頭方向、文件副本，匯出 PNG。
    fn start_still(&mut self, d: ShotDialog, ctx: &Context) {
        if self.state.still_job.is_some() {
            return;
        }
        let (dir, up) = crate::anim_frames::camera_dir_up(self.core.camera);
        let opts = automation::snapshot::StillOptions {
            width: d.width,
            height: d.height,
            spp: d.spp,
            denoise: d.denoise,
            dir,
            up,
        };
        let doc = self.doc().clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            let Some(path) = rfd::FileDialog::new()
                .add_filter(self.tr("dialog.shot.filter"), &["png"])
                .set_file_name("Drawing123D-render.png")
                .save_file()
            else {
                return;
            };
            let (tx, rx) = std::sync::mpsc::channel();
            self.state.still_job = Some(StillJob { rx, path });
            std::thread::spawn(move || {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                let r = automation::snapshot::render_png_doc(&doc, &mut api.kernel, &opts)
                    .map_err(|e| e.message);
                let _ = tx.send(r);
            });
            let m = self.tr("msg.shot.cpu_running").to_owned();
            self.queue_set_ok(m);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            match automation::snapshot::render_png_doc(&doc, &mut api.kernel, &opts) {
                Ok(bytes) => {
                    let msg = self.tr_args(
                        "msg.shot.saved",
                        &[("path", "Drawing123D-render.png")],
                    );
                    crate::web::save_bytes(
                        ctx.clone(),
                        "Drawing123D-render.png".into(),
                        bytes,
                        false,
                        Some(msg),
                    );
                }
                Err(e) => {
                    let msg = self.tr_args("err.shot.failed", &[("error", &e.message)]);
                    self.queue_set_err(msg);
                }
            }
        }
    }

    fn still_progress_ui(&mut self, ctx: &Context) -> bool {
        let Some(job) = &self.state.still_job else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let job = self.state.still_job.take().unwrap();
                match result.and_then(|bytes| {
                    std::fs::write(&job.path, bytes).map_err(|e| e.to_string())
                }) {
                    Ok(()) => {
                        let shown = job.path.display().to_string();
                        let msg = self.tr_args("msg.shot.saved", &[("path", &shown)]);
                        self.queue_set_ok(msg);
                    }
                    Err(e) => {
                        let msg = self.tr_args("err.shot.failed", &[("error", &e)]);
                        self.queue_set_err(msg);
                    }
                }
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.state.still_job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let i18n = self.i18n();
                egui::Modal::new(egui::Id::unique("still_progress")).show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        egui::RichText::new(i18n.t("dialog.shot.cpu_progress"))
                            .strong()
                            .size(15.0),
                    );
                    ui.add(egui::ProgressBar::new(0.0).animate(true));
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        true
    }
}

// PNG 編碼獨立成函式供動畫影格共用（anim_frames 經 chrome 重新匯出），
// 兩邊輸出格式一致。
pub(crate) fn encode_png_bytes(image: &CapturedImage, empty_msg: &str) -> Result<Vec<u8>, String> {
    if image.width == 0
        || image.height == 0
        || image.rgba.len() != (image.width as usize) * (image.height as usize) * 4
    {
        return Err(empty_msg.to_owned());
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, image.width, image.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&image.rgba))
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}
