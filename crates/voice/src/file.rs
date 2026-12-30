//! 讀聲音檔。

use crate::tidy::Slower;
use sound::RATE;
use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// 選檔時列出的副檔名。
pub const EXTENSIONS: [&str; 8] = ["mp3", "m4a", "aac", "mp4", "wav", "ogg", "oga", "flac"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReadError {
    /// 不是聲音檔，或是不支援的格式。
    Unknown,
    /// 比最長的秒數還長。
    TooLong,
    /// 裡面沒有聲音。
    Empty,
}

/// 讀成單聲道、每秒 [`RATE`] 點；`max` 是最長幾秒。副檔名只是參考，寫錯也讀得出來。
pub fn read(bytes: Vec<u8>, extension: &str, max: f64) -> Result<Vec<f32>, ReadError> {
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let found = symphonia::default::get_probe().format(&hint, source, &FormatOptions::default(), &MetadataOptions::default());
    let mut format = found.map_err(|_| ReadError::Unknown)?.format;
    let track = format.tracks().iter().find(|t| t.codec_params.sample_rate.is_some()).ok_or(ReadError::Unknown)?;
    let id = track.id;
    let options = DecoderOptions::default();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &options).map_err(|_| ReadError::Unknown)?;
    let limit = (max * f64::from(RATE)) as usize;
    let (mut out, mut slower) = (Vec::new(), None);
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            // 壞掉的一小段跳過
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *audio.spec();
        let mut samples = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
        samples.copy_interleaved_ref(audio);
        let slower = slower.get_or_insert_with(|| Slower::new(spec.rate));
        let channels = spec.channels.count().max(1);
        for frame in samples.samples().chunks_exact(channels) {
            slower.push(frame.iter().sum::<f32>() / channels as f32, &mut out);
        }
        if out.len() > limit {
            return Err(ReadError::TooLong);
        }
    }
    if out.is_empty() { Err(ReadError::Empty) } else { Ok(out) }
}
