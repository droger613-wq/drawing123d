//! 擬真算繪的「攤平場景」：CPU 端建好 BVH、相機與材質，攤成純數字陣列，
//! 交給 GPU 版（pathtrace-gpu crate）上傳。本檔不依賴 wgpu，CPU 與 GPU
//! 共用同一份 BVH 與取景，畫面才對得起來。
//!
//! 座標先平移到場景中心再轉 f32，避免大座標在 f32 精度不足。

use crate::pathtrace::{Cam, Node, P3, build, camera, dot, srgb, sub, to_srgb};
use crate::raster::Scene;

/// 攤平的 BVH 節點。`count > 0` 是葉節點，三角形為 `[a, a+count)`；
/// 否則是內部節點，左子節點緊接在後（索引+1），右子節點索引是 `a`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlatNode {
    pub lo: [f32; 3],
    pub a: u32,
    pub hi: [f32; 3],
    pub count: u32,
}

/// GPU 算繪需要的一切（純資料，可直接上傳）。
#[derive(Clone, Debug, Default)]
pub struct TracePrep {
    pub width: u32,
    pub height: u32,
    /// 相機右方、上方、指向相機的方向（`dir`），皆單位向量。
    pub cam_r: [f32; 3],
    pub cam_u: [f32; 3],
    pub dir: [f32; 3],
    /// 畫面中心在 (r, u) 上的投影（已扣場景中心）。
    pub center: [f32; 2],
    /// 每 mm 幾像素。
    pub scale: f32,
    /// 射線起點沿 `dir` 的距離（已扣場景中心，在所有幾何之外）。
    pub origin_dist: f32,
    /// 平行光方向（指向光源）。
    pub light: [f32; 3],
    /// 陰影與反彈射線的起點偏移（mm，依場景大小）。
    pub eps: f32,
    pub nodes: Vec<FlatNode>,
    /// 每個三角形 3 個 `[x, y, z, 法線]`，依 BVH 葉節點順序；法線見 [`pack`]。
    pub tris: Vec<[f32; 4]>,
    /// 每個三角形 3 個：`[線性 r, g, b, 金屬度]`、`[自發光 r, g, b, 粗糙度]`、
    /// `[不透明度, 漆的強度, 漆的粗糙度, 0]`。
    pub mats: Vec<[f32; 4]>,
}

impl TracePrep {
    pub fn tri_count(&self) -> usize {
        self.tris.len() / 3
    }
}

