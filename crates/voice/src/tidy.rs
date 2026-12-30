//! 換成單聲道、每秒 [`RATE`] 點，並把太小聲的錄音放大。

use sound::RATE;

/// 錄音最多放大幾倍；再多就只是把雜音放大。
const LOUDER_MAX: f32 = 8.0;
const PEAK: f32 = 0.8;

/// 換速率。來源比較快時先平均附近的點，高音才不會變成雜音；可以一段一段餵。
pub struct Slower {
    /// 來源幾點換一點。
    ratio: f64,
    /// 這一點蓋到來源的哪裡為止。
    until: f64,
    at: f64,
    sum: f64,
    count: f64,
    last: f32,
}

impl Slower {
    pub fn new(from: u32) -> Self {
        let ratio = f64::from(from.max(1)) / f64::from(RATE);
        Self { ratio, until: ratio, at: 0.0, sum: 0.0, count: 0.0, last: 0.0 }
    }

    /// `v` 是下一個來源的點。
    pub fn push(&mut self, v: f32, out: &mut Vec<f32>) {
        self.at += 1.0;
        if self.ratio <= 1.0 {
            // 來源比較慢：在前後兩點之間取
            while self.until <= self.at {
                let part = (self.until - (self.at - 1.0)) as f32;
                out.push(self.last + (v - self.last) * part);
                self.until += self.ratio;
            }
            self.last = v;
            return;
        }
        // 跨過界線的那一點，照蓋到多少分給兩邊
        let part = (self.until - (self.at - 1.0)).min(1.0);
        self.sum += f64::from(v) * part;
        self.count += part;
        if self.at >= self.until {
            out.push((self.sum / self.count) as f32);
            self.until += self.ratio;
            self.count = 1.0 - part;
            self.sum = f64::from(v) * self.count;
        }
    }
}

/// 太小聲的錄音放大。
pub fn louder(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if peak > 0.0 && peak < PEAK {
        let gain = (PEAK / peak).min(LOUDER_MAX);
        samples.iter_mut().for_each(|v| *v *= gain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slower(from: u32, samples: impl Iterator<Item = f32>) -> Vec<f32> {
        let (mut slower, mut out) = (Slower::new(from), Vec::new());
        samples.for_each(|v| slower.push(v, &mut out));
        out
    }

    #[test]
    fn any_rate_keeps_the_length_and_shape() {
        for from in [8000, 16000, RATE, 44100, 48000, 96000] {
            let wave = (0..from).map(|i| (i as f32 / from as f32 * 440.0 * std::f32::consts::TAU).sin());
            let out = slower(from, wave);
            assert!(out.len().abs_diff(RATE as usize) <= 1, "{from}：{}", out.len());
            let ups = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!(ups.abs_diff(440) <= 1, "{from}：{ups} 次");
            assert!(out.iter().fold(0.0f32, |a, v| a.max(v.abs())) > 0.9);
        }
        assert_eq!(slower(44100, [0.0, 1.0, 0.5, 0.5].into_iter()), [0.5, 0.5]);
    }

    #[test]
    fn a_quiet_recording_gets_louder() {
        let mut quiet = [0.0, 0.2, -0.4];
        louder(&mut quiet);
        assert_eq!(quiet, [0.0, 0.4, -0.8]);
        let mut hiss = [0.01];
        louder(&mut hiss);
        assert_eq!(hiss, [0.08], "不會無限放大");
        louder(&mut [0.0]);
    }
}
