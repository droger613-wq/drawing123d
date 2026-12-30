//! 配方 → 波形。

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// 算出來的波形每秒幾點。
pub const RATE: u32 = 22050;
/// 每個音開頭漸強的秒數，才不會有爆音。
const ATTACK: f64 = 0.004;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Wave {
    Sine,
    Square,
    Triangle,
    Noise,
}

/// 一個音：從 `at` 秒開始，音高（Hz）由 `from` 滑到 `to`，越來越小聲。
#[derive(Clone, Copy, Debug, Deserialize)]
struct Note {
    wave: Wave,
    at: f64,
    secs: f64,
    from: f64,
    to: f64,
    gain: f64,
}

/// 音樂的一軌：每拍一個鍵（MIDI 編號，0 是休息），響 `hold` 拍。
#[derive(Debug, Deserialize)]
struct Track {
    wave: Wave,
    gain: f64,
    hold: f64,
    keys: Vec<u8>,
}

#[derive(Debug, Deserialize)]
struct Tune {
    /// 一拍幾秒。
    beat: f64,
    tracks: Vec<Track>,
}

#[derive(Debug, Deserialize)]
struct Book {
    effects: BTreeMap<String, Vec<Note>>,
    music: BTreeMap<String, Tune>,
}

fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| serde_json::from_str(include_str!("../assets/sounds.json")).expect("內建的聲音"))
}

/// 音效或音樂的波形，-1 到 1；沒有這個名稱是 `None`。音樂頭尾相接，可以一直重複。
pub fn render(name: &str) -> Option<Vec<f32>> {
    if let Some(notes) = book().effects.get(name) {
        let secs = notes.iter().map(|n| n.at + n.secs).fold(0.0, f64::max);
        return Some(mix(notes, secs));
    }
    let tune = book().music.get(name)?;
    let beats = tune.tracks.iter().map(|t| t.keys.len()).max().unwrap_or(0);
    let notes: Vec<Note> = tune.tracks.iter().flat_map(|t| track_notes(t, tune.beat)).collect();
    Some(mix(&notes, beats as f64 * tune.beat))
}

/// 內建音樂的名稱。
pub fn music_names() -> impl Iterator<Item = &'static str> {
    book().music.keys().map(String::as_str)
}

fn track_notes(t: &Track, beat: f64) -> impl Iterator<Item = Note> {
    t.keys.iter().enumerate().filter(|(_, key)| **key > 0).map(move |(i, key)| {
        let pitch = 440.0 * 2f64.powf((f64::from(*key) - 69.0) / 12.0);
        Note { wave: t.wave, at: i as f64 * beat, secs: t.hold * beat, from: pitch, to: pitch, gain: t.gain }
    })
}

/// 超出尾端的部分接回開頭，重複播放時才聽不出接縫。
fn mix(notes: &[Note], secs: f64) -> Vec<f32> {
    let size = ((secs * f64::from(RATE)).round() as usize).max(1);
    let mut out = vec![0.0; size];
    for n in notes {
        add(&mut out, n);
    }
    out.into_iter().map(|v: f64| v.clamp(-1.0, 1.0) as f32).collect()
}

fn add(out: &mut [f64], n: &Note) {
    let rate = f64::from(RATE);
    let (first, count) = ((n.at * rate).round() as usize, (n.secs * rate).round() as usize);
    let (mut phase, mut seed, mut held) = (0.0, 1u32, 0.0);
    for i in 0..count {
        let t = i as f64 / count as f64;
        let loud = (i as f64 / (ATTACK * rate)).min(1.0) * (1.0 - t) * (1.0 - t).sqrt();
        let v = match n.wave {
            Wave::Sine => (phase * std::f64::consts::TAU).sin(),
            Wave::Square => if phase < 0.5 { 1.0 } else { -1.0 },
            Wave::Triangle => 1.0 - 4.0 * (phase - 0.5f64).abs(),
            Wave::Noise => held,
        };
        let at = (first + i) % out.len();
        out[at] += v * loud * n.gain;
        phase += n.from * (n.to / n.from).powf(t) / rate;
        if phase >= 1.0 {
            phase -= phase.floor();
            // 雜音：每一輪換一個隨機的高度，音高越低越悶
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            held = f64::from(seed) / 2_147_483_648.0 - 1.0;
        }
    }
}
