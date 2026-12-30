//! 播放積木要的聲音，以及解說的旁白與配樂。波形由 `sound` 算；桌面用系統的聲音裝置，網頁版用瀏覽器的。
//!
//! 跟著試玩或觀看開關：丟掉就安靜。

#[cfg(not(target_arch = "wasm32"))]
#[path = "native.rs"]
mod out;
#[cfg(target_arch = "wasm32")]
#[path = "web.rs"]
mod out;

use logic_run::Sound;
use std::collections::HashMap;

pub(crate) struct Speaker {
    out: out::Out,
    /// 算過的波形；沒有這個名稱是 `None`。
    waves: HashMap<String, Option<out::Wave>>,
}

impl Speaker {
    /// 沒有聲音裝置時是錯誤的說明。
    pub(crate) fn new() -> Result<Self, String> {
        Ok(Self { out: out::Out::new()?, waves: HashMap::new() })
    }

    pub(crate) fn run(&mut self, orders: &[Sound]) {
        for order in orders {
            match order {
                Sound::Play { sound } => self.start(sound, false),
                Sound::Music { sound } => self.start(sound, true),
                Sound::Stop { what } => {
                    let (sound, music) = heard(what);
                    self.out.stop(sound, music);
                }
                Sound::Volume { what, percent } => {
                    let (sound, music) = heard(what);
                    let volume = (*percent / 100.0) as f32;
                    self.out.volume(sound.then_some(volume), music.then_some(volume));
                }
            }
        }
    }

    /// 播自己帶的聲音；`music` 會一直重複。
    pub(crate) fn play(&mut self, samples: Vec<f32>, music: bool) {
        if let Some(wave) = self.out.wave(samples) {
            self.out.start(&wave, music);
        }
    }

    /// 一直重複內建的音樂。
    pub(crate) fn music(&mut self, name: &str) {
        self.start(name, true);
    }

    pub(crate) fn hush(&mut self, sound: bool, music: bool) {
        self.out.stop(sound, music);
    }

    pub(crate) fn volume(&mut self, sound: f32, music: f32) {
        self.out.volume(Some(sound), Some(music));
    }

    fn start(&mut self, name: &str, music: bool) {
        if !self.waves.contains_key(name) {
            let wave = sound::render(name).and_then(|w| self.out.wave(w));
            self.waves.insert(name.to_owned(), wave);
        }
        if let Some(Some(wave)) = self.waves.get(name) {
            self.out.start(wave, music);
        }
    }
}

/// 指的是（音效, 音樂）。
fn heard(what: &str) -> (bool, bool) {
    (what != "music", what != "sound")
}
