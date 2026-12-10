//! 解析曲面的擬合。分兩種：
//! - 最小樣本假設（兩個三角形）：分區時的候選曲面，之後會用內點重新擬合；
//! - 重新擬合（全部內點）：分區完成後得到最終參數。
//!
//! 全部 `f64`。回傳 `None` 表示點太少、矩陣接近奇異，或結果不是有限值。

use crate::linalg::{solve3, solve4, sym_eigen3, sym_eigen6_min};
use std::collections::HashMap;
use crate::primitive::{add, cross, dot, norm, scale, sub, Primitive, V3};

/// 一個三角形的樣本：三個頂點、單位法線與面積。
#[derive(Clone, Copy, Debug)]
pub struct TriSample {
    pub p: [V3; 3],
    pub n: V3,
    pub area: f64,
}

impl TriSample {
    fn centroid(&self) -> V3 {
        scale(add(add(self.p[0], self.p[1]), self.p[2]), 1.0 / 3.0)
    }
}

fn unit(v: V3) -> Option<V3> {
    let n = norm(v);
    if n.is_finite() && n > 1e-12 { Some(scale(v, 1.0 / n)) } else { None }
}

fn finite3(v: V3) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// 結果的參數都要是有限值（半徑也要為正），否則丟掉。
fn checked(p: Primitive) -> Option<Primitive> {
    let ok = match p {
        Primitive::Plane { origin, normal } => finite3(origin) && finite3(normal),
        Primitive::Cylinder { origin, axis, radius } => finite3(origin) && finite3(axis) && radius.is_finite() && radius > 0.0,
        Primitive::Cone { apex, axis, half_angle } => finite3(apex) && finite3(axis) && half_angle.is_finite(),
        Primitive::Sphere { center, radius } => finite3(center) && radius.is_finite() && radius > 0.0,
        Primitive::Torus { center, axis, major, minor } => {
            finite3(center) && finite3(axis) && major.is_finite() && minor.is_finite()
        }
    };
    ok.then_some(p)
}

/// 把 `v` 投影到垂直 `axis` 的平面上（`axis` 為單位向量）。
fn project_out(v: V3, axis: V3) -> V3 {
    sub(v, scale(axis, dot(v, axis)))
}

/// 垂直單位向量 `axis` 的正交基 (u, v)。取和 axis 最不平行的座標軸做外積，結果必定不為零。
fn basis(axis: V3) -> (V3, V3) {
    let mut best = 0;
    for i in 1..3 {
        if axis[i].abs() < axis[best].abs() {
            best = i;
        }
    }
    let mut e = [0.0; 3];
    e[best] = 1.0;
    let u = unit(cross(axis, e)).unwrap_or([1.0, 0.0, 0.0]);
    let v = cross(axis, u);
    (u, v)
}

/// 各頂點到軸線（過 `q`、方向 `axis`）的平均距離。
fn mean_axis_distance(verts: &[V3], q: V3, axis: V3) -> f64 {
    let total: f64 = verts.iter().map(|&v| norm(project_out(sub(v, q), axis))).sum();
    total / verts.len() as f64
}

/// 各頂點到球心的平均距離。
fn mean_center_distance(verts: &[V3], c: V3) -> f64 {
    let total: f64 = verts.iter().map(|&v| norm(sub(v, c))).sum();
    total / verts.len() as f64
}

/// 平面：點的重心與共變異數矩陣的最小特徵向量。少於 3 點回 `None`。
pub(crate) fn plane_refit(points: &[V3]) -> Option<Primitive> {
    if points.len() < 3 {
        return None;
    }
    let c = scale(points.iter().fold([0.0; 3], |s, &p| add(s, p)), 1.0 / points.len() as f64);
    let mut m = [[0.0; 3]; 3];
    for &p in points {
        let d = sub(p, c);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += d[i] * d[j];
            }
        }
    }
    let (_, vectors) = sym_eigen3(m);
    checked(Primitive::Plane { origin: c, normal: unit(vectors[0])? })
}

