//! 積木的聲音：波形與混音在 `crates/sound`，這裡接上 Bevy 的聲音輸出。

use bevy::audio::{AddAudioSource, ChannelCount, Decodable, SampleRate, Source};
use bevy::prelude::*;
use logic_run::Sound;
use sound::Mixer;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const RATE: u32 = 44_100;

#[derive(Resource)]
pub(super) struct Speaker {
    mixer: Arc<Mutex<Mixer>>,
    /// 算過的波形；沒有這個名稱是 `None`。
    waves: HashMap<String, Option<Arc<[f32]>>>,
}

/// 混在一起的聲音，一直播到遊戲結束；沒有聲音時是安靜的。
#[derive(Asset, TypePath, Clone)]
struct Mixed(Arc<Mutex<Mixer>>);

pub(super) fn add(app: &mut App) {
    let mixer = Arc::new(Mutex::new(Mixer::new(RATE)));
    app.add_audio_source::<Mixed>().insert_resource(Speaker { mixer, waves: HashMap::new() }).add_systems(Startup, listen);
}

fn listen(mut commands: Commands, speaker: Res<Speaker>, mut sources: ResMut<Assets<Mixed>>) {
    commands.spawn(AudioPlayer(sources.add(Mixed(speaker.mixer.clone()))));
}

fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    mixer.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Speaker {
    /// 換場景時全部停下來，音量也回到原來的。
    pub(super) fn reset(&mut self) {
        let mut mixer = lock(&self.mixer);
        mixer.stop(true, true);
        mixer.volume(Some(1.0), Some(1.0));
    }

    pub(super) fn run(&mut self, orders: &[Sound]) {
        // 指的是（音效, 音樂）
        let heard = |what: &str| (what != "music", what != "sound");
        for order in orders {
            match order {
                Sound::Play { sound } => self.start(sound, false),
                Sound::Music { sound } => self.start(sound, true),
                Sound::Stop { what } => {
                    let (sound, music) = heard(what);
                    lock(&self.mixer).stop(sound, music);
                }
                Sound::Volume { what, percent } => {
                    let (sound, music) = heard(what);
                    let volume = (*percent / 100.0) as f32;
                    lock(&self.mixer).volume(sound.then_some(volume), music.then_some(volume));
                }
            }
        }
    }

    fn start(&mut self, name: &str, music: bool) {
        if !self.waves.contains_key(name) {
            self.waves.insert(name.to_owned(), sound::render(name).map(Into::into));
        }
        let Some(Some(wave)) = self.waves.get(name) else { return };
        let mut mixer = lock(&self.mixer);
        if music { mixer.play_music(wave.clone()) } else { mixer.play(wave.clone()) }
    }
}

impl Decodable for Mixed {
    type Decoder = Self;

    fn decoder(&self) -> Self {
        self.clone()
    }
}

impl Iterator for Mixed {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        Some(lock(&self.0).next_frame())
    }
}

impl Source for Mixed {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        ChannelCount::MIN
    }

    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(RATE).unwrap_or(SampleRate::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
