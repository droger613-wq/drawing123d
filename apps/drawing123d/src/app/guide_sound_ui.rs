//! 解說的聲音：錄音、選檔、試聽，以及觀看時的旁白與配樂。
//!
//! 每幀先算出「現在該聽到什麼」，再和喇叭正在播的比對，所以不管從哪裡結束觀看或試聽都會安靜下來。

use super::state::App;
use crate::interact::guide_voice::{Heard, Listening, Recording, SoundFor, VoiceAct};
use crate::recorder::{MicError, Recorder};
use crate::speaker::Speaker;
use eframe::egui;
use geom::guide::Guide;
use geom::guide_sound::{GuideMusic, MUSIC_VOLUME, SoundClip};
use session::Command;
use voice::{EXTENSIONS, MUSIC_MAX, ReadError, VOICE_MAX};

/// 配樂試聽幾秒。
const LISTEN_MUSIC: f64 = 15.0;

impl App {
    pub(super) fn guide_voice(&mut self, ctx: &egui::Context, act: VoiceAct) {
        match act {
            VoiceAct::Record { step, lang } => {
                self.guide.sound.listening = None;
                match Recorder::start() {
                    Ok(recorder) => self.guide.sound.recording = Some(Recording { step, lang, recorder }),
                    Err(MicError::NotDeclared) => self.set_err(self.tr("err.guide.mic_not_declared").to_owned()),
                    Err(MicError::Other(e)) => self.set_err(self.tr_args("err.guide.mic", &[("error", &e)])),
                }
            }
            VoiceAct::StopRecord => self.guide_voice_recorded(),
            VoiceAct::PickFile(to) => self.guide_pick_sound(to),
            VoiceAct::Listen(sound) => {
                let guide = &self.session.doc.guide;
                let music = guide.music.as_ref().is_some_and(|m| m.sound == sound);
                let secs = guide.sound(&sound).filter(|_| !music).map_or(LISTEN_MUSIC, |s| s.secs);
                let until = ctx.input(|i| i.time) + secs + 0.2;
                self.guide.sound.listening = Some(Listening { sound, until });
            }
            VoiceAct::StopListen => self.guide.sound.listening = None,
        }
    }

    /// 停止錄音，放進正在錄的那一步。
    fn guide_voice_recorded(&mut self) {
        let Some(Recording { step, lang, recorder }) = self.guide.sound.recording.take() else { return };
        match recorder.finish() {
            Some(samples) => self.guide_put_sound(SoundFor::Voice { step, lang }, String::new(), &samples),
            None => self.set_err(self.tr("err.guide.mic_silent").to_owned()),
        }
    }

