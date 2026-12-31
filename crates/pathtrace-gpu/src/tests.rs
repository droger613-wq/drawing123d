use super::*;
use automation::render_engine::{GpuTracer, Quality};
use automation::denoise::denoise;
use automation::pathtrace::{render_layers, render_pathtraced_threads};
use automation::pathtrace_prep::{image_diff, prepare, tonemap_sum};
use automation::raster::{Scene, TriMat};
use std::io::Write;
use std::time::Instant;

const SHADER: &str = include_str!("pathtrace.wgsl");

/// 測試輸出直接寫到 stderr（不經 libtest 擷取），CI 記錄裡看得到量到的數字。
fn log(msg: &str) {
    let _ = writeln!(std::io::stderr(), "[pathtrace-gpu] {msg}");
}

#[test]
fn 著色器能通過_naga_解析與驗證() {
    let module = naga::front::wgsl::parse_str(SHADER).unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::default())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn uniform_與節點排列和著色器一致() {
    assert_eq!(std::mem::size_of::<Params>(), 112);
    assert_eq!(std::mem::size_of::<GpuNode>(), 32);
}

fn raw(spp: u32) -> Quality {
    Quality { spp, denoise: false }
}

/// 地板＋金屬球＋紅色方塊，約 2,300 個三角形。
fn test_scene() -> Scene {
    let mut t = Vec::new();
    let diffuse = TriMat::default();
    let quad = |t: &mut Vec<_>, a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], col: [u8; 3], m: TriMat| {
        t.push(([a, b, c], col, m));
        t.push(([a, c, d], col, m));
    };
    quad(&mut t, [-60.0, -60.0, 0.0], [60.0, -60.0, 0.0], [60.0, 60.0, 0.0], [-60.0, 60.0, 0.0], [190, 190, 185], diffuse);
    // 方塊 20×20×20
    let (x0, x1, y0, y1, z1) = (10.0, 30.0, -30.0, -10.0, 20.0);
    let red = [200, 40, 40];
    quad(&mut t, [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], red, diffuse);
    quad(&mut t, [x0, y0, 0.0], [x1, y0, 0.0], [x1, y0, z1], [x0, y0, z1], red, diffuse);
    quad(&mut t, [x1, y0, 0.0], [x1, y1, 0.0], [x1, y1, z1], [x1, y0, z1], red, diffuse);
    quad(&mut t, [x0, y1, 0.0], [x0, y0, 0.0], [x0, y0, z1], [x0, y1, z1], red, diffuse);
    quad(&mut t, [x1, y1, 0.0], [x0, y1, 0.0], [x0, y1, z1], [x1, y1, z1], red, diffuse);
    // 金屬球，半徑 18，中心 (-15, 10, 18)
    let metal = TriMat { metalness: 1.0, roughness: 0.25, ..Default::default() };
    let (n_lat, n_lon) = (24usize, 48usize);
    let pt = |i: usize, j: usize| {
        let th = std::f64::consts::PI * i as f64 / n_lat as f64;
        let ph = 2.0 * std::f64::consts::PI * j as f64 / n_lon as f64;
        [-15.0 + 18.0 * th.sin() * ph.cos(), 10.0 + 18.0 * th.sin() * ph.sin(), 18.0 + 18.0 * th.cos()]
    };
    for i in 0..n_lat {
        for j in 0..n_lon {
            quad(&mut t, pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1), [220, 220, 225], metal);
        }
    }
    Scene { triangles: t, lines: vec![], render: true }
}

const ISO: [f64; 3] = [0.5144957554275265, -0.6958824269064624, 0.5144957554275265];
const ISO_UP: [f64; 3] = [-0.3086, 0.4174, 0.8551];

