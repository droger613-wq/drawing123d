//! 用麥克風錄音。桌面用系統的聲音裝置，網頁版用瀏覽器的；丟掉就停止。

#[cfg(not(target_arch = "wasm32"))]
#[path = "native.rs"]
mod mic;
#[cfg(target_arch = "wasm32")]
#[path = "web.rs"]
mod mic;

use voice::Slower;

/// 小於這個音量就當作沒有錄到，多半是系統沒有開放麥克風。
const SILENT: f32 = 0.0005;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MicError {
    /// 這個版本的 macOS 程式還沒登記要用麥克風，硬開會被系統關掉。
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NotDeclared,
    Other(String),
}

/// 錄到的聲音，邊錄邊換成單聲道、固定的速率。
struct Tape {
    slower: Slower,
    out: Vec<f32>,
}

impl Tape {
    fn new(rate: u32) -> Self {
        Self { slower: Slower::new(rate), out: Vec::new() }
    }

    /// `samples` 裡各聲道輪流排。
    fn add(&mut self, samples: impl Iterator<Item = f32>, channels: usize) {
        let (mut sum, mut count) = (0.0, 0);
        for v in samples {
            sum += v;
            count += 1;
            if count == channels {
                self.slower.push(sum / channels as f32, &mut self.out);
                (sum, count) = (0.0, 0);
            }
        }
    }
}

pub(crate) struct Recorder {
    mic: mic::Mic,
}

impl Recorder {
    pub(crate) fn start() -> Result<Self, MicError> {
        Ok(Self { mic: mic::Mic::start()? })
    }

    /// 開不起來的原因；網頁版要等使用者按允許，所以晚一點才知道。
    pub(crate) fn failed(&self) -> Option<String> {
        self.mic.failed()
    }

    pub(crate) fn secs(&self) -> f64 {
        self.mic.with(|tape| voice::secs(&tape.out)).unwrap_or(0.0)
    }

    /// 錄好的聲音，太小聲的會放大；完全沒有聲音是 `None`。
    pub(crate) fn finish(self) -> Option<Vec<f32>> {
        tidy(self.mic.with(|tape| std::mem::take(&mut tape.out)).unwrap_or_default())
    }
}

fn tidy(mut samples: Vec<f32>) -> Option<Vec<f32>> {
    if !samples.iter().any(|v| v.abs() > SILENT) {
        return None;
    }
    voice::louder(&mut samples);
    Some(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_mixed_and_silence_is_noticed() {
        let mut tape = Tape::new(voice::RATE);
        tape.add([0.2, 0.4, -0.4, 0.0].into_iter(), 2);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(tape.out.len() == 2 && near(tape.out[0], 0.3) && near(tape.out[1], -0.2));
        let loud = tidy(tape.out).unwrap();
        assert!(near(loud[0], 0.8), "小聲的放大");
        assert_eq!(tidy(vec![0.0; 9]), None);
    }
}
