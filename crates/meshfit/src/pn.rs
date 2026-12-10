//! PN 三角形與退化雙三次 Bézier（P5R-09）。公式照 `docs/p5r-plan.md` §7.2。
//!
//! 每個三角形由 3 個頂點與 3 個頂點法線算出三次 Bézier 三角形（10 個控制點），
//! 再用 Duffy 代換 r = 1−u、s = u(1−v)、t = uv 精確轉成 4×4 雙三次控制網。
//! 轉換是逐列升階，沒有任何近似。全部 `f64`。

type V3 = [f64; 3];

/// 4×4 控制網，`poles[i][j]`：i 是 u 方向（0＝收斂到第一個頂點），j 是 v 方向。
#[derive(Clone, Copy, Debug)]
pub struct PnPatch {
    pub poles: [[V3; 4]; 4],
}

/// 三次 Bézier 三角形的 10 個控制點，欄位名是 b 的下標 (i, j, k)，i+j+k = 3。
#[derive(Clone, Copy, Debug)]
pub(crate) struct PnTri {
    pub b300: V3,
    pub b030: V3,
    pub b003: V3,
    pub b210: V3,
    pub b120: V3,
    pub b021: V3,
    pub b012: V3,
    pub b102: V3,
    pub b201: V3,
    pub b111: V3,
}