/// 圓柱，兩個三角形：兩條法線的外積為軸向，兩條法線線在垂直軸平面上的交點為軸上一點。
pub(crate) fn cylinder_from_two(a: &TriSample, b: &TriSample) -> Option<Primitive> {
    let axis_raw = cross(a.n, b.n);
    let len = norm(axis_raw);
    // 兩法線幾乎平行，軸向不可靠
    if len < 1e-3 {
        return None;
    }
    let axis = scale(axis_raw, 1.0 / len);
    let c1 = project_out(a.centroid(), axis);
    let c2 = project_out(b.centroid(), axis);
    let n1 = unit(project_out(a.n, axis))?;
    let n2 = unit(project_out(b.n, axis))?;
    // c1 + s·n1 = c2 + t·n2；兩邊和 n2 做外積後取沿軸分量，得 s
    let denom = dot(cross(n1, n2), axis);
    if denom.abs() < 1e-12 {
        return None;
    }
    let s = dot(cross(sub(c2, c1), n2), axis) / denom;
    let q = add(c1, scale(n1, s));
    let verts: Vec<V3> = a.p.iter().chain(b.p.iter()).copied().collect();
    let radius = mean_axis_distance(&verts, q, axis);
    checked(Primitive::Cylinder { origin: q, axis, radius })
}

/// 圓柱，重新擬合：法線散佈矩陣 Σ area·nnᵀ 的最小特徵向量為軸向，頂點投影到垂直軸平面後做 Kåsa 圓擬合。
pub(crate) fn cylinder_refit(samples: &[TriSample]) -> Option<Primitive> {
    if samples.len() < 3 {
        return None;
    }
    let mut m = [[0.0; 3]; 3];
    for s in samples {
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += s.area * s.n[i] * s.n[j];
            }
        }
    }
    let (_, vectors) = sym_eigen3(m);
    let axis = unit(vectors[0])?;
    let (u, v) = basis(axis);
    let pts: Vec<[f64; 2]> = samples.iter().flat_map(|s| s.p).map(|p| [dot(p, u), dot(p, v)]).collect();
    let (c2, radius) = circle_fit_2d(&pts)?;
    let origin = add(scale(u, c2[0]), scale(v, c2[1]));
    checked(Primitive::Cylinder { origin, axis, radius })
}

/// 球，兩個三角形：兩條法線線（c + t·n）的最近點對中點為球心。
pub(crate) fn sphere_from_two(a: &TriSample, b: &TriSample) -> Option<Primitive> {
    let (ca, cb) = (a.centroid(), b.centroid());
    // 單位法線：|n_a|² = |n_b|² = 1，最近點公式的分母為 1 − (n_a·n_b)²
    let cos = dot(a.n, b.n);
    let denom = 1.0 - cos * cos;
    if denom < 1e-9 {
        return None;
    }
    let w0 = sub(ca, cb);
    let d = dot(a.n, w0);
    let e = dot(b.n, w0);
    let t = (cos * e - d) / denom;
    let s = (e - cos * d) / denom;
    let p = add(ca, scale(a.n, t));
    let q = add(cb, scale(b.n, s));
    let center = scale(add(p, q), 0.5);
    let verts: Vec<V3> = a.p.iter().chain(b.p.iter()).copied().collect();
    let radius = mean_center_distance(&verts, center);
    checked(Primitive::Sphere { center, radius })
}

/// 球，重新擬合（Kåsa）：x²+y²+z² = 2ax+2by+2cz+d，解正規方程後 R = √(d + a² + b² + c²)。
pub(crate) fn sphere_refit(points: &[V3]) -> Option<Primitive> {
    if points.len() < 4 {
        return None;
    }
    let mut m = [[0.0; 4]; 4];
    let mut rhs = [0.0; 4];
    for &[x, y, z] in points {
        let row = [2.0 * x, 2.0 * y, 2.0 * z, 1.0];
        let b = x * x + y * y + z * z;
        for i in 0..4 {
            rhs[i] += row[i] * b;
            for j in 0..4 {
                m[i][j] += row[i] * row[j];
            }
        }
    }
    let [a, b, c, d] = solve4(m, rhs)?;
    let r2 = d + a * a + b * b + c * c;
    if !(r2 > 0.0) || !r2.is_finite() {
        return None;
    }
    checked(Primitive::Sphere { center: [a, b, c], radius: r2.sqrt() })
}

