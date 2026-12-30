//! 畫面＋聲音 → MP4（H.264＋AAC）。

mod aac;
mod h264;
mod mix;
mod mp4;

pub use mix::{Part, mix};

/// 壓好的一格。
struct Shot {
    data: Vec<u8>,
    /// 可以從這一格開始播。
    key: bool,
}

/// 一格一格收畫面，最後存成檔案。
pub struct Movie {
    video: h264::Video,
    shots: Vec<Shot>,
    fps: u32,
}

impl Movie {
    /// 寬高要是偶數。
    pub fn new(size: [u32; 2], fps: u32) -> Result<Self, String> {
        Ok(Self { video: h264::Video::new(size, fps)?, shots: Vec::new(), fps })
    }

    /// 加一格；`rgba` 由上到下、一列接一列。
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        let shot = self.video.shot(rgba)?;
        self.shots.push(shot);
        Ok(())
    }

    pub fn frames(&self) -> usize {
        self.shots.len()
    }

    /// 到目前為止幾秒。
    pub fn secs(&self) -> f64 {
        self.shots.len() as f64 / f64::from(self.fps)
    }

    /// 做成檔案；`sound` 是單聲道的波形與每秒幾點。
    pub fn finish(self, sound: Option<(&[f32], u32)>) -> Result<Vec<u8>, String> {
        let sound = sound.map(|(samples, rate)| aac::encode(samples, rate)).transpose()?;
        let head = self.video.head().ok_or("沒有畫面")?;
        Ok(mp4::file(&head, &self.shots, self.fps, sound.as_ref()))
    }
}