/// 各點的加權和（權重由呼叫端給定）。
fn weighted(terms: &[(f64, V3)]) -> V3 {
    let mut out = [0.0; 3];
    for &(w, p) in terms {
        for c in 0..3 {
            out[c] += w * p[c];
        }
    }
    out
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// 邊上靠近 `pi` 那側的控制點：(2Pᵢ + Pⱼ − wᵢⱼ Nᵢ) / 3，wᵢⱼ = (Pⱼ − Pᵢ)·Nᵢ。
fn edge_point(pi: V3, pj: V3, ni: V3) -> V3 {
    let w = dot(sub(pj, pi), ni);
    weighted(&[(2.0 / 3.0, pi), (1.0 / 3.0, pj), (-w / 3.0, ni)])
}

pub(crate) fn pn_control_points(p: [V3; 3], n: [V3; 3]) -> PnTri {
    let [p1, p2, p3] = p;
    let [n1, n2, n3] = n;
    let b210 = edge_point(p1, p2, n1);
    let b120 = edge_point(p2, p1, n2);
    let b021 = edge_point(p2, p3, n2);
    let b012 = edge_point(p3, p2, n3);
    let b102 = edge_point(p3, p1, n3);
    let b201 = edge_point(p1, p3, n1);
    let sixth = 1.0 / 6.0;
    let e = weighted(&[(sixth, b210), (sixth, b120), (sixth, b021), (sixth, b012), (sixth, b102), (sixth, b201)]);
    let third = 1.0 / 3.0;
    let v = weighted(&[(third, p1), (third, p2), (third, p3)]);
    // E + (E − V) / 2
    let b111 = weighted(&[(1.5, e), (-0.5, v)]);
    PnTri { b300: p1, b030: p2, b003: p3, b210, b120, b021, b012, b102, b201, b111 }
}

/// 轉成 4×4 控制網：第 m 列是重心座標中 j+k = m 的點，從 m 次升階到 3 次。
fn to_patch(t: &PnTri) -> PnPatch {
    let third = 1.0 / 3.0;
    let two_thirds = 2.0 / 3.0;
    let row1 = [
        t.b210,
        weighted(&[(two_thirds, t.b210), (third, t.b201)]),
        weighted(&[(third, t.b210), (two_thirds, t.b201)]),
        t.b201,
    ];
    let row2 = [
        t.b120,
        weighted(&[(third, t.b120), (two_thirds, t.b111)]),
        weighted(&[(two_thirds, t.b111), (third, t.b102)]),
        t.b102,
    ];
    PnPatch { poles: [[t.b300; 4], row1, row2, [t.b030, t.b021, t.b012, t.b003]] }
}

/// `positions`、`normals` 每頂點 3 個數；`normals` 必須是單位向量。每個三角形回傳一片。
pub fn pn_patches(positions: &[f64], normals: &[f64], indices: &[u32]) -> Vec<PnPatch> {
    let at = |a: &[f64], i: u32| -> V3 {
        let k = i as usize * 3;
        [a[k], a[k + 1], a[k + 2]]
    };
    indices
        .chunks_exact(3)
        .map(|t| {
            let p = [at(positions, t[0]), at(positions, t[1]), at(positions, t[2])];
            let n = [at(normals, t[0]), at(normals, t[1]), at(normals, t[2])];
            to_patch(&pn_control_points(p, n))
        })
        .collect()
}

/// 以重心座標 (r, s, t) 求三次 Bézier 三角形的點。
#[allow(dead_code)] // 目前只有測試用來驗證控制網；之後的卡可能拿來檢查誤差
pub(crate) fn eval_tri(b: &PnTri, r: f64, s: f64, t: f64) -> V3 {
    weighted(&[
        (r * r * r, b.b300),
        (s * s * s, b.b030),
        (t * t * t, b.b003),
        (3.0 * r * r * s, b.b210),
        (3.0 * r * s * s, b.b120),
        (3.0 * s * s * t, b.b021),
        (3.0 * s * t * t, b.b012),
        (3.0 * r * t * t, b.b102),
        (3.0 * r * r * t, b.b201),
        (6.0 * r * s * t, b.b111),
    ])
}

fn bernstein3(x: f64) -> [f64; 4] {
    let y = 1.0 - x;
    [y * y * y, 3.0 * x * y * y, 3.0 * x * x * y, x * x * x]
}

/// 張量積求值 S(u, v) = Σᵢ Σⱼ Bᵢ(u) Bⱼ(v) poles[i][j]。
#[allow(dead_code)] // 同上
pub(crate) fn eval_patch(p: &PnPatch, u: f64, v: f64) -> V3 {
    let (bu, bv) = (bernstein3(u), bernstein3(v));
    let mut out = [0.0; 3];
    for i in 0..4 {
        for j in 0..4 {
            for c in 0..3 {
                out[c] += bu[i] * bv[j] * p.poles[i][j][c];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh;

    fn norm(a: V3) -> f64 {
        dot(a, a).sqrt()
    }

    fn unit(a: V3) -> V3 {
        let l = norm(a);
        [a[0] / l, a[1] / l, a[2] / l]
    }

    fn dist(a: V3, b: V3) -> f64 {
        norm(sub(a, b))
    }

    fn cross(a: V3, b: V3) -> V3 {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }

    /// 一個一般的三角形，頂點法線彼此不同且不等於面法線。
    fn general() -> ([V3; 3], [V3; 3]) {
        let p = [[1.0, 2.0, 0.5], [9.0, 1.0, 2.0], [3.0, 8.0, -1.0]];
        let n = [unit([0.2, -0.3, 1.0]), unit([-0.4, 0.1, 1.0]), unit([0.3, 0.5, 0.8])];
        (p, n)
    }

    #[test]
    fn patch_equals_triangle() {
        let (p, n) = general();
        let tri = pn_control_points(p, n);
        let patch = to_patch(&tri);
        for i in 0..20 {
            for j in 0..20 {
                let (u, v) = (f64::from(i) / 19.0, f64::from(j) / 19.0);
                let a = eval_patch(&patch, u, v);
                let b = eval_tri(&tri, 1.0 - u, u * (1.0 - v), u * v);
                assert!(dist(a, b) < 1e-12, "u={u} v={v}：差 {}", dist(a, b));
            }
        }
    }

    #[test]
    fn flat_triangle_stays_flat() {
        let (p, _) = general();
        let face = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let tri = pn_control_points(p, [face; 3]);
        let patch = to_patch(&tri);
        for row in patch.poles {
            for q in row {
                let d = dot(sub(q, p[0]), face).abs();
                assert!(d < 1e-12, "控制點離平面 {d}");
            }
        }
    }

    #[test]
    fn corners_and_edges() {
        let (p, n) = general();
        let tri = pn_control_points(p, n);
        let patch = pn_patches(&p.concat(), &n.concat(), &[0, 1, 2])[0];
        for v in [0.0, 0.25, 0.7, 1.0] {
            assert!(dist(eval_patch(&patch, 0.0, v), p[0]) < 1e-12, "S(0,{v}) 不是 P1");
        }
        assert!(dist(eval_patch(&patch, 1.0, 0.0), p[1]) < 1e-12);
        assert!(dist(eval_patch(&patch, 1.0, 1.0), p[2]) < 1e-12);
        let edge: Vec<V3> = (0..4).map(|i| patch.poles[i][0]).collect();
        assert_eq!(edge, vec![tri.b300, tri.b210, tri.b120, tri.b030]);
    }

    #[test]
    fn shared_edge_matches() {
        // 兩個三角形共用 P2P3：A = (P1,P2,P3)，B = (P4,P3,P2)，所以邊的方向相反
        let (p, n) = general();
        let p4 = [11.0, 9.0, 1.0];
        let n4 = unit([0.1, 0.2, 1.0]);
        let a = to_patch(&pn_control_points(p, n));
        let b = to_patch(&pn_control_points([p4, p[2], p[1]], [n4, n[2], n[1]]));
        for k in 0..=10 {
            let w = f64::from(k) / 10.0;
            let (pa, pb) = (eval_patch(&a, 1.0, w), eval_patch(&b, 1.0, 1.0 - w));
            assert!(dist(pa, pb) < 1e-12, "w={w}：差 {}", dist(pa, pb));
        }
    }

    #[test]
    fn sphere_patches_close_to_sphere() {
        let r0 = 10.0;
        let m = testmesh::sphere(r0, 8, 16);
        let positions: Vec<f64> = m.positions.iter().map(|&x| f64::from(x)).collect();
        let normals: Vec<f64> = positions.chunks_exact(3).flat_map(|q| unit([q[0], q[1], q[2]])).collect();
        let patches = pn_patches(&positions, &normals, &m.indices);
        let (mut pn_max, mut flat_max) = (0.0f64, 0.0f64);
        for (patch, t) in patches.iter().zip(m.indices.chunks_exact(3)) {
            let v = |i: u32| {
                let k = i as usize * 3;
                [positions[k], positions[k + 1], positions[k + 2]]
            };
            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
            for i in 0..5 {
                for j in 0..5 {
                    let (u, w) = (f64::from(i) / 4.0, f64::from(j) / 4.0);
                    pn_max = pn_max.max((norm(eval_patch(patch, u, w)) - r0).abs());
                    let flat = weighted(&[(1.0 - u, a), (u * (1.0 - w), b), (u * w, c)]);
                    flat_max = flat_max.max((norm(flat) - r0).abs());
                }
            }
        }
        println!("sphere_patches_close_to_sphere: 平面三角形最大偏差 {flat_max:.4}，PN 最大偏差 {pn_max:.4}");
        assert!(pn_max < 0.2, "PN 最大偏差 {pn_max}（平面三角形 {flat_max}）");
        assert!(pn_max < flat_max, "PN 沒有比平面三角形好：{pn_max} vs {flat_max}");
    }
}