    /// 選檔；網頁版選好之後才回來。
    fn guide_pick_sound(&mut self, to: SoundFor) {
        let filter = self.tr("dialog.filter.sound").to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new().add_filter(filter, &EXTENSIONS).pick_file() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::read(&path) {
                Ok(bytes) => self.guide_sound_file(to, name, bytes),
                Err(e) => self.set_err(e.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ctx) = self.last_ctx.clone() {
            crate::web::pick_file(ctx, filter, EXTENSIONS.to_vec(), |name, bytes| {
                crate::web::WebAction::GuideSound { to, name, bytes }
            });
        }
    }

    pub(super) fn guide_sound_file(&mut self, to: SoundFor, name: String, bytes: Vec<u8>) {
        let max = if to == SoundFor::Music { MUSIC_MAX } else { VOICE_MAX };
        let extension = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        let key = match voice::read(bytes, extension, max) {
            Ok(samples) => return self.guide_put_sound(to, name, &samples),
            Err(ReadError::Unknown) => "err.guide.sound_unknown",
            Err(ReadError::TooLong) => "err.guide.sound_long",
            Err(ReadError::Empty) => "err.guide.sound_empty",
        };
        self.set_err(self.tr_args(key, &[("file", &name), ("max", &format!("{max:.0}"))]));
    }

    fn guide_put_sound(&mut self, to: SoundFor, name: String, samples: &[f32]) {
        let id = doc::new_id("sound");
        let mut guide = self.session.doc.guide.clone();
        match to {
            SoundFor::Voice { step, lang } => {
                let Some(step) = guide.steps.iter_mut().find(|s| s.id == step) else { return };
                step.set_voice(lang, Some(id.clone()));
            }
            SoundFor::Music => {
                let volume = guide.music.map_or(MUSIC_VOLUME, |m| m.volume);
                guide.music = Some(GuideMusic { sound: id.clone(), volume });
            }
        }
        guide.sounds.push(SoundClip::new(id, name, voice::secs(samples), &voice::pack(samples)));
        self.exec(Command::SetGuide { guide });
    }

    /// 每幀一次，在觀看與面板之後。
    pub(super) fn guide_sound_tick(&mut self, ctx: &egui::Context) {
        self.guide_recording_tick(ctx);
        let now = ctx.input(|i| i.time);
        self.guide.sound.listening.take_if(|l| now >= l.until);
        if self.guide.sound.listening.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // 做影片時不出聲，聲音存在檔案裡
        let want = if self.guide.film.is_some() { Heard::default() } else { self.guide_heard() };
        if want == self.guide.sound.now {
            return;
        }
        let was = std::mem::replace(&mut self.guide.sound.now, want.clone());
        if want == Heard::default() {
            self.guide.sound.speaker = None;
            return;
        }
        if self.guide.sound.speaker.is_none() {
            match Speaker::new() {
                Ok(speaker) => self.guide.sound.speaker = Some(speaker),
                // 沒有喇叭：說一次原因，其他照常
                Err(e) if was == Heard::default() => self.set_err(self.tr_args("err.guide.speaker", &[("error", &e)])),
                Err(_) => {}
            }
        }
        if let Some(speaker) = &mut self.guide.sound.speaker {
            play(speaker, &self.session.doc.guide, &was, &want);
        }
    }

    /// 錄太久就自己停；步驟被刪掉時不錄了。
    fn guide_recording_tick(&mut self, ctx: &egui::Context) {
        let Some(now) = &self.guide.sound.recording else { return };
        ctx.request_repaint();
        if self.watching() || self.session.doc.guide.step(&now.step).is_none() {
            self.guide.sound.recording = None;
        } else if let Some(e) = now.recorder.failed() {
            self.guide.sound.recording = None;
            self.set_err(self.tr_args("err.guide.mic", &[("error", &e)]));
        } else if now.recorder.secs() >= VOICE_MAX {
            self.guide_voice_recorded();
        }
    }

    /// 現在該聽到什麼。
    pub(super) fn guide_heard(&self) -> Heard {
        let guide = &self.session.doc.guide;
        if let Some(watch) = &self.guide.watch {
            let step = guide.step(&watch.at).filter(|_| watch.speaking());
            let voice = step.and_then(|s| s.voice(watch.lang)).map(|id| (id.to_owned(), watch.turn));
            let level = guide.music.as_ref().map_or(0.0, |m| m.volume / 100.0) as f32;
            let volume = if watch.muted { (0.0, 0.0) } else { (1.0, level) };
            return Heard { voice, music: guide.music.as_ref().map(|m| m.sound.clone()), volume };
        }
        let Some(listening) = &self.guide.sound.listening else { return Heard::default() };
        match &guide.music {
            Some(m) if m.sound == listening.sound => {
                Heard { music: Some(m.sound.clone()), volume: (1.0, (m.volume / 100.0) as f32), voice: None }
            }
            _ => Heard { voice: Some((listening.sound.clone(), 0)), volume: (1.0, 1.0), music: None },
        }
    }
}

/// 只動有改變的部分；配樂換步驟時不中斷。
fn play(speaker: &mut Speaker, guide: &Guide, was: &Heard, want: &Heard) {
    let samples = |id: &str| guide.sound(id).and_then(|s| s.packed().ok()).map(|bytes| voice::unpack(&bytes));
    speaker.volume(want.volume.0, want.volume.1);
    if was.voice != want.voice {
        speaker.hush(true, false);
        if let Some(samples) = want.voice.as_ref().and_then(|(id, _)| samples(id)) {
            speaker.play(samples, false);
        }
    }
    if was.music != want.music {
        speaker.hush(false, true);
        match &want.music {
            Some(id) if guide.sound(id).is_none() => speaker.music(id),
            Some(id) => samples(id).into_iter().for_each(|s| speaker.play(s, true)),
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "guide_sound_ui_tests.rs"]
mod tests;