/// CI（macOS 有 Metal）會真的跑；沒有 GPU 的環境記一行 SKIP 就結束。
#[test]
fn gpu_與_cpu_畫面比對並量速度() {
    let scene = test_scene();
    let (w, h, spp) = (128u32, 96u32, 32u32);
    let tracer = WgpuTracer::default();
    let prep = prepare(&scene, ISO, ISO_UP, w, h, None).unwrap();
    let t = Instant::now();
    let gpu = match tracer.render(&prep, raw(spp), true) {
        Ok(img) => img,
        Err(e) => {
            log(&format!("SKIP 沒有可用的 GPU：{e}"));
            return;
        }
    };
    let gpu_first = t.elapsed();
    let t = Instant::now();
    let gpu2 = tracer.render(&prep, raw(spp), true).unwrap();
    let gpu_warm = t.elapsed();
    assert_eq!(gpu, gpu2, "同一個 GPU 兩次結果應相同（固定種子）");

    let threads = automation::pathtrace::worker_count(h as usize);
    let t = Instant::now();
    let cpu1 = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, spp, 1);
    let cpu_one = t.elapsed();
    let t = Instant::now();
    let cpu_n = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, spp, threads);
    let cpu_many = t.elapsed();
    assert_eq!(cpu1, cpu_n);

    let (mean, bad) = image_diff(&gpu, &cpu1, 64);
    log(&format!(
        "adapter={} tris={} {w}x{h} spp={spp} | GPU 首次(含建立)={:.3}s 熱={:.3}s | CPU 1緒={:.3}s {threads}緒={:.3}s | 平均差={mean:.2}/255 差>64 像素={:.2}%",
        tracer.adapter_name().unwrap_or_default(),
        scene.triangles.len(),
        gpu_first.as_secs_f64(),
        gpu_warm.as_secs_f64(),
        cpu_one.as_secs_f64(),
        cpu_many.as_secs_f64(),
        bad * 100.0,
    ));
    // 兩邊亂數不同、GPU 用 f32，只比統計：平均差與離群像素比例
    assert!(mean < 12.0, "GPU 與 CPU 畫面平均差太大：{mean:.2}");
    assert!(bad < 0.05, "GPU 與 CPU 差很多的像素太多：{:.2}%", bad * 100.0);
}

/// 大圖只量 GPU（debug 建置的 CPU 太慢，不放進一般測試）。
#[test]
fn gpu_大圖速度() {
    let scene = test_scene();
    let (w, h, spp) = (1280u32, 720u32, 16u32);
    let tracer = WgpuTracer::default();
    let prep = prepare(&scene, ISO, ISO_UP, w, h, None).unwrap();
    if let Err(e) = tracer.render(&prep, raw(1), true) {
        log(&format!("SKIP 沒有可用的 GPU：{e}"));
        return;
    }
    let t = Instant::now();
    let img = tracer.render(&prep, raw(spp), true).unwrap();
    let secs = t.elapsed().as_secs_f64();
    assert_eq!(img.len(), (w * h * 4) as usize);
    let samples = w as f64 * h as f64 * spp as f64;
    log(&format!(
        "adapter={} {w}x{h} spp={spp} GPU={secs:.3}s（{:.1} M 樣本/秒）",
        tracer.adapter_name().unwrap_or_default(),
        samples / secs / 1e6,
    ));
}

#[test]
fn 不允許軟體_gpu_時回錯誤讓_auto_改用_cpu() {
    let tracer = WgpuTracer::default();
    let scene = test_scene();
    let prep = prepare(&scene, ISO, ISO_UP, 64, 64, None).unwrap();
    match tracer.render(&prep, raw(1), false) {
        Ok(_) => log("有硬體 GPU，auto 會用 GPU"),
        Err(e) => log(&format!("auto 會改用 CPU：{e}")),
    }
}

/// 降噪後離「算很多次」的圖更近，而且 GPU 與 CPU 看起來一樣。效果好多少在 automation 的
/// denoise 測試裡量；這裡整張圖平均，大半是沒有雜點的背景。
#[test]
fn 降噪後更接近算很多次的圖() {
    let scene = test_scene();
    let (w, h, spp) = (100u32, 75u32, 4u32);
    let truth = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, 128, 8);
    let noisy = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, spp, 8);
    let clean = tonemap_sum(&denoise(render_layers(&scene, ISO, ISO_UP, w, h, None, spp, 8), 8), spp);
    let (before, _) = image_diff(&noisy, &truth, 64);
    let (after, bad) = image_diff(&clean, &truth, 64);
    log(&format!("降噪 {w}x{h} spp={spp}：平均差 {before:.2} → {after:.2}/255，差>64 像素={:.2}%", bad * 100.0));
    assert!(after < before, "降噪前 {before:.2}、降噪後 {after:.2}");

    let tracer = WgpuTracer::default();
    let prep = prepare(&scene, ISO, ISO_UP, w, h, None).unwrap();
    match tracer.render(&prep, Quality { spp, denoise: true }, true) {
        Ok(gpu) => {
            let (mean, _) = image_diff(&gpu, &truth, 64);
            let (apart, bad) = image_diff(&gpu, &clean, 64);
            log(&format!("GPU 降噪後平均差 {mean:.2}/255，與 CPU 差 {apart:.2}/255"));
            assert!(mean < before && apart < 2.0 && bad < 0.02, "GPU 降噪後 {mean:.2}，與 CPU 差 {apart:.2}、{bad:.3}");
        }
        Err(e) => log(&format!("SKIP 沒有可用的 GPU：{e}")),
    }
}

