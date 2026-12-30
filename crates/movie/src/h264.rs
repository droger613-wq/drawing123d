//! 畫面壓成 H.264。用 Constrained Baseline：每一種播放器都能播，而且一格進、一格出。

use crate::Shot;
use rusty_h264_common::YuvFrame;
use rusty_h264_encoder::{Encoder, EncoderConfig, Preset};

/// 畫質，越小越好；22 看不太出和原圖的差別。
const QP: u8 = 22;
/// 每幾秒一個可以跳過去的位置。
const KEY_SECS: u32 = 2;
/// 1920×1080 每秒 30 格要到這一級。
const LEVEL: u8 = 40;

/// 播放器開始播之前要知道的。
pub(crate) struct Head {
    pub(crate) size: [u32; 2],
    pub(crate) sps: Vec<u8>,
    pub(crate) pps: Vec<u8>,
}

pub(crate) struct Video {
    encoder: Encoder,
    size: [u32; 2],
    frame: YuvFrame,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl Video {
    pub(crate) fn new(size: [u32; 2], fps: u32) -> Result<Self, String> {
        let [w, h] = size.map(|v| v as usize);
        if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
            return Err("影片的寬高要是偶數".into());
        }
        let mut config = EncoderConfig::baseline(w, h);
        config.preset = Preset::Balanced;
        config.qp = QP;
        config.level_idc = LEVEL;
        config.framerate = fps as f32;
        (config.gop_size, config.min_keyint) = (fps * KEY_SECS, fps * KEY_SECS);
        let encoder = Encoder::new(config).map_err(|e| e.to_string())?;
        Ok(Self { encoder, size, frame: YuvFrame::black(w, h), sps: None, pps: None })
    }

    pub(crate) fn shot(&mut self, rgba: &[u8]) -> Result<Shot, String> {
        fill(&mut self.frame, rgba)?;
        let stream = self.encoder.try_encode(&self.frame).map_err(|e| e.to_string())?;
        let mut shot = Shot { data: Vec::new(), key: false };
        for unit in units(&stream) {
            match unit[0] & 31 {
                // 設定與分隔放在檔頭，不留在畫面裡
                7 => self.sps = Some(unit.to_vec()),
                8 => self.pps = Some(unit.to_vec()),
                9 => {}
                kind => {
                    shot.key |= kind == 5;
                    shot.data.extend((unit.len() as u32).to_be_bytes());
                    shot.data.extend(unit);
                }
            }
        }
        if shot.data.is_empty() { Err("畫面沒有壓成功".into()) } else { Ok(shot) }
    }

    pub(crate) fn head(&self) -> Option<Head> {
        Some(Head { size: self.size, sps: self.sps.clone()?, pps: self.pps.clone()? })
    }
}

/// 照 `00 00 01` 切開，不含空的。
fn units(stream: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> = (0..stream.len().saturating_sub(2)).filter(|&i| stream[i..i + 3] == [0, 0, 1]).collect();
    let ends = starts.iter().skip(1).copied().chain([stream.len()]);
    let unit = |(start, end): (&usize, usize)| {
        let body = &stream[start + 3..end];
        // 後面的 0 是下一段的開頭或補位
        &body[..body.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)]
    };
    starts.iter().zip(ends).map(unit).filter(|u| !u.is_empty()).collect()
}

/// RGBA → BT.709 的 4:2:0；顏色兩格合成一格。
fn fill(frame: &mut YuvFrame, rgba: &[u8]) -> Result<(), String> {
    let (w, h) = (frame.width, frame.height);
    if rgba.len() != w * h * 4 {
        return Err("畫面的大小不對".into());
    }
    for (y, p) in frame.y.iter_mut().zip(rgba.chunks_exact(4)) {
        let [r, g, b] = [p[0], p[1], p[2]].map(i32::from);
        *y = ((11966 * r + 40254 * g + 4064 * b + 32768 + (16 << 16)) >> 16) as u8;
    }
    let half = w / 2;
    for (i, (u, v)) in frame.u.iter_mut().zip(frame.v.iter_mut()).enumerate() {
        let at = (i / half * 2 * w + i % half * 2) * 4;
        let sum = |c: usize| [at, at + 4, at + w * 4, at + w * 4 + 4].iter().map(|k| i32::from(rgba[k + c])).sum::<i32>();
        let [r, g, b] = [sum(0), sum(1), sum(2)];
        // 四格的和，所以多除 4
        *u = ((-6596 * r - 22189 * g + 28785 * b + (1 << 17) + (128 << 18)) >> 18) as u8;
        *v = ((28785 * r - 26145 * g - 2640 * b + (1 << 17) + (128 << 18)) >> 18) as u8;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_split_at_start_codes() {
        let stream = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 0, 0, 3, 1];
        assert_eq!(units(&stream), [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 0, 0, 3, 1]]);
    }

    #[test]
    fn colors_use_the_television_range() {
        let mut frame = YuvFrame::black(2, 2);
        let mut look = |c: [u8; 3]| {
            let rgba: Vec<u8> = (0..4).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
            fill(&mut frame, &rgba).unwrap();
            [frame.y[0], frame.u[0], frame.v[0]]
        };
        assert_eq!(look([0, 0, 0]), [16, 128, 128]);
        assert_eq!(look([255, 255, 255]), [235, 128, 128]);
        assert_eq!(look([255, 0, 0]), [63, 102, 240]);
        assert_eq!(look([0, 0, 255]), [32, 240, 118]);
        assert!(fill(&mut frame, &[0; 4]).is_err());
    }
}
