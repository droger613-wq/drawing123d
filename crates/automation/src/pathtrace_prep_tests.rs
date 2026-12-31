use super::*;
use crate::raster::TriMat;

fn grid_scene(n: usize) -> Scene {
    // n×n 塊斜放小方片，讓 BVH 分很多層
    let mut triangles = Vec::new();
    for i in 0..n {
        for j in 0..n {
            let (x, y, z) = (i as f64 * 3.0 + 500.0, j as f64 * 3.0 - 200.0, (i + j) as f64 * 0.5);
            let mat = TriMat { metalness: (i % 2) as f32, roughness: 0.4, ..Default::default() };
            triangles.push(([[x, y, z], [x + 2.0, y, z], [x + 2.0, y + 2.0, z + 1.0]], [200, 120, 40], mat));
            triangles.push(([[x, y, z], [x + 2.0, y + 2.0, z + 1.0], [x, y + 2.0, z + 1.0]], [40, 120, 200], TriMat::default()));
        }
    }
    Scene { triangles, lines: vec![], render: true }
}

const ISO: [f64; 3] = [0.5144957554275265, -0.6958824269064624, 0.5144957554275265];

#[test]
fn 空場景沒有攤平資料() {
    let s = Scene { triangles: vec![], lines: vec![], render: true };
    assert!(prepare(&s, ISO, [0.0, 0.0, 1.0], 64, 64, None).is_none());
}

#[test]
fn 每個三角形只出現在一個葉節點且範圍連續() {
    let s = grid_scene(12);
    let p = prepare(&s, ISO, [0.0, 0.0, 1.0], 64, 48, None).unwrap();
    assert_eq!(p.tri_count(), s.triangles.len());
    assert_eq!(p.mats.len(), s.triangles.len() * 3);
    let mut covered = vec![0u32; p.tri_count()];
    for n in &p.nodes {
        if n.count > 0 {
            for t in n.a..n.a + n.count {
                covered[t as usize] += 1;
            }
        } else {
            assert!((n.right() as usize) < p.nodes.len(), "右子節點索引越界");
        }
    }
    assert!(covered.iter().all(|&c| c == 1), "{covered:?}");
    assert!(p.nodes.len() > 10, "應該分出多層：{}", p.nodes.len());
}

#[test]
fn 座標已平移到場景中心() {
    let s = grid_scene(4);
    let p = prepare(&s, ISO, [0.0, 0.0, 1.0], 64, 64, None).unwrap();
    let max = p.tris.iter().flat_map(|v| v[..3].iter()).fold(0f32, |m, x| m.max(x.abs()));
    assert!(max < 20.0, "平移後應在中心附近：{max}");
    let root = p.nodes[0];
    for k in 0..3 {
        assert!(root.lo[k] <= root.hi[k]);
    }
}

/// 與 WGSL 同邏輯的 f32 走訪，確認攤平後的 BVH 找得到與暴力法相同的最近交點。
fn flat_hit(p: &TracePrep, o: [f32; 3], d: [f32; 3]) -> Option<(f32, u32)> {
    let mut best: Option<(f32, u32)> = None;
    let mut stack = vec![0u32];
    while let Some(ni) = stack.pop() {
        let n = p.nodes[ni as usize];
        let tmax = best.map(|b| b.0).unwrap_or(1e30);
        if !slab_box(&n, o, d, tmax) {
            continue;
        }
        if n.count > 0 {
            for t in n.a..n.a + n.count {
                if let Some(h) = tri_t(p, t, o, d) {
                    if best.is_none_or(|b| h < b.0) {
                        best = Some((h, t));
                    }
                }
            }
        } else {
            let (near, later) = if d[n.axis()] < 0.0 { (n.right(), ni + 1) } else { (ni + 1, n.right()) };
            stack.push(later);
            stack.push(near);
        }
    }
    best
}