/// 玻璃與亮光漆：GPU 與 CPU 要一樣。
#[test]
fn 玻璃和亮光漆兩邊一致() {
    let mut scene = test_scene();
    for (_, color, mat) in &mut scene.triangles {
        match color {
            [200, 40, 40] => *mat = TriMat { roughness: 0.03, opacity: 0.35, ..Default::default() },
            [190, 190, 185] => *mat = TriMat { clearcoat: 1.0, ..Default::default() },
            _ => *mat = TriMat { roughness: 0.6, opacity: 0.6, ..Default::default() },
        }
    }
    let (w, h, spp) = (100u32, 75u32, 64u32);
    let cpu = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, spp, 8);
    let plain = render_pathtraced_threads(&test_scene(), ISO, ISO_UP, w, h, None, 4, 8);
    assert!(image_diff(&cpu, &plain, 64).0 > 1.0, "材質要看得出差別");
    let prep = prepare(&scene, ISO, ISO_UP, w, h, None).unwrap();
    match WgpuTracer::default().render(&prep, raw(spp), true) {
        Ok(gpu) => {
            let (mean, bad) = image_diff(&gpu, &cpu, 40);
            log(&format!("玻璃與漆：GPU 與 CPU 平均差 {mean:.2}/255，差>40 像素={:.2}%", bad * 100.0));
            assert!(mean < 2.0 && bad < 0.02, "平均差 {mean:.2}，差很多的像素 {bad:.3}");
        }
        Err(e) => log(&format!("SKIP 沒有可用的 GPU：{e}")),
    }
}

/// 一顆球（頂點法線朝外），半徑 `r`。
fn ball(at: [f64; 3], r: f64, color: [u8; 3], mat: TriMat) -> Vec<([[f64; 3]; 3], [u8; 3], TriMat)> {
    let dir = |i: usize, j: usize| -> [f64; 3] {
        let (a, b) = (std::f64::consts::PI * i as f64 / 12.0, std::f64::consts::TAU * j as f64 / 24.0);
        [a.sin() * b.cos(), a.sin() * b.sin(), a.cos()]
    };
    let mut out = Vec::new();
    for i in 0..12 {
        for j in 0..24 {
            let (p, q, s, t) = (dir(i, j), dir(i + 1, j), dir(i + 1, j + 1), dir(i, j + 1));
            let mut push = |n: [[f64; 3]; 3]| {
                let v = n.map(|n| std::array::from_fn(|k| at[k] + r * n[k]));
                out.push((v, color, TriMat { normals: Some(n.map(|n| n.map(|c| c as f32))), ..mat }));
            };
            if i < 11 {
                push([p, q, s]);
            }
            if i > 0 {
                push([p, s, t]);
            }
        }
    }
    out
}

/// 曲面、亮點和柔和的影子：GPU 與 CPU 要一樣。
#[test]
fn 曲面和亮點兩邊一致() {
    let mut scene = test_scene();
    let looks = [
        ([-20.0, -25.0, 45.0], TriMat { metalness: 1.0, roughness: 0.05, ..Default::default() }),
        ([15.0, 0.0, 50.0], TriMat { clearcoat: 1.0, ..Default::default() }),
        ([0.0, 25.0, 55.0], TriMat { roughness: 0.03, opacity: 0.3, ..Default::default() }),
    ];
    for (at, mat) in looks {
        scene.triangles.extend(ball(at, 11.0, [210, 200, 180], mat));
    }
    let (w, h, spp) = (100u32, 75u32, 64u32);
    let cpu = render_pathtraced_threads(&scene, ISO, ISO_UP, w, h, None, spp, 8);
    let prep = prepare(&scene, ISO, ISO_UP, w, h, None).unwrap();
    match WgpuTracer::default().render(&prep, raw(spp), true) {
        Ok(gpu) => {
            let (mean, bad) = image_diff(&gpu, &cpu, 40);
            log(&format!("曲面與亮點：GPU 與 CPU 平均差 {mean:.2}/255，差>40 像素={:.2}%", bad * 100.0));
            assert!(mean < 2.0 && bad < 0.02, "平均差 {mean:.2}，差很多的像素 {bad:.3}");
        }
        Err(e) => log(&format!("SKIP 沒有可用的 GPU：{e}")),
    }
}
