//! 解說匯出影片的 adapter：照觀看的流程自己播一遍，一格一格拍下來。
//!
//! 每一幀：`film_clock`（時間走一格）→ `film_tick`（收上一格）→ 動畫、鏡頭照常推進 → `film_shoot`（拍這一格）。
//! 還沒收到影像或形狀還沒算好時，時間不走，所以電腦再慢，影片的速度都正確。

use super::state::App;
use crate::interact::guide_film::{Before, Film, FilmDialog, FilmError, FilmWant, Look, progress};
use crate::interact::guide_watch::Phase;
use eframe::egui;
use geom::guide::{GuideStep, Leave};
use session::Command;
use std::path::PathBuf;
use viewport_gpu::CaptureRequest;

impl App {
    /// 開對話框。
    pub(super) fn film_open(&mut self) {
        self.guide_keep_text();
        let doc = &self.session.doc;
        if doc.guide_shown().next().is_none() {
            return self.set_err(self.tr("err.film.empty").to_owned());
        }
        self.guide.film_dialog = Some(FilmDialog {
            want: FilmWant { lang: self.guide.lang, tall: false, short: 720 },
            bilingual: doc.guide.bilingual(),
            secs: doc.guide_film_secs(),
            choices: doc.guide.steps.iter().map(|s| s.next.choices().len()).sum(),
        });
    }

    /// 對話框與進度；要在 3D 畫面之前。
    pub(super) fn film_ui(&mut self, ctx: &egui::Context) {
        if let Some(film) = &self.guide.film {
            if progress(ctx, &self.i18n, film) {
                self.film_end();
                self.set_ok(self.tr("msg.film.cancelled").to_owned());
            }
            return;
        }
        let Some(dialog) = &mut self.guide.film_dialog else { return };
        let Some(start) = dialog.ui(ctx, &self.i18n) else { return };
        let want = dialog.want;
        self.guide.film_dialog = None;
        if let Some(path) = start.then(|| self.film_path()).flatten() {
            self.film_start(ctx, want, path);
        }
    }

