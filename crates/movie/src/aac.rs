//! 單聲道波形壓成 AAC-LC。

use oxideav_core::{AudioFrame, CodecId, CodecParameters, Encoder, Error, Frame, SampleFormat};

/// 每一包幾點。
pub(crate) const PACKET: u32 = 1024;
/// 解出來的聲音比原來晚幾點，播放時跳過。
pub(crate) const LATE: u32 = 1024;
const BITS: u64 = 64_000;
/// 一次送幾點。
const CHUNK: usize = 16 * PACKET as usize;

pub(crate) struct Sound {
    /// 播放器要的設定（AudioSpecificConfig）。
    pub(crate) setup: Vec<u8>,
    pub(crate) packets: Vec<Vec<u8>>,
    pub(crate) rate: u32,
    /// 原來幾點。
    pub(crate) samples: u64,
}

pub(crate) fn encode(samples: &[f32], rate: u32) -> Result<Sound, String> {
    let said = |e: Error| e.to_string();
    let mut params = CodecParameters::audio(CodecId::new("aac"));
    params.sample_rate = Some(rate);
    params.channels = Some(1);
    params.sample_format = Some(SampleFormat::F32);
    params.bit_rate = Some(BITS);
    params.options = params.options.set("transport", "raw");
    let mut encoder = oxideav_aac::codec_encoder::make_encoder(&params).map_err(said)?;
    let mut packets = Vec::new();
    for part in samples.chunks(CHUNK) {
        let data = part.iter().flat_map(|v| v.to_le_bytes()).collect();
        let frame = AudioFrame { samples: part.len() as u32, pts: None, data: vec![data] };
        encoder.send_frame(&Frame::Audio(frame)).map_err(said)?;
        drain(encoder.as_mut(), &mut packets)?;
    }
    encoder.flush().map_err(said)?;
    drain(encoder.as_mut(), &mut packets)?;
    let setup = encoder.output_params().extradata.clone();
    Ok(Sound { setup, packets, rate, samples: samples.len() as u64 })
}

fn drain(encoder: &mut dyn Encoder, packets: &mut Vec<Vec<u8>>) -> Result<(), String> {
    loop {
        match encoder.receive_packet() {
            Ok(packet) => packets.push(packet.data),
            Err(Error::NeedMore | Error::Eof) => return Ok(()),
            Err(e) => return Err(e.to_string()),
        }
    }
}
