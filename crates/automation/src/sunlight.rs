//! 太陽：有大小的圓盤（影子邊緣才會柔和），和它在表面上的亮點。
//! GPU 版（pathtrace-gpu 的 `pathtrace.wgsl`）是同一套規則，改這裡要一起改。
//!
//! 圓盤上的取樣點每個像素排得很均勻，影子邊緣不靠降噪就夠乾淨，靠近接觸點的地方
//! 才不會糊掉。亮點直接用公式算，沒有雜點。

use crate::pathtrace::{P3, Rng, add, cross, dot, mul, norm};

/// 太陽看起來的半徑（弧度）；越大影子越柔和。真的太陽約 0.005，這裡比較像攝影棚的燈。
const RADIUS: f64 = 0.05;
/// 正對太陽的白色表面有多亮。
pub(crate) const POWER: f64 = 1.6;
/// 第一個表面每個像素總共取幾個點；樣本少的時候每個樣本多取幾個。
const POINTS: u32 = 64;
/// 先看幾個點，全都一樣就是全亮或全暗，不用再取。
pub(crate) const PROBE: u32 = 4;
/// 兩個方向都排得均勻的步伐（R2 數列）。
const STEP: [f64; 2] = [0.754_877_666_246_692_8, 0.569_840_290_998_053_3];
/// 不同表面用不同的起點。
const SHIFT: [f64; 2] = [0.618_033_988_749_894_9, 0.414_213_562_373_095_1];

pub(crate) struct Sun {
    pub dir: P3,
    side: [P3; 2],
    start: [f64; 2],
    sample: u32,
    /// 第一個表面每個樣本要取幾個點。
    pub rays: u32,
    turn: u32,
}

impl Sun {
    pub(crate) fn new(dir: P3, pixel: u64, sample: u32, spp: u32) -> Self {
        let mut rng = Rng::new(0x2545_f491_4f6c_dd1d ^ pixel.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let a = if dir[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let t1 = norm(cross(a, dir));
        let side = [t1, cross(dir, t1)];
        let start = [rng.next(), rng.next()];
        Self { dir, side, start, sample, rays: (POINTS / spp.max(1)).max(1), turn: 0 }
    }

    /// 第一個表面的第 `k` 個點。
    pub(crate) fn aim(&self, k: u32) -> P3 {
        self.point(self.sample * self.rays + k, 0)
    }

    /// 之後的表面每次只取一個點。
    pub(crate) fn aim_next(&mut self) -> P3 {
        self.turn += 1;
        self.point(self.sample, self.turn)
    }

    fn point(&self, index: u32, turn: u32) -> P3 {
        let at = |k: usize| {
            (self.start[k] + f64::from(index) * STEP[k] + f64::from(turn) * SHIFT[k]).fract()
        };
        let (r, phi) = (at(0).sqrt() * RADIUS, at(1) * std::f64::consts::TAU);
        let off = add(mul(self.side[0], phi.cos() * r), mul(self.side[1], phi.sin() * r));
        norm(add(self.dir, off))
    }
}

/// 太陽在表面上的亮點（GGX）；`view` 指向眼睛，`f0` 是正面看的反光。
/// 太陽有大小，再光滑的表面亮點也有一定的範圍。
pub(crate) fn highlight(n: P3, view: P3, sun: P3, rough: f64, f0: P3) -> P3 {
    let (nl, nv) = (dot(n, sun), dot(n, view));
    if nl <= 0.0 || nv <= 0.0 {
        return [0.0; 3];
    }
    let half = norm(add(view, sun));
    let nh = dot(n, half).min(1.0);
    let a = (rough * rough + RADIUS * 0.5).min(1.0);
    let spread = nh * nh * (a * a - 1.0) + 1.0;
    let k = a * 0.5;
    let mask = (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k);
    let peak = a * a / (spread * spread) / mask * 0.25 * nl * POWER;
    let edge = (1.0 - dot(view, half).clamp(0.0, 1.0)).powi(5);
    f0.map(|f| (f + (1.0 - f) * edge) * peak)
}

#[cfg(test)]
#[path = "sunlight_tests.rs"]
mod tests;
