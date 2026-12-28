//! 把正在播的聲音加在一起。桌面的聲音裝置每次來要一小段。

use crate::synth::RATE;
use std::sync::Arc;

/// 同時最多幾個音效；再多就停掉最舊的。
const MAX_VOICES: usize = 24;
/// 停止時漸弱的秒數，才不會有爆音。
const FADE: f64 = 0.02;

struct Voice {
    wave: Arc<[f32]>,
    /// 播到第幾點；裝置的速率不同，所以有小數。
    at: f64,
    music: bool,
    /// 停止中：剩下的音量。
    fading: Option<f64>,
}

pub struct Mixer {
    voices: Vec<Voice>,
    /// 每一格往前幾點。
    step: f64,
    /// 每一格漸弱多少。
    fade: f64,
    sound: f32,
    music: f32,
}

impl Mixer {
    /// `rate` 是裝置每秒幾格。
    pub fn new(rate: u32) -> Self {
        let rate = f64::from(rate.max(1));
        Self { voices: Vec::new(), step: f64::from(RATE) / rate, fade: 1.0 / (FADE * rate), sound: 1.0, music: 1.0 }
    }

    pub fn play(&mut self, wave: Arc<[f32]>) {
        let sounds = self.voices.iter().filter(|v| !v.music).count();
        if sounds >= MAX_VOICES && let Some(oldest) = self.voices.iter().position(|v| !v.music) {
            self.voices.remove(oldest);
        }
        self.start(wave, false);
    }

    /// 一直重複；換掉正在播的音樂。
    pub fn play_music(&mut self, wave: Arc<[f32]>) {
        self.stop(false, true);
        self.start(wave, true);
    }

    fn start(&mut self, wave: Arc<[f32]>, music: bool) {
        if !wave.is_empty() {
            self.voices.push(Voice { wave, at: 0.0, music, fading: None });
        }
    }

    pub fn stop(&mut self, sound: bool, music: bool) {
        for v in self.voices.iter_mut().filter(|v| if v.music { music } else { sound }) {
            v.fading.get_or_insert(1.0);
        }
    }

    /// 音量 0 到 1；沒給的不變。
    pub fn volume(&mut self, sound: Option<f32>, music: Option<f32>) {
        self.sound = sound.unwrap_or(self.sound).clamp(0.0, 1.0);
        self.music = music.unwrap_or(self.music).clamp(0.0, 1.0);
    }

    /// 下一格，-1 到 1。
    pub fn next_frame(&mut self) -> f32 {
        let (step, fade, sound, music) = (self.step, self.fade, self.sound, self.music);
        let mut sum = 0.0;
        self.voices.retain_mut(|v| {
            sum += v.now() * if v.music { music } else { sound };
            v.at += step;
            if let Some(left) = &mut v.fading {
                *left -= fade;
            }
            let size = v.wave.len() as f64;
            if v.music {
                v.at %= size;
            }
            v.at < size && v.fading.is_none_or(|left| left > 0.0)
        });
        sum.clamp(-1.0, 1.0)
    }
}

impl Voice {
    fn now(&self) -> f32 {
        let i = self.at as usize;
        let next = if self.music { self.wave[(i + 1) % self.wave.len()] } else { self.wave.get(i + 1).copied().unwrap_or(0.0) };
        let part = self.at.fract() as f32;
        (self.wave[i] * (1.0 - part) + next * part) * self.fading.unwrap_or(1.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(m: &mut Mixer, n: usize) -> Vec<f32> {
        (0..n).map(|_| m.next_frame()).collect()
    }

    #[test]
    fn sounds_add_up_and_end() {
        let mut m = Mixer::new(RATE);
        m.play([0.25, 0.5].into());
        m.play([0.25].into());
        assert_eq!(take(&mut m, 3), [0.5, 0.5, 0.0]);
        assert!(m.voices.is_empty());
        // 加起來太大聲也不超過 1
        (0..5).for_each(|_| m.play([0.5].into()));
        assert_eq!(m.next_frame(), 1.0);
    }

    #[test]
    fn a_faster_device_hears_the_same_pitch() {
        let mut m = Mixer::new(RATE * 2);
        m.play([0.0, 1.0].into());
        assert_eq!(take(&mut m, 5), [0.0, 0.5, 1.0, 0.5, 0.0]);
    }

    #[test]
    fn music_repeats_until_stopped_and_volumes_are_separate() {
        let mut m = Mixer::new(RATE);
        m.play_music([0.5, 0.25].into());
        assert_eq!(take(&mut m, 4), [0.5, 0.25, 0.5, 0.25]);
        m.volume(None, Some(0.5));
        m.play([0.5].into());
        assert_eq!(m.next_frame(), 0.75);
        m.stop(true, false);
        assert_eq!(m.next_frame(), 0.125);
        m.stop(false, true);
        take(&mut m, RATE as usize / 10);
        assert!(m.voices.is_empty(), "漸弱後停止");
    }

    #[test]
    fn too_many_sounds_drop_the_oldest_but_keep_the_music() {
        let mut m = Mixer::new(RATE);
        m.play_music(vec![0.0; 9].into());
        (0..100).for_each(|_| m.play(vec![0.0; 9].into()));
        assert_eq!(m.voices.len(), MAX_VOICES + 1);
        assert!(m.voices[0].music);
    }
}
