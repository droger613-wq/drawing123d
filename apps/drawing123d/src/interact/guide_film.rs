//! 解說匯出影片：對話框，以及做到哪一格。怎麼播在 `app/guide_film_ui.rs`，和觀看時走同樣的流程。

use super::guide_caption::{MarkLabel, subtitle};
use super::guide_panel::TOUCH;
use crate::overlay::Overlay;
use eframe::egui::{self, Color32, Id, Modal, ProgressBar, RichText, Ui, Vec2};
use geom::guide::Guide;
use geom::viewer_html::ViewerLang;
use i18n::I18n;
use movie::{Movie, Part, mix};
use ui_kit::LIGHT_CAD;
use viewport::Camera;
use viewport_gpu::CaptureSink;

pub(crate) const FPS: u32 = 30;
/// 短邊當成這麼多點寬，字幕在手機上才看得清楚。
const SHORT: f32 = 420.0;
/// 3D 畫面這麼多次還沒回傳就放棄。
const WAIT_LIMIT: u32 = 900;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FilmWant {
    /// 字幕與旁白的語言。
    pub(crate) lang: ViewerLang,
    pub(crate) tall: bool,
    /// 短邊幾點：720 或 1080。
    pub(crate) short: u32,
}

impl FilmWant {
    pub(crate) fn size(self) -> [u32; 2] {
        let long = self.short * 16 / 9;
        if self.tall { [self.short, long] } else { [long, self.short] }
    }
}

pub(crate) struct FilmDialog {
    pub(crate) want: FilmWant,
    /// 兩種語言都有寫，才要選。
    pub(crate) bilingual: bool,
    pub(crate) secs: f64,
    /// 不會出現在影片裡的選項有幾個。
    pub(crate) choices: usize,
}

impl FilmDialog {
    /// 按了開始是 `Some(true)`，取消是 `Some(false)`。
    pub(crate) fn ui(&mut self, ctx: &egui::Context, i18n: &I18n) -> Option<bool> {
        let t = |key: &str| i18n.t(&format!("dialog.film.{key}")).to_owned();
        let (mut start, mut cancel) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        Modal::new(Id::unique("guide_film_dialog")).show(ctx, |ui| {
            // 手機螢幕比 400 窄，留出邊界才不會切掉文字
            ui.set_width(400.0_f32.min(ctx.content_rect().width() - 32.0));
            ui.spacing_mut().interact_size.y = TOUCH;
            ui.label(RichText::new(t("title")).strong().size(15.0));
            ui.label(RichText::new(t("note")).size(11.5).color(LIGHT_CAD.muted));
            ui.add_space(6.0);
            if self.bilingual {
                let langs = [(ViewerLang::ZhTw, t("lang_zh")), (ViewerLang::En, t("lang_en"))];
                pick(ui, &t("lang"), &mut self.want.lang, langs);
            }
            pick(ui, &t("shape"), &mut self.want.tall, [(false, t("wide")), (true, t("tall"))]);
            pick(ui, &t("quality"), &mut self.want.short, [720, 1080].map(|v| (v, format!("{v}p"))));
            ui.add_space(6.0);
            let whole = self.secs.round().max(1.0) as u64;
            let time = [("min", (whole / 60).to_string()), ("sec", (whole % 60).to_string())];
            ui.label(i18n.t_args("dialog.film.length", &time.each_ref().map(|(k, v)| (*k, v.as_str()))));
            if self.choices > 0 {
                ui.label(i18n.t_args("dialog.film.choices", &[("count", &self.choices.to_string())]));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                start |= ui.button(t("start")).clicked();
                cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
            });
        });
        (start || cancel).then_some(!cancel)
    }
}

fn pick<T: PartialEq>(ui: &mut Ui, name: &str, now: &mut T, list: [(T, String); 2]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(name);
        for (value, text) in list {
            ui.selectable_value(now, value, text);
        }
    });
}

