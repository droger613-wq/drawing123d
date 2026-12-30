//! 解說的旁白與自選配樂。
//!
//! 每種來源（MP3、M4A、WAV、OGG、FLAC 或麥克風）都換成單聲道、每秒 [`RATE`] 點，
//! 再用 ADPCM 壓成約四分之一。桌面、網頁版、匯出的 HTML 都只要解開這一種。

mod adpcm;
mod file;
mod tidy;

pub use adpcm::{pack, unpack};
pub use file::{EXTENSIONS, ReadError, read};
pub use sound::RATE;
pub use tidy::{Slower, louder};

/// 每一步的旁白與配樂最長幾秒。
pub const VOICE_MAX: f64 = 120.0;
pub const MUSIC_MAX: f64 = 300.0;

pub fn secs(samples: &[f32]) -> f64 {
    samples.len() as f64 / f64::from(RATE)
}
