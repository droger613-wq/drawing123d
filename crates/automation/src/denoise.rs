//! 擬真算繪的降噪：只磨平反彈光的雜點，物件邊緣、陰影和鏡中倒影維持清楚。
//!
//! 直接照到的光和陰影本來就沒有雜點，原樣保留；只有反彈光要處理。算圖時順便記下
//! 每個像素第一個打到的表面（法線、深度、顏色），用它認出哪些鄰居是同一片面，再依
//! 實際的亂度決定磨多少（À-Trous 小波，Dammertz 等人 2010；亂度引導參考 SVGF，2017）。
//! CPU 與 GPU 算出來的圖走同一個函式。

use crate::pathtrace::for_rows_parallel;

/// 一個像素的分層結果；[`denoise`] 收到的是全部樣本的總和。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixel {
    /// 第一個表面直接的亮度（沒打到東西就是背景）；w 是反彈光亮度的平方和。
    pub direct: [f32; 4],
    /// 反彈光；w 是第一個表面的深度。
    pub indirect: [f32; 4],
    /// 第一個表面的法線；w 是打到表面的樣本數。
    pub normal: [f32; 4],
    /// 第一個表面的顏色；w 是 [`gloss`] 的總和。
    pub albedo: [f32; 4],
}

/// 整張圖的分層結果，與算圖時的取景。
#[derive(Clone, Debug, Default)]
pub struct Layers {
    pub width: usize,
    pub spp: u32,
    /// 相機右方、上方、指向相機的方向。
    pub axes: [[f32; 3]; 3],
    /// 每 mm 幾像素。
    pub scale: f32,
    pub pixels: Vec<Pixel>,
}

/// 反光的程度：一般表面 0、霧面金屬 1、鏡面 [`MIRROR`]；磨砂玻璃用 [`FROST`]。
pub fn gloss(metal: bool, rough: f32) -> f32 {
    match (metal, rough < 0.1) {
        (false, _) => 0.0,
        (true, false) => 1.0,
        (true, true) => MIRROR,
    }
}

const MIRROR: f32 = 4.0;
/// 磨砂玻璃：和一般表面一樣磨，但不和旁邊的一般表面混在一起。
pub(crate) const FROST: f32 = -1.0;
/// 一般表面磨幾輪；金屬只磨第一輪，倒影才不會糊。
const PASSES: usize = 4;
/// 差多少倍亂度以內算是雜點。
const NOISE: f32 = 3.0;
/// 樣本少於這個數時，單一像素看不出亂度，改看附近。
const FEW: u32 = 4;
const KERNEL: [f32; 3] = [3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];

fn dot(a: [f32; 4], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn lum(c: [f32; 4]) -> f32 {
    dot(c, [0.2126, 0.7152, 0.0722])
}

/// 磨平雜點，回傳每像素的亮度總和（與沒降噪時同一種單位，交給 `tonemap_sum`）。
pub fn denoise(mut layers: Layers, threads: usize) -> Vec<[f32; 4]> {
    let w = layers.width;
    if w == 0 || layers.pixels.is_empty() {
        return Vec::new();
    }
    let spp = layers.spp.max(1);
    for_rows_parallel(&mut layers.pixels, w, threads, &|_, row: &mut [Pixel]| {
        row.iter_mut().for_each(|p| *p = split(*p, spp));
    });
    let view = View::new(&layers);
    let mut light: Vec<[f32; 4]> = layers.pixels.iter().map(|p| p.indirect).collect();
    let mut next = light.clone();
    if spp < FEW {
        for_rows_parallel(&mut next, w, threads, &|y, row: &mut [[f32; 4]]| {
            row.iter_mut().enumerate().for_each(|(x, out)| out[3] = view.spread(&light, x, y));
        });
        std::mem::swap(&mut light, &mut next);
    }
    for pass in 0..PASSES {
        for_rows_parallel(&mut next, w, threads, &|y, row: &mut [[f32; 4]]| {
            row.iter_mut().enumerate().for_each(|(x, out)| *out = view.smooth(&light, x, y, pass));
        });
        std::mem::swap(&mut light, &mut next);
    }
    let n = spp as f32;
    for_rows_parallel(&mut light, w, threads, &|y, row: &mut [[f32; 4]]| {
        for (x, l) in row.iter_mut().enumerate() {
            let p = &layers.pixels[y * w + x];
            *l = std::array::from_fn(|k| if k < 3 { (p.direct[k] + l[k] * p.albedo[k]) * n } else { 0.0 });
        }
    });
    light
}

/// 總和換成平均：反彈光除掉表面顏色（w 改放亂度），法線轉成單位長（w 改放深度，
/// 沒打到東西為負）。
fn split(p: Pixel, spp: u32) -> Pixel {
    let n = spp as f32;
    let hits = p.normal[3];
    let mean = p.indirect.map(|v| v / n);
    let mut albedo = p.albedo.map(|v| (v / n).max(1e-3));
    let bright = lum(albedo);
    let noise = (p.direct[3] / n - lum(mean) * lum(mean)).max(0.0) / (n - 1.0).max(1.0);
    let len = dot(p.normal, [p.normal[0], p.normal[1], p.normal[2]]).sqrt().max(1e-9);
    albedo[3] = p.albedo[3] / hits.max(1.0);
    let depth = if hits > 0.0 { p.indirect[3] / hits } else { -1.0 };
    Pixel {
        direct: p.direct.map(|v| v / n),
        indirect: [mean[0] / albedo[0], mean[1] / albedo[1], mean[2] / albedo[2], noise / (bright * bright)],
        normal: [p.normal[0] / len, p.normal[1] / len, p.normal[2] / len, depth],
        albedo,
    }
}

struct View<'a> {
    w: i32,
    h: i32,
    pixels: &'a [Pixel],
    axes: [[f32; 3]; 3],
    scale: f32,
}