/// 2D 圓的 Kåsa 擬合：x²+y² = 2ax+2by+c，c = R² − a² − b²。回傳圓心與半徑。
pub(crate) fn circle_fit_2d(pts: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
    if pts.len() < 3 {
        return None;
    }
    let mut m = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for &[x, y] in pts {
        let row = [2.0 * x, 2.0 * y, 1.0];
        let b = x * x + y * y;
        for i in 0..3 {
            rhs[i] += row[i] * b;
            for j in 0..3 {
                m[i][j] += row[i] * row[j];
            }
        }
    }
    let [a, b, c] = solve3(m, rhs)?;
    let r2 = c + a * a + b * b;
    if !(r2 > 0.0) || !r2.is_finite() {
        return None;
    }
    Some(([a, b], r2.sqrt()))
}

/// 旋轉面的軸：軸上一點與單位方向。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Axis {
    pub point: V3,
    pub dir: V3,
}

/// 各頂點在軸座標系下的 (ρ, z)：ρ 是到軸的距離，z 是沿軸的座標。
fn profile_points(samples: &[TriSample], axis: &Axis) -> Vec<(f64, f64)> {
    samples
        .iter()
        .flat_map(|s| s.p)
        .map(|p| {
            let v = sub(p, axis.point);
            (norm(project_out(v, axis.dir)), dot(v, axis.dir))
        })
        .collect()
}

/// 旋轉面的法線線都和軸相交，據此從樣本求軸（`docs/p5r-plan.md` §5.3）。
/// 軸的 Plücker 座標 (a, m̄) 滿足 a·mᵢ + m̄·dᵢ = 0，把所有樣本疊成齊次最小平方問題。
/// 圓柱、球、平面的解不唯一，會讓第二小特徵值趨近零，這時回傳 `None`。
pub(crate) fn axis_from_normal_lines(samples: &[TriSample]) -> Option<Axis> {
    if samples.len() < 3 {
        return None;
    }
    // 先減去重心再算，數值較穩定；最後的軸點再加回重心
    let c = scale(samples.iter().fold([0.0; 3], |s, t| add(s, t.centroid())), 1.0 / samples.len() as f64);
    let mut ata = [[0.0; 6]; 6];
    for t in samples {
        let m = cross(sub(t.centroid(), c), t.n);
        let w = t.area.sqrt();
        let row = [m[0] * w, m[1] * w, m[2] * w, t.n[0] * w, t.n[1] * w, t.n[2] * w];
        for i in 0..6 {
            for j in 0..6 {
                ata[i][j] += row[i] * row[j];
            }
        }
    }
    let trace: f64 = (0..6).map(|i| ata[i][i]).sum();
    let (_, l2, x) = sym_eigen6_min(ata);
    if l2 < 1e-6 * trace {
        return None;
    }
    let a = [x[0], x[1], x[2]];
    let mbar = [x[3], x[4], x[5]];
    let an = norm(a);
    if !(an > 1e-9) {
        return None;
    }
    let dir = scale(a, 1.0 / an);
    let point = add(scale(cross(a, mbar), 1.0 / (an * an)), c);
    Some(Axis { point, dir })
}

/// 圓錐，三個三角形：三個切平面的交點為頂點；三個法線與軸的夾角相同。
pub(crate) fn cone_from_three(a: &TriSample, b: &TriSample, c: &TriSample) -> Option<Primitive> {
    let (ca, cb, cc) = (a.centroid(), b.centroid(), c.centroid());
    let apex = solve3([a.n, b.n, c.n], [dot(a.n, ca), dot(b.n, cb), dot(c.n, cc)])?;
    // 三個法線與軸的夾角相同，所以 n₁−n₂ 與 n₁−n₃ 都垂直於軸，它們的外積就是軸向
    let ax = cross(sub(a.n, b.n), sub(a.n, c.n));
    let len = norm(ax);
    if !(len > 1e-9) {
        return None;
    }
    let mut axis = scale(ax, 1.0 / len);
    let mid = scale(add(add(ca, cb), cc), 1.0 / 3.0);
    if dot(sub(mid, apex), axis) < 0.0 {
        axis = scale(axis, -1.0);
    }
    let sin_a = (dot(a.n, axis).abs() + dot(b.n, axis).abs() + dot(c.n, axis).abs()) / 3.0;
    // 半頂角不在 (2°, 88°) 之間視為退化（幾乎是圓柱或平面）
    if !(sin_a > 2f64.to_radians().sin() && sin_a < 88f64.to_radians().sin()) {
        return None;
    }
    checked(Primitive::Cone { apex, axis, half_angle: sin_a.asin() })
}

