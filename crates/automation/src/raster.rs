//! CPU 光柵化：把三角形與線段畫到影像上，不需要顯示卡。純函式，方便單元測試。

/// 三角形材質（渲染模式用；一般模式只用顏色）。
#[derive(Clone, Copy, Debug)]
pub struct TriMat {
    pub metalness: f32,
    pub roughness: f32,
    /// 自發光（linear RGB）。
    pub emissive: [f32; 3],
    /// 不透明度，1 是不透明；擬真算繪把透明的畫成玻璃。
    pub opacity: f32,
    /// 亮光漆的強度與粗糙度，0 是沒有漆。
    pub clearcoat: f32,
    pub coat_roughness: f32,
    /// 曲面上的三角形：三個頂點圓滑的法線（世界座標、朝外）；平的為 None。
    pub normals: Option<crate::smooth::Normals>,
}
impl Default for TriMat {
    fn default() -> Self {
        Self { metalness: 0.0, roughness: 0.5, emissive: [0.0; 3], opacity: 1.0, clearcoat: 0.0, coat_roughness: 0.0, normals: None }
    }
}

impl TriMat {
    /// 擬真算繪裡是不是玻璃。
    pub fn is_glass(&self) -> bool {
        self.opacity < 0.99 && self.metalness <= 0.5
    }
}

/// 世界座標的三角形與線段，各自帶顏色。
/// `render` 為真時走渲染預覽風格：PBR＋ACES、環境漸層背景、不畫線段。
pub struct Scene {
    pub triangles: Vec<([[f64; 3]; 3], [u8; 3], TriMat)>,
    pub lines: Vec<([[f64; 3]; 2], [u8; 3])>,
    pub render: bool,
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


fn srgb_to_linear(c: f64) -> f64 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }
fn linear_to_srgb(c: f64) -> f64 { let c = c.clamp(0.0, 1.0); if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 } }
fn aces(x: f64) -> f64 { (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0) }

