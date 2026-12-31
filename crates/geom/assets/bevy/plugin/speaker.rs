//! 積木與解說的聲音：波形與混音在 `crates/sound`，這裡接上 Bevy 的聲音輸出。

use bevy::audio::{AddAudioSource, ChannelCount, Decodable, SampleRate, Source};
use bevy::prelude::*;
use sound::Mixer;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const RATE: u32 = 44_100;

#[derive(Resource)]
pub(crate) struct Speaker {
    mixer: Arc<Mutex<Mixer>>,
    /// 算過的波形；沒有這個名稱是 `None`。
    waves: HashMap<String, Option<Arc<[f32]>>>,
}

/// 混在一起的聲音，一直播到遊戲結束；沒有聲音時是安靜的。
#[derive(Asset, TypePath, Clone)]
struct Mixed(Arc<Mutex<Mixer>>);

pub(crate) fn add(app: &mut App) {
    if app.world().contains_resource::<Speaker>() {
        return;
    }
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
    /// 全部停下來，音量也回到原來的。
    pub(crate) fn reset(&mut self) {
        self.stop(true, true);
        self.volume(Some(1.0), Some(1.0));
    }

    pub(crate) fn stop(&mut self, sound: bool, music: bool) {
        lock(&self.mixer).stop(sound, music);
    }

    /// 音量 0 到 1；沒給的不變。
    pub(crate) fn volume(&mut self, sound: Option<f32>, music: Option<f32>) {
        lock(&self.mixer).volume(sound, music);
    }

    /// 播放內建的聲音。
    pub(crate) fn start(&mut self, name: &str, music: bool) {
        self.start_with(name, music, || sound::render(name));
    }

    /// 播放 `make` 做出來的波形；同一個 `name` 只做一次。
    pub(crate) fn start_with(&mut self, name: &str, music: bool, make: impl FnOnce() -> Option<Vec<f32>>) {
        let wave = self.waves.entry(name.to_owned()).or_insert_with(|| make().map(Into::into));
        let Some(wave) = wave.clone() else { return };
        let mut mixer = lock(&self.mixer);
        if music { mixer.play_music(wave) } else { mixer.play(wave) }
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