/// 圓錐，重新擬合：軸由法線線求得，剖面 (ρ, z) 做直線最小平方 ρ = k·z + b。
pub(crate) fn cone_refit(samples: &[TriSample]) -> Option<Primitive> {
    let axis = axis_from_normal_lines(samples)?;
    let pts = profile_points(samples, &axis);
    let n = pts.len() as f64;
    let (mut sz, mut sr, mut szz, mut szr) = (0.0, 0.0, 0.0, 0.0);
    for &(r, z) in &pts {
        sz += z;
        sr += r;
        szz += z * z;
        szr += z * r;
    }
    let den = n * szz - sz * sz;
    if !(den.abs() > 1e-12) {
        return None;
    }
    let mut k = (n * szr - sz * sr) / den;
    let b = (sr - k * sz) / n;
    // k 趨近零代表剖面是平行線，也就是圓柱
    if k.abs() < 1e-6 {
        return None;
    }
    let mut dir = axis.dir;
    let mut z0 = -b / k;
    // 讓 ρ 隨 z 增加（k > 0）：反向時 z 也要跟著反號
    if k < 0.0 {
        dir = scale(dir, -1.0);
        k = -k;
        z0 = -z0;
    }
    let apex = add(axis.point, scale(dir, z0));
    checked(Primitive::Cone { apex, axis: dir, half_angle: k.atan() })
}

/// 圓環（假設與重新擬合共用）：軸由法線線求得，剖面 (ρ, z) 做 Kåsa 圓擬合。
pub(crate) fn torus_from_samples(samples: &[TriSample]) -> Option<Primitive> {
    let axis = axis_from_normal_lines(samples)?;
    let pts: Vec<[f64; 2]> = profile_points(samples, &axis).into_iter().map(|(r, z)| [r, z]).collect();
    let ([rc, zc], minor) = circle_fit_2d(&pts)?;
    // 大半徑不大於小半徑是自交的紡錘環，不是一般圓環
    if !(rc > minor && minor > 0.0) {
        return None;
    }
    let center = add(axis.point, scale(axis.dir, zc));
    checked(Primitive::Torus { center, axis: axis.dir, major: rc, minor })
}

