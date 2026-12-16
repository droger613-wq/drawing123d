//! 逐格輸出的時序與 `frames.json`（M3）。
//!
//! 影格涵蓋半開區間 `[0, T)`：第 `i` 格在 `i / fps` 秒，共 `ceil(T·fps)` 格；
//! 只輸出一次時最後一格之後補上結束姿態（`include_end`）。

use super::LoopMode;
use serde::{Deserialize, Serialize};

/// 每秒影格數，以分數表示（例：30000/1001）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Fps {
    pub fn new(num: u32, den: u32) -> Option<Self> {
        (num > 0 && den > 0).then_some(Self { num, den })
    }

    /// 解析 "30"、"29.97"、"30000/1001"。
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some((a, b)) = s.split_once('/') {
            return Self::new(a.trim().parse().ok()?, b.trim().parse().ok()?);
        }
        if let Ok(n) = s.parse::<u32>() {
            return Self::new(n, 1);
        }
        let v: f64 = s.parse().ok()?;
        if !(v.is_finite() && v > 0.0 && v <= 1000.0) {
            return None;
        }
        Self::new((v * 1000.0).round() as u32, 1000)
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// 第 `i` 格的時間（秒）。
    pub fn time(self, i: u64) -> f64 {
        i as f64 * self.den as f64 / self.num as f64
    }

    /// 長度 `len` 秒的影格數（半開區間），至少 1。
    pub fn count(self, len: f64) -> u64 {
        if !(len.is_finite() && len > 0.0) {
            return 1;
        }
        let n = (len * self.num as f64 / self.den as f64 - 1e-9).ceil();
        n.max(1.0) as u64
    }
}

/// 影格檔名，從 1 起算、四位數補零（超過 9999 格時自動加寬）。
pub fn frame_name(i: u64, total: u64) -> String {
    let width = total.to_string().len().max(4);
    format!("frame_{:0width$}.png", i + 1, width = width)
}

/// `frames.json` 的內容。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FramesManifest {
    pub format: String,
    pub generator: String,
    pub clip_id: String,
    pub clip_name: String,
    pub fps: Fps,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub loop_mode: LoopMode,
    pub repeats: u32,
    pub frame_count: u64,
    pub first: String,
    pub pattern: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_counts_are_half_open() {
        let f = Fps::new(30, 1).unwrap();
        assert_eq!(f.count(2.0), 60);
        assert_eq!(f.count(2.01), 61);
        assert_eq!(f.count(0.0), 1);
        let ntsc = Fps::parse("30000/1001").unwrap();
        assert_eq!(ntsc.count(1001.0 / 30000.0 * 90.0), 90);
        assert_eq!(
            Fps::parse("29.97").unwrap(),
            Fps {
                num: 29970,
                den: 1000
            }
        );
        assert!(Fps::parse("0").is_none());
    }

    #[test]
    fn names_pad_and_widen() {
        assert_eq!(frame_name(0, 60), "frame_0001.png");
        assert_eq!(frame_name(12344, 20000), "frame_12345.png");
    }
}