/// 建攤平場景；沒有三角形回 None（呼叫端畫白圖）。
pub fn prepare(
    scene: &Scene,
    dir: P3,
    up: P3,
    width: u32,
    height: u32,
    fit: Option<[[f64; 2]; 2]>,
) -> Option<TracePrep> {
    if scene.triangles.is_empty() {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    let Cam { r, u, center, scale, dmax, light, .. } = camera(scene, dir, up, w, h, fit);
    // 場景包圍盒中心與大小
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (v, _, _) in &scene.triangles {
        for p in v {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let ext = sub(hi, lo);
    let diag = dot(ext, ext).sqrt().max(1e-6);

    let root = build(scene, (0..scene.triangles.len()).collect(), 0);
    let mut prep = TracePrep {
        width,
        height,
        cam_r: f32x3(r),
        cam_u: f32x3(u),
        dir: f32x3(dir),
        center: [(center[0] - dot(c, r)) as f32, (center[1] - dot(c, u)) as f32],
        scale: scale as f32,
        origin_dist: (dmax - dot(c, dir) + diag * 0.01 + 1.0) as f32,
        light: f32x3(light),
        eps: (diag * 2e-6).max(1e-4) as f32,
        nodes: Vec::new(),
        tris: Vec::with_capacity(scene.triangles.len() * 3),
        mats: Vec::with_capacity(scene.triangles.len() * 3),
    };
    flatten(scene, &root, c, &mut prep);
    Some(prep)
}

fn f32x3(v: P3) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn rel(p: P3, c: P3) -> [f32; 3] {
    f32x3(sub(p, c))
}

/// 前序走訪：內部節點後面先接左子樹，右子樹索引回填到 `a`。
fn flatten(scene: &Scene, n: &Node, c: P3, out: &mut TracePrep) {
    let at = out.nodes.len();
    out.nodes.push(FlatNode { lo: rel(n.lo, c), hi: rel(n.hi, c), a: 0, count: 0 });
    match (&n.left, &n.right) {
        (Some(l), Some(r)) => {
            flatten(scene, l, c, out);
            out.nodes[at].a = out.nodes.len() as u32;
            flatten(scene, r, c, out);
        }
        _ => {
            out.nodes[at].a = out.tri_count() as u32;
            out.nodes[at].count = n.tris.len() as u32;
            for &i in &n.tris {
                let (v, color, mat) = &scene.triangles[i];
                for (k, p) in v.iter().enumerate() {
                    let q = rel(*p, c);
                    out.tris.push([q[0], q[1], q[2], mat.normals.map_or(0.0, |n| pack(n[k]))]);
                }
                let base = color.map(srgb);
                out.mats.push([
                    base[0] as f32,
                    base[1] as f32,
                    base[2] as f32,
                    mat.metalness.clamp(0.0, 1.0),
                ]);
                out.mats.push([
                    mat.emissive[0],
                    mat.emissive[1],
                    mat.emissive[2],
                    mat.roughness.clamp(0.03, 1.0),
                ]);
                let unit = |v: f32| v.clamp(0.0, 1.0);
                out.mats.push([unit(mat.opacity), unit(mat.clearcoat), unit(mat.coat_roughness), 0.0]);
            }
        }
    }
}

/// 每個方向分成幾格；兩個相乘放得進 f32 能準確記的整數。
const GRID: f32 = 4095.0;

/// 單位向量壓成一個數（八面體展開），0 留給「沒有法線」。準到約 0.03 度。
fn pack(n: [f32; 3]) -> f32 {
    let size = n[0].abs() + n[1].abs() + n[2].abs();
    let (x, y) = (n[0] / size, n[1] / size);
    let (x, y) = if n[2] < 0.0 {
        ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y))
    } else {
        (x, y)
    };
    let step = |v: f32| ((v * 0.5 + 0.5) * (GRID - 1.0)).round();
    1.0 + step(x) + step(y) * GRID
}

/// GPU 讀回的線性亮度總和（每像素 `[r, g, b, _]`，`spp` 個樣本相加）轉成 RGBA8，
/// 色調映射與 CPU 版相同。
pub fn tonemap_sum(sum: &[[f32; 4]], spp: u32) -> Vec<u8> {
    let inv = 1.0 / spp.max(1) as f64;
    let mut rgba = Vec::with_capacity(sum.len() * 4);
    for px in sum {
        for k in 0..3 {
            rgba.push(to_srgb(px[k] as f64 * inv));
        }
        rgba.push(255);
    }
    rgba
}

/// 兩張 RGBA8 的差：(每通道平均絕對差, 任一通道差超過 `tol` 的像素比例)。
/// 用來比對 GPU 與 CPU 畫面（兩邊亂數不同，只能比統計）。
pub fn image_diff(a: &[u8], b: &[u8], tol: u8) -> (f64, f64) {
    if a.len() != b.len() || a.is_empty() {
        return (f64::INFINITY, 1.0);
    }
    let mut sum = 0u64;
    let mut bad = 0usize;
    let pixels = a.len() / 4;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let mut worst = 0u8;
        for k in 0..3 {
            let d = pa[k].abs_diff(pb[k]);
            sum += d as u64;
            worst = worst.max(d);
        }
        if worst > tol {
            bad += 1;
        }
    }
    (sum as f64 / (pixels * 3) as f64, bad as f64 / pixels as f64)
}

#[cfg(test)]
#[path = "pathtrace_prep_tests.rs"]
mod tests;
