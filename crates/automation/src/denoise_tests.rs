use super::*;
use crate::pathtrace::{render_layers, render_pathtraced_threads};
use crate::pathtrace_prep::{image_diff, tonemap_sum};
use crate::raster::{Scene, TriMat};

const DIR: [f64; 3] = [0.5144957554275265, -0.6958824269064624, 0.5144957554275265];
const UP: [f64; 3] = [-0.3086, 0.4174, 0.8551];
const SIZE: (u32, u32) = (96, 72);

fn quad(t: &mut Scene, p: [[f64; 3]; 4], color: [u8; 3], mat: TriMat) {
    t.triangles.push(([p[0], p[1], p[2]], color, mat));
    t.triangles.push(([p[0], p[2], p[3]], color, mat));
}

/// 地板上立著一面紅牆，牆後有影子。
fn wall(mat: TriMat) -> Scene {
    let mut s = Scene { triangles: vec![], lines: vec![], render: true };
    let floor = [[-40.0, -40.0, 0.0], [40.0, -40.0, 0.0], [40.0, 40.0, 0.0], [-40.0, 40.0, 0.0]];
    quad(&mut s, floor, [200, 200, 200], TriMat::default());
    quad(&mut s, [[-20.0, 0.0, 0.0], [20.0, 0.0, 0.0], [20.0, 0.0, 30.0], [-20.0, 0.0, 30.0]], [200, 40, 40], mat);
    s
}

fn raw(s: &Scene, spp: u32) -> Vec<u8> {
    render_pathtraced_threads(s, DIR, UP, SIZE.0, SIZE.1, None, spp, 4)
}

fn layers(s: &Scene, spp: u32) -> Layers {
    render_layers(s, DIR, UP, SIZE.0, SIZE.1, None, spp, 4)
}

fn clean(s: &Scene, spp: u32) -> Vec<u8> {
    tonemap_sum(&denoise(layers(s, spp), 4), spp)
}

#[test]
fn 雜點變少() {
    let s = wall(TriMat::default());
    let truth = raw(&s, 256);
    for spp in [1, 4, 16] {
        let (before, _) = image_diff(&raw(&s, spp), &truth, 64);
        let (after, _) = image_diff(&clean(&s, spp), &truth, 64);
        assert!(after < before, "取樣 {spp} 次：{before:.2} → {after:.2}");
    }
}

/// 四周都是同一片一般表面的像素（不含背景、物件邊緣和金屬）。
fn inside(l: &Layers) -> Vec<bool> {
    let (w, n) = (l.width, l.spp as f32);
    let whole = |p: &Pixel| p.normal[3] == n && p.albedo[3] == 0.0;
    let same = |a: &Pixel, b: &Pixel| (0..3).all(|k| (a.normal[k] - b.normal[k]).abs() < 1e-3 * n);
    let near = |i: usize, p: &Pixel| {
        [i.wrapping_sub(1), i + 1, i.wrapping_sub(w), i + w].iter().all(|q| l.pixels.get(*q).is_some_and(|q| same(p, q)))
    };
    l.pixels.iter().enumerate().map(|(i, p)| whole(p) && near(i, p)).collect()
}

/// 表面內部的反彈光和標準答案差多少（方均根）。
fn error(light: &[[f32; 4]], spp: u32, truth: &[[f32; 4]], picked: &[bool]) -> f32 {
    let off = |(a, b): (&[f32; 4], &[f32; 4])| (lum(*a) / spp as f32 - lum(*b) / 256.0).powi(2);
    let all: Vec<f32> = light.iter().zip(truth).zip(picked).filter(|(_, p)| **p).map(|(ab, _)| off(ab)).collect();
    (all.iter().sum::<f32>() / all.len() as f32).sqrt()
}

#[test]
fn 表面內部的雜點少一半以上() {
    let s = wall(TriMat::default());
    // 只比反彈光：直接的光和陰影不歸降噪管
    let bounced = |l: &Layers| -> Vec<[f32; 4]> { l.pixels.iter().map(|p| p.indirect).collect() };
    let best = layers(&s, 256);
    let (truth, picked) = (bounced(&best), inside(&best));
    for spp in [4, 16, 64] {
        let l = layers(&s, spp);
        let before = error(&bounced(&l), spp, &truth, &picked);
        let direct: Vec<[f32; 4]> = l.pixels.iter().map(|p| p.direct).collect();
        let mut clean = denoise(l, 4);
        clean.iter_mut().zip(&direct).for_each(|(c, d)| (0..3).for_each(|k| c[k] -= d[k]));
        let after = error(&clean, spp, &truth, &picked);
        // 直接寫 stderr，自動檢查的記錄裡看得到數字
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("[denoise] 取樣 {spp} 次：{before:.5} → {after:.5}\n"),
        );
        // 標準答案自己也有雜點，取樣多時比不出來
        assert!(spp == 64 || after < before * 0.5, "取樣 {spp} 次：{before:.5} → {after:.5}");
    }
}

#[test]
fn 分層加起來就是原來的圖() {
    let s = wall(TriMat { metalness: 1.0, roughness: 0.3, ..Default::default() });
    let sum: Vec<[f32; 4]> =
        layers(&s, 3).pixels.iter().map(|p| std::array::from_fn(|k| p.direct[k] + p.indirect[k])).collect();
    let (_, bad) = image_diff(&tonemap_sum(&sum, 3), &raw(&s, 3), 1);
    assert_eq!(bad, 0.0);
}

#[test]
fn 執行緒數不影響結果() {
    let s = wall(TriMat::default());
    let one = denoise(layers(&s, 2), 1);
    assert_eq!(one, denoise(layers(&s, 2), 7));
}

/// 左半是牆、右半是地板，顏色和法線都不同：磨完不能混到對面。
#[test]
fn 邊緣兩邊不會混在一起() {
    let (w, h) = (32, 16);
    let side = |x: usize| if x < w / 2 { ([1.0, 0.0, 0.0, 1.0], 0.2) } else { ([0.0, 0.0, 1.0, 1.0], 0.9) };
    let pixels = (0..w * h)
        .map(|i| {
            let (normal, l) = side(i % w);
            Pixel { indirect: [l, l, l, 5.0], normal, albedo: [1.0, 1.0, 1.0, 0.0], ..Default::default() }
        })
        .collect();
    let axes = [[0.7, 0.7, 0.0], [0.0, 0.0, 1.0], [0.7, -0.7, 0.0]];
    let out = denoise(Layers { width: w, spp: 1, axes, scale: 1.0, pixels }, 1);
    for (i, px) in out.iter().enumerate() {
        assert!((px[0] - side(i % w).1).abs() < 1e-3, "第 {} 欄變成 {}", i % w, px[0]);
    }
}

#[test]
fn 鏡面的倒影不動() {
    let s = wall(TriMat { metalness: 1.0, roughness: 0.05, ..Default::default() });
    let l = layers(&s, 4);
    let mirror: Vec<bool> = l.pixels.iter().map(|p| p.normal[3] == 4.0 && p.albedo[3] == 4.0 * MIRROR).collect();
    assert!(mirror.iter().filter(|m| **m).count() > 100);
    let before: Vec<[f32; 4]> = l.pixels.iter().map(|p| std::array::from_fn(|k| p.direct[k] + p.indirect[k])).collect();
    let after = denoise(l, 4);
    for ((a, b), _) in after.iter().zip(&before).zip(&mirror).filter(|(_, m)| **m) {
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-3), "{a:?} {b:?}");
    }
}

#[test]
fn 空的圖() {
    assert!(denoise(Layers::default(), 4).is_empty());
}