/// CPU 版 PBR 近似（對齊 GPU 渲染預覽）：GGX 直接光＋環境漫反射/鏡面＋ACES。
fn pbr_shade(color: [u8; 3], mat: TriMat, n: P3, dir: P3, light: P3) -> [u8; 3] {
    let base = color.map(|ch| srgb_to_linear(ch as f64 / 255.0));
    let metal = (mat.metalness as f64).clamp(0.0, 1.0);
    let rough = (mat.roughness as f64).clamp(0.04, 1.0);
    let v = normalize(dir);
    let l = normalize(light);
    let hv = normalize([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
    let ndl = dot(n, l).max(0.0);
    let ndv = dot(n, v).max(0.001);
    let ndh = dot(n, hv).max(0.0);
    let vdh = dot(v, hv).max(0.0);
    let alpha = rough * rough;
    let a2 = alpha * alpha;
    let d = a2 / (std::f64::consts::PI * (ndh * ndh * (a2 - 1.0) + 1.0).powi(2));
    let g1 = |x: f64| 2.0 * x / (x + (a2 + (1.0 - a2) * x * x).sqrt());
    let g = g1(ndl.max(0.001)) * g1(ndv);
    let f0 = base.map(|c| 0.04 + (c - 0.04) * metal);
    let fres = f0.map(|f| f + (1.0 - f) * (1.0 - vdh).powi(5));
    // 環境：天頂亮、地面暖的半球近似
    let hemi = 0.5 + 0.5 * n[2];
    let env = [0.55 + 0.35 * hemi, 0.58 + 0.34 * hemi, 0.62 + 0.32 * hemi];
    let refl = [2.0 * ndv * n[0] - v[0], 2.0 * ndv * n[1] - v[1], 2.0 * ndv * n[2] - v[2]];
    let r_hemi = 0.5 + 0.5 * refl[2];
    let env_spec = [0.45 + 0.55 * r_hemi, 0.48 + 0.54 * r_hemi, 0.52 + 0.52 * r_hemi];
    let spec_env_k = (1.0 - rough * 0.75) * (0.25 + 0.75 * (1.0 - ndv).powi(3).max(0.15));
    let mut out = [0u8; 3];
    for i in 0..3 {
        let diffuse = base[i] * (1.0 - metal) * (env[i] * 0.55 + ndl * 1.15);
        let spec_direct = d * g * fres[i] / (4.0 * ndl.max(0.001) * ndv) * ndl * 1.15;
        let spec_env = env_spec[i] * (f0[i] + (1.0 - f0[i]) * spec_env_k) * (1.0 - rough * 0.6);
        let lin = diffuse + spec_direct + spec_env + mat.emissive[i] as f64;
        out[i] = (linear_to_srgb(aces(lin * 1.05)) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// 回傳 RGBA，長度 width*height*4。`dir` 是從目標指向相機的單位向量，`up` 是畫面上方。
pub fn render(scene: &Scene, dir: P3, up: P3, width: u32, height: u32) -> Vec<u8> {
    render_framed(scene, dir, up, width, height, None)
}

/// 相機座標軸：右方 r、上方 u、視線 f。
fn camera_axes(dir: P3, up: P3) -> (P3, P3, P3) {
    let f = [-dir[0], -dir[1], -dir[2]];
    let r = normalize(cross(f, up));
    let u = cross(r, f);
    (r, u, f)
}

/// 一組世界座標點在畫面平面（右、上）的範圍 `[lo, hi]`；沒有點回 `None`。
/// 逐格輸出先掃過全部影格取聯集，再用 `render_framed` 固定構圖，避免鏡頭跟著物件跳動。
pub fn screen_extent(points: impl IntoIterator<Item = P3>, dir: P3, up: P3) -> Option<[[f64; 2]; 2]> {
    let (r, u, _) = camera_axes(dir, up);
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in points {
        let q = [dot(p, r), dot(p, u)];
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    (lo[0] <= hi[0]).then_some([lo, hi])
}

/// 同 `render`，`fit` 給了就用這個畫面範圍置中縮放（不依本張內容自動取景）。
pub fn render_framed(scene: &Scene, dir: P3, up: P3, width: u32, height: u32, fit: Option<[[f64; 2]; 2]>) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut rgba = vec![255u8; w * h * 4];
    if scene.render {
        // 環境漸層背景（工作室：上方偏亮、下方地面偏暖灰）
        for y in 0..h {
            let t = if h > 1 { y as f64 / (h - 1) as f64 } else { 0.0 };
            let top = [196.0, 205.0, 214.0];
            let bot = [128.0, 122.0, 114.0];
            let c = [0, 1, 2].map(|i| (top[i] + (bot[i] - top[i]) * t).round() as u8);
            for x in 0..w { put(&mut rgba, y * w + x, c); }
        }
    }
    if w == 0 || h == 0 || (scene.triangles.is_empty() && scene.lines.is_empty()) {
        return rgba;
    }

    // 相機座標：視線 f = -dir，右方 r = f × up，上方 u = r × f
    let (r, u, f) = camera_axes(dir, up);
    let proj = |p: P3| [dot(p, r), dot(p, u), dot(p, f)];
    // 光源方向：偏向相機的斜前上方
    let light = normalize([
        dir[0] + 0.4 * u[0] + 0.3 * r[0],
        dir[1] + 0.4 * u[1] + 0.3 * r[1],
        dir[2] + 0.4 * u[2] + 0.3 * r[2],
    ]);

    // 三角形的明暗在世界座標算法線；位置投影到相機座標
    let tris: Vec<([P3; 3], [u8; 3])> = scene
        .triangles
        .iter()
        .map(|(v, c, mat)| {
            let n = normalize(cross(sub(v[1], v[0]), sub(v[2], v[0])));
            // 法線朝向相機（雙面著色與舊行為一致）
            let n = if dot(n, dir) < 0.0 { [-n[0], -n[1], -n[2]] } else { n };
            let k = if scene.render {
                pbr_shade(*c, *mat, n, dir, light)
            } else {
                let k = 0.35 + 0.65 * dot(n, light).abs();
                c.map(|ch| (ch as f64 * k).round().clamp(0.0, 255.0) as u8)
            };
            ([proj(v[0]), proj(v[1]), proj(v[2])], k)
        })
        .collect();
    let lines: Vec<([P3; 2], [u8; 3])> = scene.lines.iter().map(|(v, c)| ([proj(v[0]), proj(v[1])], *c)).collect();

    // 所有點的範圍，等比例縮放置中，四周留 5%
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let (mut dlo, mut dhi) = (f64::INFINITY, f64::NEG_INFINITY);
    let pts = tris.iter().flat_map(|(v, _)| v.iter()).chain(lines.iter().flat_map(|(v, _)| v.iter()));
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
        dlo = dlo.min(p[2]);
        dhi = dhi.max(p[2]);
    }
    if let Some([flo, fhi]) = fit {
        lo = flo;
        hi = fhi;
    }
    let span = |k: usize| {
        let s = hi[k] - lo[k];
        if s > 1e-9 { s } else { 1.0 }
    };
    let scale = (w as f64 * 0.9 / span(0)).min(h as f64 * 0.9 / span(1));
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    // 影像 y 向下，所以翻轉
    let to_px = |p: P3| [(p[0] - center[0]) * scale + w as f64 / 2.0, h as f64 / 2.0 - (p[1] - center[1]) * scale, p[2]];
    let tris_px: Vec<([P3; 3], [u8; 3])> = tris.iter().map(|(v, c)| ([to_px(v[0]), to_px(v[1]), to_px(v[2])], *c)).collect();
    let lines_px: Vec<([P3; 2], [u8; 3])> = lines.iter().map(|(v, c)| ([to_px(v[0]), to_px(v[1])], *c)).collect();
    let bias = 0.005 * (dhi - dlo).max(0.0);

    let mut zbuf = vec![f64::INFINITY; w * h];
    for (v, color) in tris_px.iter() {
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
        let shade = *color;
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

    // 線：被實體遮住的部分不畫（深度比緩衝大於容差）；渲染模式不畫線
    if scene.render { return rgba; }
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
    fn tri(v: [[f64;3];3], c: [u8;3]) -> ([[f64;3];3], [u8;3], TriMat) { (v, c, TriMat::default()) }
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
        let scene = Scene { triangles: vec![tri(big_tri(0.0), RED)], lines: vec![], render: false };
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
        let near = tri(big_tri(5.0), RED);
        let far = tri(big_tri(-5.0), BLUE);
        let (dir, up) = top_cam();
        let a = render(&Scene { triangles: vec![near, far], lines: vec![], render: false }, dir, up, 100, 100);
        let b = render(&Scene { triangles: vec![far, near], lines: vec![], render: false }, dir, up, 100, 100);
        let c = pixel(&a, 100, 50, 50);
        assert!(c[0] > 150 && c[2] < 80, "中心應偏紅，實際 {c:?}");
        assert_eq!(a, b, "加入順序不同，結果應相同");
    }

    #[test]
    fn 空場景全白() {
        let scene = Scene { triangles: vec![], lines: vec![], render: false };
        let (dir, up) = top_cam();
        let rgba = render(&scene, dir, up, 8, 8);
        assert!(rgba.iter().all(|&v| v == 255));
        assert_eq!(rgba.len(), 8 * 8 * 4);
    }

    #[test]
    fn 渲染模式_環境背景且無線() {
        let scene = Scene { triangles: vec![tri(big_tri(0.0), RED)], lines: vec![([[-10.0,0.0,1.0],[10.0,0.0,1.0]], [0,0,0])], render: true };
        let (dir, up) = top_cam();
        let rgba = render(&scene, dir, up, 100, 100);
        assert_ne!(pixel(&rgba, 100, 0, 0), [255,255,255], "渲染背景不應全白");
        let c = pixel(&rgba, 100, 50, 50);
        assert!(c[0] > c[1] && c[0] > c[2], "中心應偏紅，實際 {c:?}");
    }
}
