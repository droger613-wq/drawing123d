//! 積木說要播、停或調音量的聲音。

use crate::speaker::Speaker;
use logic_run::Sound;

pub(super) fn run(speaker: &mut Speaker, orders: &[Sound]) {
    // 指的是（音效, 音樂）
    let heard = |what: &str| (what != "music", what != "sound");
    for order in orders {
        match order {
            Sound::Play { sound } => speaker.start(sound, false),
            Sound::Music { sound } => speaker.start(sound, true),
            Sound::Stop { what } => {
                let (sound, music) = heard(what);
                speaker.stop(sound, music);
            }
            Sound::Volume { what, percent } => {
                let (sound, music) = heard(what);
                let volume = (*percent / 100.0) as f32;
                speaker.volume(sound.then_some(volume), music.then_some(volume));
            }
        }
    }
}