/// 網格三角形轉樣本，法線改用「頂點平滑法線」。
///
/// 每個角落的法線，只平均沿共用邊相連、且與觸發面夾角在 35° 以內的面（面積加權）。
/// 逐邊判斷可以避免圓柱側面被上下緣的蓋面拉歪；35° 和計畫 §5.1 的分塊門檻相同。
/// 夾角要和觸發面比，不和相鄰面比，否則平滑會沿曲面一路傳播，整個球面都被平均。
/// 面法線會偏離曲面的徑向方向，平滑後的法線比較接近真實曲面法線。
pub(crate) fn samples_from_mesh(positions: &[f32], indices: &[u32]) -> Vec<TriSample> {
    const CREASE_COS: f64 = 0.819_152_044_288_991_8; // cos 35°
    let at = |i: u32| -> V3 {
        let k = i as usize * 3;
        [f64::from(positions[k]), f64::from(positions[k + 1]), f64::from(positions[k + 2])]
    };
    // 跳過面積為零的退化三角形
    let mut tris: Vec<([u32; 3], [V3; 3], V3, f64)> = Vec::new();
    for t in indices.chunks_exact(3) {
        let p = [at(t[0]), at(t[1]), at(t[2])];
        let c = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let len = norm(c);
        if len > 0.0 {
            tris.push(([t[0], t[1], t[2]], p, scale(c, 1.0 / len), 0.5 * len));
        }
    }
    // 每條無向邊 → 共用它的三角形
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t.0[k], t.0[(k + 1) % 3]);
            edge_faces.entry((a.min(b), a.max(b))).or_default().push(ti);
        }
    }
    let mut visited = vec![0u32; tris.len()];
    let mut stamp = 0u32;
    let mut stack: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(tris.len());
    for ti in 0..tris.len() {
        let t = tris[ti];
        let mut sum = [0.0; 3];
        for &v in &t.0 {
            // 角落 (ti, v)：從 ti 出發，沿含 v 的共用邊繞過去，只跨過夾角在門檻內的面
            stamp += 1;
            stack.clear();
            stack.push(ti);
            visited[ti] = stamp;
            let mut acc = [0.0; 3];
            while let Some(f) = stack.pop() {
                let tf = tris[f];
                acc = add(acc, scale(tf.2, tf.3));
                for k in 0..3 {
                    let (a, b) = (tf.0[k], tf.0[(k + 1) % 3]);
                    if a != v && b != v {
                        continue;
                    }
                    for &g in &edge_faces[&(a.min(b), a.max(b))] {
                        if g != f && visited[g] != stamp && dot(t.2, tris[g].2) >= CREASE_COS {
                            visited[g] = stamp;
                            stack.push(g);
                        }
                    }
                }
            }
            sum = add(sum, unit(acc).unwrap_or(t.2));
        }
        out.push(TriSample { p: t.1, n: unit(sum).unwrap_or(t.2), area: t.3 });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testmesh::{add_noise, cone, cylinder, sphere, torus};
    use std::f64::consts::TAU;
    use geom::WeldedMesh;

    /// 把網格轉成樣本（頂點平滑法線）。
    fn samples(m: &WeldedMesh) -> Vec<TriSample> {
        samples_from_mesh(&m.positions, &m.indices)
    }

    /// 法線和 Z 軸夾角大於 80° 的三角形（圓柱側面）。
    fn side(all: &[TriSample]) -> Vec<TriSample> {
        let limit = 80f64.to_radians().cos();
        all.iter().copied().filter(|s| s.n[2].abs() < limit).collect()
    }

    fn all_vertices(m: &WeldedMesh) -> Vec<V3> {
        m.positions.chunks_exact(3).map(|c| [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]).collect()
    }

    fn tri_sample(p: [V3; 3]) -> TriSample {
        let c = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let len = norm(c);
        TriSample { p, n: scale(c, 1.0 / len), area: 0.5 * len }
    }

    /// 半徑 r、高 h 的圓柱側面，全部用 f64 算頂點。`WeldedMesh` 存 f32，頂點會偏離曲面約 1e-6，
    /// 所以 `_exact` 測試不經過它，只測擬合本身的精度。
    fn side_samples_f64(r: f64, h: f64, n: usize) -> Vec<TriSample> {
        let at = |k: usize, z: f64| -> V3 {
            let th = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            [r * th.cos(), r * th.sin(), z]
        };
        (0..n)
            .flat_map(|k| {
                let k1 = (k + 1) % n;
                let (p0, p1, p2, p3) = (at(k, 0.0), at(k1, 0.0), at(k1, h), at(k, h));
                [tri_sample([p0, p1, p2]), tri_sample([p0, p2, p3])]
            })
            .collect()
    }

    /// 半徑 r 的球面上的點（f64），依緯線與經線取樣。
    fn sphere_points_f64(r: f64, rings: usize, n: usize) -> Vec<V3> {
        let mut pts = Vec::new();
        for i in 0..=rings {
            let phi = std::f64::consts::PI * i as f64 / rings as f64;
            for j in 0..n {
                let th = 2.0 * std::f64::consts::PI * j as f64 / n as f64;
                pts.push([r * phi.sin() * th.cos(), r * phi.sin() * th.sin(), -r * phi.cos()]);
            }
        }
        pts
    }

    #[test]
    fn plane_refit_on_tilted_points() {
        let pts: Vec<V3> = (0..20)
            .map(|i| {
                let u = i as f64 * 0.37;
                let v = ((i * i) % 7) as f64 * 0.5;
                [u, v, 0.3 * u - 0.2 * v + 1.0]
            })
            .collect();
        let want = unit([-0.3, 0.2, 1.0]).unwrap();
        let Some(Primitive::Plane { normal, .. }) = plane_refit(&pts) else { panic!("沒有平面結果") };
        let err = 1.0 - dot(normal, want).abs();
        assert!(err < 1e-12, "法線誤差 {err}");
    }

    #[test]
    fn cylinder_from_two_on_96_segments() {
        let all = samples(&cylinder(20.0, 40.0, 96));
        let s = side(&all);
        let (a, b) = (s[0], s[s.len() / 3]);
        let Some(Primitive::Cylinder { axis, radius, .. }) = cylinder_from_two(&a, &b) else { panic!("沒有圓柱結果") };
        assert!((radius - 20.0).abs() < 0.1, "半徑 {radius}");
        let axis_err = 1.0 - dot(axis, [0.0, 0.0, 1.0]).abs();
        assert!(axis_err < 1e-6, "軸向誤差 {axis_err}");
    }

    #[test]
    fn cylinder_refit_exact() {
        // 經過 f32 網格：頂點偏離理想圓柱約 1e-6 mm，門檻放寬為 1e-6 mm（1 nm）
        let s = side(&samples(&cylinder(20.0, 40.0, 96)));
        let Some(Primitive::Cylinder { axis, radius, .. }) = cylinder_refit(&s) else { panic!("沒有圓柱結果") };
        let r_err = (radius - 20.0).abs();
        let axis_err = 1.0 - dot(axis, [0.0, 0.0, 1.0]).abs();
        println!("cylinder_refit_exact（f32 網格）：半徑誤差 {r_err:e}，軸向誤差 {axis_err:e}");
        assert!(r_err < 1e-6, "半徑誤差 {r_err}");
        assert!(axis_err < 1e-6, "軸向誤差 {axis_err}");
    }

    #[test]
    fn cylinder_refit_exact_f64() {
        // f64 解析點：沒有儲存精度的誤差，門檻 1e-9 只測擬合本身
        let s = side_samples_f64(20.0, 40.0, 96);
        let Some(Primitive::Cylinder { axis, radius, .. }) = cylinder_refit(&s) else { panic!("沒有圓柱結果") };
        let r_err = (radius - 20.0).abs();
        let axis_err = 1.0 - dot(axis, [0.0, 0.0, 1.0]).abs();
        println!("cylinder_refit_exact_f64：半徑誤差 {r_err:e}，軸向誤差 {axis_err:e}");
        assert!(r_err < 1e-9, "半徑誤差 {r_err}");
        assert!(axis_err < 1e-9, "軸向誤差 {axis_err}");
    }

    #[test]
    fn cylinder_refit_noisy() {
        let mut m = cylinder(20.0, 40.0, 96);
        add_noise(&mut m, 0.15, 1);
        let s = side(&samples(&m));
        let Some(Primitive::Cylinder { radius, .. }) = cylinder_refit(&s) else { panic!("沒有圓柱結果") };
        assert!((radius - 20.0).abs() < 0.2, "半徑 {radius}");
    }

    #[test]
    fn sphere_refit_exact() {
        // 經過 f32 網格，門檻 1e-6 mm（同圓柱）
        let pts = all_vertices(&sphere(20.0, 24, 48));
        let Some(Primitive::Sphere { radius, .. }) = sphere_refit(&pts) else { panic!("沒有球結果") };
        let r_err = (radius - 20.0).abs();
        println!("sphere_refit_exact（f32 網格）：半徑誤差 {r_err:e}");
        assert!(r_err < 1e-6, "半徑誤差 {r_err}");
    }

    #[test]
    fn sphere_refit_exact_f64() {
        let pts = sphere_points_f64(20.0, 24, 48);
        let Some(Primitive::Sphere { radius, .. }) = sphere_refit(&pts) else { panic!("沒有球結果") };
        let r_err = (radius - 20.0).abs();
        println!("sphere_refit_exact_f64：半徑誤差 {r_err:e}");
        assert!(r_err < 1e-9, "半徑誤差 {r_err}");
    }

    #[test]
    fn sphere_from_two_center() {
        let all = samples(&sphere(20.0, 24, 48));
        // 取法線分別指向 +x 與 +y 的三角形（兩法線正交）
        let a = *all.iter().max_by(|p, q| p.centroid()[0].total_cmp(&q.centroid()[0])).unwrap();
        let b = *all.iter().max_by(|p, q| p.centroid()[1].total_cmp(&q.centroid()[1])).unwrap();
        let Some(Primitive::Sphere { center, .. }) = sphere_from_two(&a, &b) else { panic!("沒有球結果") };
        println!("sphere_from_two_center（頂點平滑法線）：球心誤差 {:e} mm", norm(center));
        assert!(norm(center) < 0.5, "球心 {center:?}");
    }

    #[test]
    fn smoothing_keeps_sharp_edges() {
        // 兩個三角形共用一條邊，夾角 90°（稜線）：各自的樣本法線應保留自己的面法線
        let pos = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let s = samples_from_mesh(&pos, &[0, 1, 2, 0, 2, 3]);
        assert_eq!(s.len(), 2);
        assert!(dot(s[0].n, [0.0, 0.0, 1.0]) > 1.0 - 1e-12, "{:?}", s[0].n);
        assert!(dot(s[1].n, [1.0, 0.0, 0.0]) > 1.0 - 1e-12, "{:?}", s[1].n);
    }

    /// 錐面側面：去掉上下蓋（蓋面的法線與軸平行，|n·z| 接近 1）。
    fn cone_side(all: &[TriSample]) -> Vec<TriSample> {
        all.iter().copied().filter(|s| s.n[2].abs() < 0.9).collect()
    }

    /// 兩個方位角之間的最短距離（弧度）。
    fn angle_gap(a: f64, b: f64) -> f64 {
        let x = (a - b).rem_euclid(TAU);
        x.min(TAU - x)
    }

    /// 測試用的剛體旋轉：先繞 x 軸轉 30°，再繞 y 軸轉 20°。
    fn rigid(v: V3) -> V3 {
        let (s1, c1) = 30f64.to_radians().sin_cos();
        let (s2, c2) = 20f64.to_radians().sin_cos();
        let y = [v[0], v[1] * c1 - v[2] * s1, v[1] * s1 + v[2] * c1];
        [y[0] * c2 + y[2] * s2, y[1], -y[0] * s2 + y[2] * c2]
    }

    #[test]
    fn axis_from_cone_samples() {
        let s = cone_side(&samples(&cone(20.0, 5.0, 40.0, 64)));
        let axis = axis_from_normal_lines(&s).expect("圓錐應求得軸");
        let err = 1.0 - dot(axis.dir, [0.0, 0.0, 1.0]).abs();
        let off = norm([axis.point[0], axis.point[1], 0.0]);
        println!("axis_from_cone_samples：軸向誤差 {err:e}，軸點到 Z 軸 {off:e}");
        assert!(err < 1e-6, "軸向誤差 {err}");
        assert!(off < 1e-6, "軸點到 Z 軸距離 {off}");
    }

    #[test]
    fn axis_rejects_cylinder() {
        let s = side(&samples(&cylinder(20.0, 40.0, 96)));
        assert!(axis_from_normal_lines(&s).is_none());
    }

    #[test]
    fn cone_refit_exact() {
        let s = cone_side(&samples(&cone(20.0, 5.0, 40.0, 64)));
        let Some(Primitive::Cone { apex, half_angle, .. }) = cone_refit(&s) else { panic!("沒有圓錐結果") };
        // 半徑 20 → 5、高 40：母線的半頂角 atan(15/40)，頂點在 z = 20·40/15 = 800/15
        let ang_err = (half_angle - (15.0f64 / 40.0).atan()).abs();
        let apex_err = norm(sub(apex, [0.0, 0.0, 800.0 / 15.0]));
        println!("cone_refit_exact：半頂角誤差 {ang_err:e}，頂點誤差 {apex_err:e}");
        assert!(ang_err < 1e-6, "半頂角誤差 {ang_err}");
        assert!(apex_err < 1e-4, "頂點誤差 {apex_err}");
    }

    #[test]
    fn cone_from_three_angle() {
        let s = cone_side(&samples(&cone(20.0, 5.0, 40.0, 64)));
        let ang = |t: &TriSample| t.centroid()[1].atan2(t.centroid()[0]);
        // 三個三角形取方位角 0°、120°、240°，彼此相距超過 1/4 圈
        let pick = |target: f64| -> TriSample {
            *s.iter()
                .min_by(|p, q| angle_gap(ang(p), target).total_cmp(&angle_gap(ang(q), target)))
                .expect("有側面三角形")
        };
        let (a, b, c) = (pick(0.0), pick(TAU / 3.0), pick(2.0 * TAU / 3.0));
        let Some(Primitive::Cone { half_angle, .. }) = cone_from_three(&a, &b, &c) else { panic!("沒有圓錐結果") };
        let err_deg = (half_angle - (15.0f64 / 40.0).atan()).abs().to_degrees();
        println!("cone_from_three_angle：半頂角誤差 {err_deg:e}°");
        assert!(err_deg < 0.5, "半頂角誤差 {err_deg}°");
    }

    #[test]
    fn torus_exact() {
        let s = samples(&torus(30.0, 8.0, 24, 48));
        let Some(Primitive::Torus { axis, major, minor, .. }) = torus_from_samples(&s) else { panic!("沒有圓環結果") };
        let (r_err, m_err) = ((major - 30.0).abs(), (minor - 8.0).abs());
        let axis_err = 1.0 - dot(axis, [0.0, 0.0, 1.0]).abs();
        println!("torus_exact：R 誤差 {r_err:e}，r 誤差 {m_err:e}，軸向誤差 {axis_err:e}");
        assert!(r_err < 1e-6, "R 誤差 {r_err}");
        assert!(m_err < 1e-6, "r 誤差 {m_err}");
        assert!(axis_err < 1e-6, "軸向誤差 {axis_err}");
    }

    #[test]
    fn torus_noisy() {
        let mut m = torus(30.0, 8.0, 24, 48);
        add_noise(&mut m, 0.1, 2);
        let Some(Primitive::Torus { major, minor, .. }) = torus_from_samples(&samples(&m)) else { panic!("沒有圓環結果") };
        assert!((major - 30.0).abs() < 0.2, "R {major}");
        assert!((minor - 8.0).abs() < 0.2, "r {minor}");
    }

    #[test]
    fn torus_on_shifted_and_tilted() {
        // 在樣本層級做剛體變換（f64），結果的中心與軸向應跟著變換
        let t = [5.0, -3.0, 7.0];
        let moved: Vec<TriSample> = samples(&torus(30.0, 8.0, 24, 48))
            .iter()
            .map(|q| TriSample { p: q.p.map(|p| add(rigid(p), t)), n: rigid(q.n), area: q.area })
            .collect();
        let Some(Primitive::Torus { center, axis, major, minor }) = torus_from_samples(&moved) else { panic!("沒有圓環結果") };
        let center_err = norm(sub(center, add(rigid([0.0; 3]), t)));
        let axis_err = 1.0 - dot(axis, rigid([0.0, 0.0, 1.0])).abs();
        let (r_err, m_err) = ((major - 30.0).abs(), (minor - 8.0).abs());
        println!("torus_on_shifted_and_tilted：中心誤差 {center_err:e}，軸向誤差 {axis_err:e}，R {r_err:e}，r {m_err:e}");
        assert!(center_err < 1e-6, "中心誤差 {center_err}");
        assert!(axis_err < 1e-6, "軸向誤差 {axis_err}");
        assert!(r_err < 1e-6 && m_err < 1e-6, "半徑誤差 {r_err} {m_err}");
    }

    #[test]
    fn parallel_normals_give_none() {
        let a = samples(&cylinder(20.0, 40.0, 96))[0];
        let b = TriSample { p: a.p.map(|p| add(p, [0.0, 0.0, 5.0])), ..a };
        assert!(cylinder_from_two(&a, &b).is_none());
        assert!(sphere_from_two(&a, &b).is_none());
    }
}
