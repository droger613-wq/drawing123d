//! CPU 光柵化：把三角形與線段畫到影像上，不需要顯示卡。純函式，方便單元測試。

/// 世界座標的三角形與線段，各自帶顏色。
pub struct Scene {
    pub triangles: Vec<([[f64; 3]; 3], [u8; 3])>,
    pub lines: Vec<([[f64; 3]; 2], [u8; 3])>,
}

type P3 = [f64; 3];

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize(v: P3) -> P3 {
    let len = dot(v, v).sqrt();
    if len < 1e-12 { [0.0; 3] } else { [v[0] / len, v[1] / len, v[2] / len] }
}

/// 有向面積的一半（邊 a→b 相對於點 p 的位置）；三點的 edge 比值就是重心座標。
fn edge(a: P3, b: P3, p: P3) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn put(rgba: &mut [u8], idx: usize, c: [u8; 3]) {
    let i = idx * 4;
    rgba[i] = c[0];
    rgba[i + 1] = c[1];
    rgba[i + 2] = c[2];
    rgba[i + 3] = 255;
}

/// 回傳 RGBA，長度 width*height*4。`dir` 是從目標指向相機的單位向量，`up` 是畫面上方。
pub fn render(scene: &Scene, dir: P3, up: P3, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut rgba = vec![255u8; w * h * 4];
    if w == 0 || h == 0 || (scene.triangles.is_empty() && scene.lines.is_empty()) {
        return rgba;
    }

    // 相機座標：視線 f = -dir，右方 r = f × up，上方 u = r × f
    let f = [-dir[0], -dir[1], -dir[2]];
    let r = normalize(cross(f, up));
    let u = cross(r, f);
    let proj = |p: P3| [dot(p, r), dot(p, u), dot(p, f)];
    // 光源方向：偏向相機的斜前上方
    let light = normalize([
        dir[0] + 0.4 * u[0] + 0.3 * r[0],
        dir[1] + 0.4 * u[1] + 0.3 * r[1],
        dir[2] + 0.4 * u[2] + 0.3 * r[2],
    ]);

    // 三角形的明暗在世界座標算法線；位置投影到相機座標
    let tris: Vec<([P3; 3], [u8; 3], f64)> = scene
        .triangles
        .iter()
        .map(|(v, c)| {
            let n = normalize(cross(sub(v[1], v[0]), sub(v[2], v[0])));
            let k = 0.35 + 0.65 * dot(n, light).abs();
            ([proj(v[0]), proj(v[1]), proj(v[2])], *c, k)
        })
        .collect();
    let lines: Vec<([P3; 2], [u8; 3])> = scene.lines.iter().map(|(v, c)| ([proj(v[0]), proj(v[1])], *c)).collect();

    // 所有點的範圍，等比例縮放置中，四周留 5%
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let (mut dlo, mut dhi) = (f64::INFINITY, f64::NEG_INFINITY);
    let pts = tris.iter().flat_map(|(v, _, _)| v.iter()).chain(lines.iter().flat_map(|(v, _)| v.iter()));
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
        dlo = dlo.min(p[2]);
        dhi = dhi.max(p[2]);
    }
    let span = |k: usize| {
        let s = hi[k] - lo[k];
        if s > 1e-9 { s } else { 1.0 }
    };
    let scale = (w as f64 * 0.9 / span(0)).min(h as f64 * 0.9 / span(1));
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    // 影像 y 向下，所以翻轉
    let to_px = |p: P3| [(p[0] - center[0]) * scale + w as f64 / 2.0, h as f64 / 2.0 - (p[1] - center[1]) * scale, p[2]];
    let tris_px: Vec<([P3; 3], [u8; 3], f64)> = tris.iter().map(|(v, c, k)| ([to_px(v[0]), to_px(v[1]), to_px(v[2])], *c, *k)).collect();
    let lines_px: Vec<([P3; 2], [u8; 3])> = lines.iter().map(|(v, c)| ([to_px(v[0]), to_px(v[1])], *c)).collect();
    let bias = 0.005 * (dhi - dlo).max(0.0);

    let mut zbuf = vec![f64::INFINITY; w * h];
    for (v, color, k) in tris_px.iter() {
        let (a, b, c) = (v[0], v[1], v[2]);
        let area = edge(a, b, c);
        if area.abs() < 1e-12 {
            continue;
        }
        let minx = a[0].min(b[0]).min(c[0]).floor().max(0.0);
        let maxx = a[0].max(b[0]).max(c[0]).ceil().min(w as f64 - 1.0);
        let miny = a[1].min(b[1]).min(c[1]).floor().max(0.0);
        let maxy = a[1].max(b[1]).max(c[1]).ceil().min(h as f64 - 1.0);
        if minx > maxx || miny > maxy {
            continue;
        }
        let shade = color.map(|ch| (ch as f64 * *k).round().clamp(0.0, 255.0) as u8);
        for py in miny as usize..=maxy as usize {
            for px in minx as usize..=maxx as usize {
                let p = [px as f64 + 0.5, py as f64 + 0.5, 0.0];
                // 重心座標：w0 對應 a、w1 對應 b、w2 對應 c
                let w0 = edge(b, c, p) / area;
                let w1 = edge(c, a, p) / area;
                let w2 = edge(a, b, p) / area;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let depth = w0 * a[2] + w1 * b[2] + w2 * c[2];
                let idx = py * w + px;
                if depth < zbuf[idx] {
                    zbuf[idx] = depth;
                    put(&mut rgba, idx, shade);
                }
            }
        }
    }

    // 線：被實體遮住的部分不畫（深度比緩衝大於容差）
    for (v, color) in lines_px.iter() {
        let (a, b) = (v[0], v[1]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let steps = (len.ceil() as usize).max(1);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let x = (a[0] + (b[0] - a[0]) * t).floor();
            let y = (a[1] + (b[1] - a[1]) * t).floor();
            let d = a[2] + (b[2] - a[2]) * t;
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                continue;
            }
            let idx = y as usize * w + x as usize;
            if d - bias <= zbuf[idx] {
                put(&mut rgba, idx, *color);
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    /// 從 +Z 往下看、上方為 +Y 的相機。
    fn top_cam() -> (P3, P3) {
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0])
    }

    fn pixel(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    /// 包住影像中心 (0,0) 的大三角形，z 為 `z`。
    fn big_tri(z: f64) -> [[f64; 3]; 3] {
        [[-10.0, -10.0, z], [10.0, -10.0, z], [0.0, 10.0, z]]
    }

    #[test]
    fn 單一三角形_中心有顏色_四角是白色() {
        let scene = Scene { triangles: vec![(big_tri(0.0), RED)], lines: vec![] };
        let (dir, up) = top_cam();
        let rgba = render(&scene, dir, up, 100, 100);
        let c = pixel(&rgba, 100, 50, 50);
        assert!(c[0] > 150 && c[1] < 80 && c[2] < 80, "中心應為紅色系，實際 {c:?}");
        for (x, y) in [(0, 0), (99, 0), (0, 99), (99, 99)] {
            assert_eq!(pixel(&rgba, 100, x, y), [255, 255, 255], "角落 ({x},{y}) 應為白色");
        }
    }

    #[test]
    fn 近的紅色蓋住遠的藍色_加入順序不影響結果() {
        let near = (big_tri(5.0), RED);
        let far = (big_tri(-5.0), BLUE);
        let (dir, up) = top_cam();
        let a = render(&Scene { triangles: vec![near, far], lines: vec![] }, dir, up, 100, 100);
        let b = render(&Scene { triangles: vec![far, near], lines: vec![] }, dir, up, 100, 100);
        let c = pixel(&a, 100, 50, 50);
        assert!(c[0] > 150 && c[2] < 80, "中心應偏紅，實際 {c:?}");
        assert_eq!(a, b, "加入順序不同，結果應相同");
    }

    #[test]
    fn 空場景全白() {
        let scene = Scene { triangles: vec![], lines: vec![] };
        let (dir, up) = top_cam();
        let rgba = render(&scene, dir, up, 8, 8);
        assert!(rgba.iter().all(|&v| v == 255));
        assert_eq!(rgba.len(), 8 * 8 * 4);
    }
}