impl<'a> View<'a> {
    fn new(l: &'a Layers) -> Self {
        let h = l.pixels.len() / l.width;
        Self { w: l.width as i32, h: h as i32, pixels: &l.pixels, axes: l.axes, scale: l.scale }
    }

    /// 偏移後的像素位置；超出畫面為 None。
    fn at(&self, x: usize, y: usize, dx: i32, dy: i32) -> Option<usize> {
        let (x, y) = (x as i32 + dx, y as i32 + dy);
        (x >= 0 && x < self.w && y >= 0 && y < self.h).then(|| (y * self.w + x) as usize)
    }

    /// 兩個像素多像是同一片面（0～1）：法線接近、在同一個平面上、同一類表面。
    fn alike(&self, p: usize, q: usize, dx: i32, dy: i32) -> f32 {
        let (a, b) = (&self.pixels[p], &self.pixels[q]);
        if b.normal[3] < 0.0 || (a.albedo[3] - b.albedo[3]).abs() > 0.25 {
            return 0.0;
        }
        let facing = dot(a.normal, [b.normal[0], b.normal[1], b.normal[2]]).clamp(0.0, 1.0);
        let [r, u, d] = self.axes;
        // q 離 p 所在平面幾個像素；深度往遠處增加，所以沿 d 的反方向
        let off = dot(a.normal, r) * dx as f32
            - dot(a.normal, u) * dy as f32
            - dot(a.normal, d) * (b.normal[3] - a.normal[3]) * self.scale;
        facing.powi(64) * (-off.abs()).exp()
    }

    /// 樣本太少時的亂度：附近同一片面的亮度差多少。
    fn spread(&self, light: &[[f32; 4]], x: usize, y: usize) -> f32 {
        let p = y * self.w as usize + x;
        if self.pixels[p].normal[3] < 0.0 {
            return 0.0;
        }
        let (mut sum, mut square, mut weight) = (0.0, 0.0, 0.0);
        for (dx, dy) in around(3) {
            let Some(q) = self.at(x, y, dx, dy) else { continue };
            let (w, l) = (self.alike(p, q, dx, dy), lum(light[q]));
            sum += w * l;
            square += w * l * l;
            weight += w;
        }
        let mean = sum / weight.max(1e-9);
        (square / weight.max(1e-9) - mean * mean).max(light[p][3])
    }

    /// 這個像素附近平均的亂度；單一像素的估計本身就不準。
    fn noise(&self, light: &[[f32; 4]], x: usize, y: usize) -> f32 {
        let p = y * self.w as usize + x;
        let (mut sum, mut weight) = (0.0, 0.0);
        for (dx, dy) in around(1) {
            let Some(q) = self.at(x, y, dx, dy) else { continue };
            if (dx, dy) == (0, 0) || self.alike(p, q, dx, dy) > 0.05 {
                let w = ((2 - dx.abs()) * (2 - dy.abs())) as f32;
                sum += w * light[q][3];
                weight += w;
            }
        }
        sum / weight
    }

    /// 第 `pass` 輪：和相隔 2^pass 像素的鄰居平均，只算同一片面而且亮度差在亂度以內的。
    fn smooth(&self, light: &[[f32; 4]], x: usize, y: usize, pass: usize) -> [f32; 4] {
        let p = y * self.w as usize + x;
        let here = light[p];
        let gloss = self.pixels[p].albedo[3];
        let keep = gloss > 1.5 || (gloss > 0.25 && pass > 0);
        if self.pixels[p].normal[3] < 0.0 || keep {
            return here;
        }
        let (step, bright) = (1 << pass, lum(here));
        let range = NOISE * self.noise(light, x, y).sqrt() + 1e-4;
        let mut weight = KERNEL[0] * KERNEL[0];
        let mut sum = here.map(|v| v * weight);
        sum[3] *= weight;
        for (i, j) in around(2).filter(|o| *o != (0, 0)) {
            let (dx, dy) = (i * step, j * step);
            let Some(q) = self.at(x, y, dx, dy) else { continue };
            let there = light[q];
            let w = KERNEL[i.unsigned_abs() as usize]
                * KERNEL[j.unsigned_abs() as usize]
                * self.alike(p, q, dx, dy)
                * (-(lum(there) - bright).abs() / range).exp();
            (0..3).for_each(|k| sum[k] += w * there[k]);
            sum[3] += w * w * there[3];
            weight += w;
        }
        [sum[0] / weight, sum[1] / weight, sum[2] / weight, sum[3] / (weight * weight)]
    }
}

fn around(n: i32) -> impl Iterator<Item = (i32, i32)> {
    (-n..=n).flat_map(move |dy| (-n..=n).map(move |dx| (dx, dy)))
}

#[cfg(test)]
#[path = "denoise_tests.rs"]
mod tests;