    /// 桌面先選存在哪裡，網頁做好才下載。
    fn film_path(&self) -> Option<PathBuf> {
        let stem = self.file.current_file.as_deref().and_then(|p| p.file_stem());
        let name = stem.map_or("guide".into(), |s| s.to_string_lossy().into_owned()) + ".mp4";
        #[cfg(target_arch = "wasm32")]
        {
            Some(name.into())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut path = rfd::FileDialog::new().add_filter("MP4", &["mp4"]).set_file_name(name).save_file()?;
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) {
                path.as_mut_os_string().push(".mp4");
            }
            Some(path)
        }
    }

    fn film_start(&mut self, ctx: &egui::Context, want: FilmWant, path: PathBuf) {
        let Some(first) = self.session.doc.guide_shown().next().map(|(i, _)| i) else { return };
        let before = Before {
            scene: self.session.doc.scenes().active().to_owned(),
            camera: self.camera.clone(),
            flat: self.shots.flat,
            viewing: self.shots.viewing.clone(),
            current: self.guide.current.clone(),
            selection: self.session.selection.clone(),
        };
        let mut film = match Film::new(want, path, ctx.input(|i| i.time), self.session.doc.guide_film_secs()) {
            Ok(film) => film,
            Err(e) => return self.film_failed(&e),
        };
        film.before = Some(before);
        self.watch_from(first);
        // 不能看時原因已經顯示
        let Some(watch) = &mut self.guide.watch else { return };
        (watch.lang, watch.auto, watch.muted) = (want.lang, false, false);
        self.guide.film = Some(film);
        ctx.request_repaint();
    }

    /// 影片播到第 `index` 步之後是哪一步。
    pub(super) fn film_after(&self, index: usize) -> Option<&GuideStep> {
        self.session.doc.guide_shown().find(|(i, _)| *i > index).map(|(_, step)| step)
    }

    /// 影片的形狀；鏡頭照這個取景，不照視窗。
    pub(super) fn film_size(&self) -> Option<egui::Vec2> {
        self.guide.film.as_ref().map(Film::stage)
    }

    /// 每幀最先：做影片時畫面上的時間一格一格走。
    pub(super) fn film_clock(&mut self, raw: &mut egui::RawInput) {
        let Some(film) = &mut self.guide.film else {
            let shift = self.guide.clock_shift;
            raw.time = raw.time.map(|t| t + shift);
            return;
        };
        let step = film.advance();
        if let Some(time) = raw.time {
            self.guide.clock_shift = film.clock - time;
        }
        (raw.time, raw.predicted_dt) = (Some(film.clock), step as f32);
        // 兩指手勢不經過進度視窗，會直接轉動畫面
        raw.events.retain(|e| !matches!(e, egui::Event::Touch { .. }));
    }

    /// 收上一格；在動畫與鏡頭推進之前。
    pub(super) fn film_tick(&mut self, ctx: &egui::Context) {
        let Some(film) = &mut self.guide.film else { return };
        ctx.request_repaint();
        let Err(e) = film.develop() else { return };
        self.film_end();
        let why = match e {
            FilmError::Silent => self.tr("err.frames.timeout").to_owned(),
            FilmError::Other(e) => e,
        };
        self.film_failed(&why);
    }

    /// 拍這一格，或播完了存檔；在動畫與鏡頭推進之後、3D 畫面之前。
    pub(super) fn film_shoot(&mut self, ctx: &egui::Context) {
        let Some(film) = &self.guide.film else { return };
        if film.waiting() {
            return;
        }
        let settling = film.settling();
        let (stage, size) = (film.stage(), film.want.size());
        let Some((_, step)) = self.watch_step() else {
            // 場景不見了，原因已經顯示
            self.film_end();
            return;
        };
        let (stay, text) = (self.session.doc.step_look(step).secs, step.say(film.want.lang).to_owned());
        let Some(watch) = &self.guide.watch else { return };
        let (phase, dark) = (watch.phase, watch.dark);
        if watch.over(stay) && self.watch_leave() == Some(Leave::End) {
            return self.film_save(ctx);
        }
        if phase == Phase::Load || settling && !self.travel_ready() {
            if let Some(film) = &mut self.guide.film {
                film.settle();
            }
            return;
        }
        let look = Look { mark: self.guide_tip(stage), dark, text };
        let voice = self.guide_heard().voice;
        let Some(film) = &mut self.guide.film else { return };
        let sink = film.shoot(look, voice);
        self.chrome.request_capture(CaptureRequest { width: size[0], height: size[1], sink });
    }

    fn film_save(&mut self, ctx: &egui::Context) {
        let Some(film) = self.film_end() else { return };
        let path = film.path.clone();
        let bytes = match film.finish(&self.session.doc.guide) {
            Ok(bytes) => bytes,
            Err(e) => return self.film_failed(&e),
        };
        let shown = path.display().to_string();
        let done = self.tr_args("msg.film.done", &[("path", &shown)]);
        #[cfg(target_arch = "wasm32")]
        crate::web::save_bytes(ctx.clone(), shown, bytes, false, Some(done));
        #[cfg(not(target_arch = "wasm32"))]
        {
            ctx.request_repaint();
            match std::fs::write(&path, bytes) {
                Ok(()) => self.set_ok(done),
                Err(e) => self.film_failed(&e.to_string()),
            }
        }
    }

    /// 收起影片，畫面回到開始之前的樣子。
    fn film_end(&mut self) -> Option<Film> {
        let mut film = self.guide.film.take()?;
        self.watch_end();
        self.act_drop();
        self.anim.home();
        if let Some(before) = film.before.take() {
            if before.scene != self.session.doc.scenes().active() {
                self.exec(Command::SwitchScene { id: before.scene });
            }
            self.pending_fit = false;
            self.camera = before.camera;
            (self.shots.flat, self.shots.viewing) = (before.flat, before.viewing);
            self.guide.current = before.current;
            self.session.selection = before.selection;
        }
        Some(film)
    }

    fn film_failed(&mut self, why: &str) {
        self.set_err(self.tr_args("err.film.failed", &[("error", why)]));
    }
}

#[cfg(test)]
#[path = "guide_film_ui_tests.rs"]
mod tests;