/// 進度視窗；按了取消回 `true`。
pub(crate) fn progress(ctx: &egui::Context, i18n: &I18n, film: &Film) -> bool {
    let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    Modal::new(Id::unique("guide_film_progress")).show(ctx, |ui| {
        ui.set_width(340.0_f32.min(ctx.content_rect().width() - 32.0));
        ui.spacing_mut().interact_size.y = TOUCH;
        ui.label(RichText::new(i18n.t("dialog.film.progress_title")).strong().size(15.0));
        let part = (film.movie.secs() / film.total.max(0.1)).min(1.0) as f32;
        ui.add(ProgressBar::new(part).text(format!("{:.0}%", part * 100.0)));
        let note = if cfg!(target_arch = "wasm32") { "progress_note_web" } else { "progress_note" };
        ui.label(RichText::new(i18n.t(&format!("dialog.film.{note}"))).size(11.5).color(LIGHT_CAD.muted));
        cancel |= ui.button(i18n.t("dialog.confirm.cancel")).clicked();
    });
    cancel
}

/// 疊在這一格上的東西，單位是點。
#[derive(Default)]
pub(crate) struct Look {
    /// 標示的零件在哪裡、叫什麼。
    pub(crate) mark: Option<(Vec2, String)>,
    /// 換場景的黑幕多濃，0 到 1。
    pub(crate) dark: f64,
    pub(crate) text: String,
}

enum Wait {
    /// 形狀還沒算好，時間先不走。
    Shape,
    /// 等 3D 畫面回傳這一格，已經等了幾次。
    Picture(CaptureSink, u32),
}

/// 一段旁白從哪裡說到哪裡（秒）；`turn` 是第幾次開始一步。
struct Said {
    sound: String,
    turn: u64,
    at: f64,
    until: f64,
}

/// 做完要還原的。
pub(crate) struct Before {
    pub(crate) scene: String,
    pub(crate) camera: Camera,
    pub(crate) flat: bool,
    pub(crate) viewing: Option<String>,
    pub(crate) current: Option<String>,
    pub(crate) selection: Vec<String>,
}

/// 正在做的影片。
pub(crate) struct Film {
    pub(crate) want: FilmWant,
    /// 存到哪裡；網頁版是下載的檔名。
    pub(crate) path: std::path::PathBuf,
    /// 影片裡的時間一格一格走，畫面、動畫與鏡頭都照這個時間。
    pub(crate) clock: f64,
    /// 大約幾秒。
    pub(crate) total: f64,
    pub(crate) look: Look,
    pub(crate) before: Option<Before>,
    movie: Movie,
    overlay: Overlay,
    wait: Wait,
    /// 上一格收到了，這一幀往前走一格。
    moving: bool,
    said: Vec<Said>,
}

/// 收影像時發生的錯誤。
#[derive(Debug, PartialEq)]
pub(crate) enum FilmError {
    /// 3D 畫面沒有回傳。
    Silent,
    Other(String),
}

impl Film {
    pub(crate) fn new(want: FilmWant, path: std::path::PathBuf, clock: f64, total: f64) -> Result<Self, String> {
        let size = want.size();
        Ok(Self {
            want,
            path,
            clock,
            total,
            look: Look::default(),
            before: None,
            movie: Movie::new(size, FPS)?,
            overlay: Overlay::new(size.map(|v| v as usize), want.short as f32 / SHORT),
            wait: Wait::Shape,
            moving: false,
            said: Vec::new(),
        })
    }

    /// 影片畫面有多大，單位是點。
    pub(crate) fn stage(&self) -> Vec2 {
        self.overlay.stage().size()
    }

    /// 每幀最先呼叫：上一格收到了，時間才往前走。回傳走了幾秒。
    pub(crate) fn advance(&mut self) -> f64 {
        self.moving = matches!(&self.wait, Wait::Picture(sink, _) if sink.lock().is_ok_and(|s| s.is_some()));
        let step = if self.moving { 1.0 / f64::from(FPS) } else { 0.0 };
        self.clock += step;
        step
    }

