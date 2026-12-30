//! 解說面板的旁白與配樂：錄音、選檔、試聽、拿掉。聲音的進出在 `app/guide_sound_ui.rs`。

use super::camera_rig::clock;
use super::guide_panel::{GuideCtx, GuideExit, Row, TOUCH};
use crate::recorder::Recorder;
use crate::speaker::Speaker;
use eframe::egui::{Button, RichText, Ui, vec2};
use geom::guide_sound::{GuideMusic, MUSIC_VOLUME};
use geom::viewer_html::ViewerLang;
use ui_kit::LIGHT_CAD;

/// 配樂的音量選項（百分比）；手指點得準，也不會拖一下就多出一串復原。
const VOLUMES: [(&str, f64); 3] = [("low", 15.0), ("middle", MUSIC_VOLUME), ("high", 60.0)];

/// 選好或錄好的聲音要放在哪裡。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SoundFor {
    Voice { step: String, lang: ViewerLang },
    Music,
}

pub(crate) enum VoiceAct {
    Record { step: String, lang: ViewerLang },
    StopRecord,
    PickFile(SoundFor),
    /// 試聽這個聲音。
    Listen(String),
    StopListen,
}

/// 正在錄的旁白。
pub(crate) struct Recording {
    pub(crate) step: String,
    pub(crate) lang: ViewerLang,
    pub(crate) recorder: Recorder,
}

/// 試聽中的聲音。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listening {
    pub(crate) sound: String,
    /// 播到什麼時候（egui 的時鐘）。
    pub(crate) until: f64,
}

/// 解說的聲音：同一時間只會錄音、試聽或觀看。
#[derive(Default)]
pub(crate) struct GuideSound {
    pub(crate) recording: Option<Recording>,
    pub(crate) listening: Option<Listening>,
    pub(crate) speaker: Option<Speaker>,
    /// 喇叭正在播的內容。
    pub(crate) now: Heard,
}

/// 這一刻該聽到什麼。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Heard {
    /// 聲音的 id 與第幾次播；同一段再播一次時次數不同。
    pub(crate) voice: Option<(String, u64)>,
    /// 配樂的名稱或 id。
    pub(crate) music: Option<String>,
    /// 旁白與配樂的音量，0 到 1。
    pub(crate) volume: (f32, f32),
}

impl GuideCtx<'_> {
    fn act(&mut self, act: VoiceAct) {
        self.exits.push(GuideExit::Voice(act));
    }

    /// 說明下面的旁白按鈕；正在錄這一步時變成停止。
    pub(super) fn voice_ui(&mut self, ui: &mut Ui, row: &Row) {
        let lang = self.state.lang;
        let step = row.step.id.clone();
        if let Some(now) = self.state.sound.recording.as_ref().filter(|r| r.step == step && r.lang == lang) {
            let secs = clock(now.recorder.secs());
            let text = self.i18n.t_args("panel.guide.voice_stop", &[("secs", &secs)]);
            let stop = Button::new(RichText::new(text).color(LIGHT_CAD.err_red)).min_size(vec2(0.0, TOUCH));
            if ui.add(stop).clicked() {
                self.act(VoiceAct::StopRecord);
            }
            return;
        }
        let id = row.step.own_voice(lang).clone();
        let clip = id.as_ref().and_then(|id| self.doc.guide.sound(id));
        let label = match clip {
            Some(clip) => self.i18n.t_args("panel.guide.voice", &[("secs", &clock(clip.secs))]),
            None => self.i18n.t("panel.guide.voice_add").to_owned(),
        };
        let tip = clip.map_or(self.i18n.t("panel.guide.voice_tip"), |c| c.name.as_str()).to_owned();
        let menu = ui.menu_button(label, |ui| {
            if self.item(ui, "voice_record") {
                self.act(VoiceAct::Record { step: step.clone(), lang });
            }
            if self.item(ui, "sound_file") {
                self.act(VoiceAct::PickFile(SoundFor::Voice { step: step.clone(), lang }));
            }
            let Some(id) = id else { return };
            self.listen_ui(ui, id);
            if self.item(ui, "sound_drop") {
                self.change(&step, |s| s.set_voice(lang, None));
            }
        });
        if !tip.is_empty() {
            menu.response.on_hover_text(tip);
        }
    }

    /// 選單的一列；按了就關掉選單。
    fn item(&self, ui: &mut Ui, key: &str) -> bool {
        let clicked = self.button(ui, true, &format!("panel.guide.{key}")).clicked();
        if clicked {
            ui.close();
        }
        clicked
    }

    fn listen_ui(&mut self, ui: &mut Ui, id: String) {
        let on = self.state.sound.listening.as_ref().is_some_and(|l| l.sound == id);
        let (key, act) = if on { ("sound_quiet", VoiceAct::StopListen) } else { ("sound_listen", VoiceAct::Listen(id)) };
        if self.item(ui, key) {
            self.act(act);
        }
    }

    pub(super) fn music_ui(&mut self, ui: &mut Ui) {
        let now = self.doc.guide.music.clone();
        let name = |sound: &str| match self.doc.guide.sound(sound) {
            Some(clip) => clip.name.clone(),
            None => self.i18n.t(&format!("panel.blocks.opt.music_{sound}")).to_owned(),
        };
        let label = match &now {
            Some(music) => self.i18n.t_args("panel.guide.music", &[("name", &name(&music.sound))]),
            None => self.i18n.t("panel.guide.music_add").to_owned(),
        };
        let menu = ui.menu_button(label, |ui| {
            for sound in sound::music_names() {
                let on = now.as_ref().is_some_and(|m| m.sound == sound);
                if ui.add(Button::selectable(on, name(sound)).min_size(vec2(0.0, TOUCH))).clicked() {
                    let volume = now.as_ref().map_or(MUSIC_VOLUME, |m| m.volume);
                    self.draft.music = Some(GuideMusic { sound: sound.to_owned(), volume });
                    ui.close();
                }
            }
            if self.item(ui, "sound_file") {
                self.act(VoiceAct::PickFile(SoundFor::Music));
            }
            let Some(music) = &now else { return };
            ui.separator();
            ui.horizontal(|ui| {
                for (key, volume) in VOLUMES {
                    let text = self.i18n.t(&format!("panel.guide.volume_{key}")).to_owned();
                    if ui.add(Button::selectable(music.volume == volume, text).min_size(vec2(0.0, TOUCH))).clicked() {
                        self.draft.music = Some(GuideMusic { volume, ..music.clone() });
                    }
                }
            });
            self.listen_ui(ui, music.sound.clone());
            if self.item(ui, "sound_drop") {
                self.draft.music = None;
            }
        });
        menu.response.on_hover_text(self.i18n.t("panel.guide.music_tip"));
    }
}