fn slab_box(n: &FlatNode, o: [f32; 3], d: [f32; 3], tmax: f32) -> bool {
    let (mut t0, mut t1) = (0.0f32, tmax);
    for k in 0..3 {
        if d[k].abs() < 1e-12 {
            if o[k] < n.lo[k] || o[k] > n.hi[k] {
                return false;
            }
        } else {
            let inv = 1.0 / d[k];
            let (mut a, mut b) = ((n.lo[k] - o[k]) * inv, (n.hi[k] - o[k]) * inv);
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            t0 = t0.max(a);
            t1 = t1.min(b);
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

fn tri_t(p: &TracePrep, t: u32, o: [f32; 3], d: [f32; 3]) -> Option<f32> {
    let v = |k: usize| p.tris[t as usize * 3 + k];
    let (a, b, c) = (v(0), v(1), v(2));
    let s3 = |x: [f32; 4], y: [f32; 4]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
    let cr = |x: [f32; 3], y: [f32; 3]| [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    let dt = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let (e1, e2) = (s3(b, a), s3(c, a));
    let pv = cr(d, e2);
    let det = dt(e1, pv);
    if det.abs() < 1e-20 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = [o[0] - a[0], o[1] - a[1], o[2] - a[2]];
    let uu = dt(tv, pv) * inv;
    if !(0.0..=1.0).contains(&uu) {
        return None;
    }
    let q = cr(tv, e1);
    let ww = dt(d, q) * inv;
    if ww < 0.0 || uu + ww > 1.0 {
        return None;
    }
    let th = dt(e2, q) * inv;
    (th > p.eps * 0.01).then_some(th)
}

#[test]
fn 攤平_bvh_與暴力法找到同一個交點() {
    let s = grid_scene(10);
    let p = prepare(&s, ISO, [0.0, 0.0, 1.0], 40, 30, None).unwrap();
    let neg = [-p.dir[0], -p.dir[1], -p.dir[2]];
    let mut hits = 0;
    for py in 0..p.height {
        for px in 0..p.width {
            let sx = p.center[0] + (px as f32 + 0.5 - p.width as f32 / 2.0) / p.scale;
            let sy = p.center[1] + (p.height as f32 / 2.0 - (py as f32 + 0.5)) / p.scale;
            let o: [f32; 3] = std::array::from_fn(|k| p.cam_r[k] * sx + p.cam_u[k] * sy + p.dir[k] * p.origin_dist);
            let fast = flat_hit(&p, o, neg);
            let brute = (0..p.tri_count() as u32)
                .filter_map(|t| tri_t(&p, t, o, neg).map(|h| (h, t)))
                .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            match (fast, brute) {
                (Some(f), Some(b)) => {
                    assert!((f.0 - b.0).abs() < 1e-3, "像素 ({px},{py})：{f:?} vs {b:?}");
                    hits += 1;
                }
                (None, None) => {}
                other => panic!("像素 ({px},{py}) 不一致：{other:?}"),
            }
        }
    }
    assert!(hits > 200, "大部分像素應打到物件：{hits}");
}

#[test]
fn 色調映射與_cpu_版相同() {
    let sum = [[0.5f32 * 4.0, 0.0, 10.0 * 4.0, 0.0]];
    let rgba = tonemap_sum(&sum, 4);
    assert_eq!(rgba, vec![to_srgb(0.5), to_srgb(0.0), to_srgb(10.0), 255]);
}

#[test]
fn 影像差異統計() {
    let a = vec![10u8, 20, 30, 255, 0, 0, 0, 255];
    let b = vec![12u8, 20, 30, 255, 100, 0, 0, 255];
    let (mean, bad) = image_diff(&a, &b, 8);
    assert!((mean - 102.0 / 6.0).abs() < 1e-9);
    assert!((bad - 0.5).abs() < 1e-9);
    assert_eq!(image_diff(&a, &a, 0), (0.0, 0.0));
}

/// 著色器的 `unpack` 用同一套公式。
#[test]
fn 法線壓縮後差不到一點點() {
    let unpack = |v: f32| -> [f32; 3] {
        let i = v as u32 - 1;
        let at = |k: u32| k as f32 / (GRID - 1.0) * 2.0 - 1.0;
        let (x, y) = (at(i % GRID as u32), at(i / GRID as u32));
        let z = 1.0 - x.abs() - y.abs();
        let t = (-z).max(0.0);
        let n = [x - t.copysign(x), y - t.copysign(y), z];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|c| c / len)
    };
    for i in 0..2000 {
        let z = 1.0 - 2.0 * (i as f32 + 0.5) / 2000.0;
        let (r, a) = ((1.0 - z * z).sqrt(), i as f32 * 2.399_963);
        let n = [r * a.cos(), r * a.sin(), z];
        let v = pack(n);
        assert!(v >= 1.0 && v < 16_777_216.0 && v.fract() == 0.0);
        let back = unpack(v);
        assert!((0..3).all(|k| (back[k] - n[k]).abs() < 1.5e-3), "{n:?} {back:?}");
    }
    for axis in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]] {
        assert_eq!(unpack(pack(axis)).map(|c| c.round()), axis);
    }
}