    /// 收下上一格，疊上字幕後放進影片。
    pub(crate) fn develop(&mut self) -> Result<(), FilmError> {
        let Wait::Picture(sink, waited) = &mut self.wait else { return Ok(()) };
        if !self.moving {
            *waited += 1;
            return if *waited > WAIT_LIMIT { Err(FilmError::Silent) } else { Ok(()) };
        }
        let picture = sink.lock().ok().and_then(|mut s| s.take()).unwrap_or(Err(String::new()));
        let mut picture = picture.map_err(FilmError::Other)?;
        if [picture.width, picture.height] != self.want.size() {
            return Err(FilmError::Other(format!("{}x{}", picture.width, picture.height)));
        }
        let look = std::mem::take(&mut self.look);
        self.overlay.paint(&mut picture.rgba, |painter, stage| {
            if let Some((tip, name)) = look.mark {
                MarkLabel::new(painter, stage.min + tip, name).paint(painter);
            }
            if look.dark > 0.0 {
                painter.rect_filled(stage.expand(1.0), 0.0, Color32::from_black_alpha((look.dark * 255.0) as u8));
            }
            if !look.text.trim().is_empty() {
                subtitle(painter, stage, &look.text);
            }
        });
        self.movie.push(&picture.rgba).map_err(FilmError::Other)
    }

    /// 還在等上一格。
    pub(crate) fn waiting(&self) -> bool {
        matches!(self.wait, Wait::Picture(..)) && !self.moving
    }

    /// 還沒有開始過，或剛換場景。
    pub(crate) fn settling(&self) -> bool {
        matches!(self.wait, Wait::Shape)
    }

    pub(crate) fn settle(&mut self) {
        self.wait = Wait::Shape;
    }

    /// 要拍下一格了。`voice` 是現在正在說的旁白與第幾次開始一步。
    pub(crate) fn shoot(&mut self, look: Look, voice: Option<(String, u64)>) -> CaptureSink {
        let now = self.movie.secs();
        let same = |said: &Said| voice.as_ref().is_some_and(|(sound, turn)| said.turn == *turn && said.sound == *sound);
        let going = self.said.last_mut().filter(|s| s.until.is_infinite());
        let heard = going.is_some_and(|said| {
            let same = same(said);
            if !same {
                said.until = now;
            }
            same
        });
        if let Some((sound, turn)) = voice.filter(|_| !heard) {
            self.said.push(Said { sound, turn, at: now, until: f64::INFINITY });
        }
        self.look = look;
        let sink = CaptureSink::default();
        self.wait = Wait::Picture(sink.clone(), 0);
        sink
    }

    /// 存成檔案的內容。
    pub(crate) fn finish(self, guide: &Guide) -> Result<Vec<u8>, String> {
        let secs = self.movie.secs();
        let own = |id: &str| guide.sound(id).and_then(|s| s.packed().ok()).map(|bytes| voice::unpack(&bytes));
        let part = |s: &Said| Some(Part { at: s.at, until: s.until.min(secs), samples: own(&s.sound)? });
        let parts: Vec<Part> = self.said.iter().filter_map(part).collect();
        let music = guide.music.as_ref().and_then(|m| {
            let wave = if guide.sound(&m.sound).is_some() { own(&m.sound) } else { sound::render(&m.sound) };
            Some((wave?, (m.volume / 100.0) as f32))
        });
        let track = guide.audible().then(|| mix(secs, voice::RATE, &parts, music.as_ref().map(|(w, v)| (w.as_slice(), *v))));
        self.movie.finish(track.as_deref().map(|t| (t, voice::RATE)))
    }
}

#[cfg(test)]
#[path = "guide_film_tests.rs"]
mod tests;
