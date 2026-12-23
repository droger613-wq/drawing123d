//! 從網格上點一下，估出那個位置的平面（剖面重建選切面用）。

use crate::primitive::{add, cross, dot, norm, scale, sub, V3};
use geom::WeldedMesh;

/// 相鄰三角形的法向差在這個餘弦以內（約 0.1°）就是同一個平面，直接用它。
const FLAT_COS: f64 = 0.999_998_5;
/// 估計雜訊網格時，取多大範圍內的三角形（外框對角線的比例）：至少前者，三角形較大時最多到後者。
const REACH: (f64, f64) = (0.02, 0.1);
/// 範圍至少是點到的三角形邊長的幾倍，才有足夠的三角形可以平均。
const REACH_EDGES: f64 = 4.0;

/// 點到的位置與單位法向，都是世界座標；法向朝向觀看者。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickedPlane {
    pub point: V3,
    pub normal: V3,
}

/// 射線與三角形的交點距離（以 `dir` 長度為單位）；背後或擦邊時沒有。
fn hit(origin: V3, dir: V3, [a, b, c]: [V3; 3]) -> Option<f64> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() <= 1e-12 * norm(e1) * norm(e2) * norm(dir) {
        return None;
    }
    let s = sub(origin, a);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(dir, q) / det;
    let t = dot(e2, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

/// 三角形的面積向量（長度是面積的兩倍）。
fn area_vector([a, b, c]: [V3; 3]) -> V3 {
    cross(sub(b, a), sub(c, a))
}

fn unit(v: V3) -> Option<V3> {
    let n = norm(v);
    (n.is_finite() && n > 0.0).then(|| scale(v, 1.0 / n))
}

/// 射線（世界座標）第一個打到的網格位置與該處平面；`to_world` 是網格的世界矩陣（column-major）。
///
/// 平整的面直接用該面的法向；掃描網格每個三角形都有雜訊，改取附近三角形的平均。
pub fn pick_plane(mesh: &WeldedMesh, to_world: &[f64; 16], origin: V3, dir: V3) -> Option<PickedPlane> {
    let m = to_world;
    let points: Vec<V3> = mesh
        .positions
        .chunks_exact(3)
        .map(|p| {
            let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
            [0, 1, 2].map(|r| m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r])
        })
        .collect();
    let corners = |t: &[u32]| [0, 1, 2].map(|k| points[t[k] as usize]);
    let (distance, seed) = mesh
        .indices
        .chunks_exact(3)
        .filter_map(|t| hit(origin, dir, corners(t)).map(|d| (d, t)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let point = add(origin, scale(dir, distance));
    let first = unit(area_vector(corners(seed)))?;

    let flat = mesh.indices.chunks_exact(3).any(|t| {
        t.iter().filter(|v| seed.contains(v)).count() == 2
            && unit(area_vector(corners(t))).is_some_and(|n| dot(n, first) > FLAT_COS)
    });
    let normal = if flat { first } else { {
        let [a, b, c] = corners(seed);
        let edge = norm(sub(b, a)).max(norm(sub(c, b))).max(norm(sub(a, c)));
        average_normal(mesh, &points, point, first, edge)
    } };
    let normal = if dot(normal, dir) > 0.0 { scale(normal, -1.0) } else { normal };
    Some(PickedPlane { point, normal })
}

/// `point` 附近、朝向與 `first` 接近的三角形的平均法向；先放寬再收緊，減少起始三角形的雜訊影響。
fn average_normal(mesh: &WeldedMesh, points: &[V3], point: V3, first: V3, edge: f64) -> V3 {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let size = norm(sub(hi, lo));
    let reach = (REACH_EDGES * edge).clamp(REACH.0 * size, REACH.1 * size);
    let near: Vec<V3> = mesh
        .indices
        .chunks_exact(3)
        .map(|t| [0, 1, 2].map(|k| points[t[k] as usize]))
        .filter(|&[a, b, c]| norm(sub(scale(add(add(a, b), c), 1.0 / 3.0), point)) <= reach)
        .map(area_vector)
        .collect();
    let mut normal = first;
    for degrees in [45.0_f64, 25.0] {
        let cos = degrees.to_radians().cos();
        let sum = near.iter().filter(|&&v| dot(v, normal) >= cos * norm(v)).fold([0.0; 3], |s, &v| add(s, v));
        // 附近沒有其他三角形時保留原本的法向
        normal = unit(sum).unwrap_or(normal);
    }
    normal
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh::{add_noise, cylinder};

    const IDENTITY: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

    /// 邊長 40、每格 1 mm 的水平板。
    fn plate() -> WeldedMesh {
        let positions = (0..41 * 41).flat_map(|i| [(i % 41) as f32, (i / 41) as f32, 0.0]).collect();
        let indices = (0..40 * 40u32)
            .flat_map(|i| {
                let a = i / 40 * 41 + i % 40;
                [a, a + 1, a + 42, a, a + 42, a + 41]
            })
            .collect();
        WeldedMesh { positions, indices }
    }

    #[test]
    fn a_flat_face_gives_its_exact_plane_facing_the_viewer() {
        let mesh = cylinder(20.0, 40.0, 64);
        let top = pick_plane(&mesh, &IDENTITY, [3.0, 4.0, 100.0], [0.0, 0.0, -2.0]).expect("應點到頂面");
        assert!(norm(sub(top.normal, [0.0, 0.0, 1.0])) < 1e-6 && (top.point[2] - 40.0).abs() < 1e-5, "{top:?}");
        let bottom = pick_plane(&mesh, &IDENTITY, [3.0, 4.0, -100.0], [0.0, 0.0, 1.0]).expect("應點到底面");
        assert!(norm(sub(bottom.normal, [0.0, 0.0, -1.0])) < 1e-6 && bottom.point[2].abs() < 1e-5, "{bottom:?}");
    }

    #[test]
    fn the_world_matrix_is_applied() {
        // 繞 X 軸轉 90°（Z 變成 -Y），再往 X 移 100
        let m = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 100.0, 0.0, 0.0, 1.0];
        let hit = pick_plane(&cylinder(20.0, 40.0, 64), &m, [103.0, -200.0, 4.0], [0.0, 1.0, 0.0]).expect("應點到");
        assert!(norm(sub(hit.normal, [0.0, -1.0, 0.0])) < 1e-6 && (hit.point[1] + 40.0).abs() < 1e-5, "{hit:?}");
    }

    #[test]
    fn scan_noise_is_averaged_out() {
        for seed in 0..5 {
            let mut mesh = plate();
            add_noise(&mut mesh, 0.05, seed);
            let hit = pick_plane(&mesh, &IDENTITY, [20.3, 20.4, 50.0], [0.0, 0.0, -1.0]).expect("應點到");
            // 單一三角形約偏 5°，平均後應小得多
            let tilt = hit.normal[2].min(1.0).acos().to_degrees();
            assert!(tilt < 1.5, "種子 {seed} 偏 {tilt}°");
        }
    }

    #[test]
    fn a_miss_or_an_empty_mesh_gives_nothing() {
        let mesh = cylinder(20.0, 40.0, 64);
        assert_eq!(pick_plane(&mesh, &IDENTITY, [30.0, 0.0, 100.0], [0.0, 0.0, -1.0]), None);
        assert_eq!(pick_plane(&mesh, &IDENTITY, [0.5, 0.2, 100.0], [0.0, 0.0, 1.0]), None, "在背後的不算");
        let empty = WeldedMesh { positions: vec![], indices: vec![] };
        assert_eq!(pick_plane(&empty, &IDENTITY, [0.0; 3], [0.0, 0.0, 1.0]), None);
    }
}
