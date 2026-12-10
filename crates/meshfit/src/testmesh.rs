//! 測試用網格產生器（只在測試編譯）。剖面寫法與 `tests/fixtures/mesh-samples/gen_samples.py` 的 `revolve` 相同。

use geom::WeldedMesh;
use std::f64::consts::PI;

fn push_vertex(positions: &mut Vec<f32>, x: f64, y: f64, z: f64) -> u32 {
    let i = (positions.len() / 3) as u32;
    positions.extend([x as f32, y as f32, z as f32]);
    i
}

/// 把 (半徑, 高度) 剖面繞 Z 軸旋轉 n 段；loop_ 為真表示剖面是封閉圈（圓環）。
/// 半徑為 0 的剖面點在軸上只建一個頂點，所以不會有重合點與退化三角形。
pub(crate) fn revolve(profile: &[(f64, f64)], n: usize, loop_: bool) -> WeldedMesh {
    let mut positions: Vec<f32> = Vec::new();
    // idx[j][k]：剖面第 j 點、第 k 段角度的頂點編號
    let mut idx: Vec<Vec<u32>> = Vec::with_capacity(profile.len());
    for &(r, z) in profile {
        if r == 0.0 {
            let v = push_vertex(&mut positions, 0.0, 0.0, z);
            idx.push(vec![v; n]);
        } else {
            let row = (0..n)
                .map(|k| {
                    let th = 2.0 * PI * k as f64 / n as f64;
                    push_vertex(&mut positions, r * th.cos(), r * th.sin(), z)
                })
                .collect();
            idx.push(row);
        }
    }

    let mut indices: Vec<u32> = Vec::new();
    let segments = if loop_ { profile.len() } else { profile.len() - 1 };
    for j in 0..segments {
        let j1 = (j + 1) % profile.len();
        for k in 0..n {
            let k1 = (k + 1) % n;
            let (a, b, c, d) = (idx[j][k], idx[j1][k], idx[j1][k1], idx[j][k1]);
            for tri in [[a, b, c], [a, c, d]] {
                // 軸上的頂點會讓三角形退化，跳過
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
                    indices.extend(tri);
                }
            }
        }
    }

    let mut mesh = WeldedMesh { positions, indices };
    // 剖面方向不同會使整體內外翻轉；有號體積為負就整體反轉成朝外
    if geom::stl::mesh_volume(&mesh.positions, &mesh.indices) < 0.0 {
        for tri in mesh.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
    mesh
}

pub(crate) fn cylinder(r: f64, h: f64, n: usize) -> WeldedMesh {
    revolve(&[(0.0, 0.0), (r, 0.0), (r, h), (0.0, h)], n, false)
}

pub(crate) fn cone(r1: f64, r2: f64, h: f64, n: usize) -> WeldedMesh {
    revolve(&[(0.0, 0.0), (r1, 0.0), (r2, h), (0.0, h)], n, false)
}

/// 半圓剖面，兩端在軸上。
pub(crate) fn sphere(r: f64, rings: usize, n: usize) -> WeldedMesh {
    let profile: Vec<(f64, f64)> = (0..=rings)
        .map(|i| {
            let phi = PI * i as f64 / rings as f64;
            // 兩極精確取 0，避免 sin(π) 的微小誤差讓它不算在軸上
            let rad = if i == 0 || i == rings { 0.0 } else { r * phi.sin() };
            (rad, -r * phi.cos())
        })
        .collect();
    revolve(&profile, n, false)
}

pub(crate) fn torus(big: f64, small: f64, rings: usize, n: usize) -> WeldedMesh {
    let profile: Vec<(f64, f64)> = (0..rings)
        .map(|i| {
            let phi = 2.0 * PI * i as f64 / rings as f64;
            (big + small * phi.cos(), small * phi.sin())
        })
        .collect();
    revolve(&profile, n, true)
}

/// 每個座標加上高斯雜訊（Box–Muller）。固定種子，結果可重現。
pub(crate) fn add_noise(m: &mut WeldedMesh, sigma: f64, seed: u64) {
    let mut rng = fastrand::Rng::with_seed(seed);
    for v in &mut m.positions {
        let u1 = rng.f64().max(1e-12);
        let u2 = rng.f64();
        let g = (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos();
        *v = (f64::from(*v) + sigma * g) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(m: &WeldedMesh) -> bool {
        geom::stl::open_edge_count(&m.indices) == 0
    }

    #[test]
    fn cylinder_is_closed_with_expected_volume() {
        let m = cylinder(20.0, 40.0, 96);
        assert!(closed(&m));
        let v = geom::stl::mesh_volume(&m.positions, &m.indices);
        let exact = PI * 20.0 * 20.0 * 40.0;
        assert!((v - exact).abs() / exact < 0.01, "體積 {v}，預期 {exact}");
    }

    #[test]
    fn torus_is_closed() {
        assert!(closed(&torus(30.0, 8.0, 24, 48)));
    }

    #[test]
    fn cone_and_sphere_are_closed() {
        assert!(closed(&cone(20.0, 5.0, 40.0, 48)));
        assert!(closed(&cone(20.0, 0.0, 40.0, 48)));
        assert!(closed(&sphere(20.0, 16, 48)));
    }

    #[test]
    fn noise_is_deterministic() {
        let mut a = cylinder(20.0, 40.0, 32);
        let mut b = cylinder(20.0, 40.0, 32);
        let clean = cylinder(20.0, 40.0, 32).positions;
        add_noise(&mut a, 0.01, 7);
        add_noise(&mut b, 0.01, 7);
        assert_eq!(a.positions, b.positions);
        assert_ne!(a.positions, clean);
    }
}
