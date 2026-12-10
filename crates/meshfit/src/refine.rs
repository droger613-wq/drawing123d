//! 曲面參數的 Levenberg–Marquardt 精修（P5R-14）。
//!
//! 代數擬合（Kåsa、法線散佈矩陣）很快，但最小化的不是點到曲面的距離，部分弧面時會有偏差。
//! 這裡以內點頂點的有號距離為殘差，從代數擬合的結果出發，把幾何誤差再壓低。
//! 參數只有 4 到 7 個，自己寫比引入 `levenberg-marquardt` 套件單純（該套件不支援專案使用的 nalgebra 版本）。
//!
//! 全部 `f64`、不用 `Instant`、執行緒與檔案 IO，可編成 WASM。

use crate::fit::TriSample;
use crate::primitive::{add, cross, dot, norm, scale, sub, Primitive, V3};

/// 最多迭代次數。
const MAX_ITER: usize = 50;
/// 殘差點數上限；超過就等距抽樣，讓每張曲面的成本有上限。
const MAX_POINTS: usize = 6000;
/// 中央差分步長相對於資料尺度的比例。
const STEP: f64 = 1e-7;
/// 殘差平方和相對下降量小於這個值就視為收斂。
const REL_TOL: f64 = 1e-12;
/// 最多 7 個參數（圓環）。
const MAX_PARAMS: usize = 7;

/// 一張曲面在 Rust 與 C++ 之間傳遞的固定長度：1 個種類編號加 10 個參數。
pub const PACKED_LEN: usize = 11;

/// 把曲面打包成 `PACKED_LEN` 個數：[種類, 參數…]，不足補 0。
/// 平面：原點、法線；圓柱：原點、軸向、半徑；圓錐：頂點、軸向、半頂角；
/// 球：球心、半徑；圓環：圓心、軸向、大半徑、小半徑。
pub fn pack_primitive(p: &Primitive) -> [f64; PACKED_LEN] {
    let mut out = [0.0; PACKED_LEN];
    out[0] = f64::from(p.kind_id());
    let mut put = |vals: &[f64]| out[1..1 + vals.len()].copy_from_slice(vals);
    match *p {
        Primitive::Plane { origin, normal } => put(&[origin[0], origin[1], origin[2], normal[0], normal[1], normal[2]]),
        Primitive::Cylinder { origin, axis, radius } => {
            put(&[origin[0], origin[1], origin[2], axis[0], axis[1], axis[2], radius])
        }
        Primitive::Cone { apex, axis, half_angle } => {
            put(&[apex[0], apex[1], apex[2], axis[0], axis[1], axis[2], half_angle])
        }
        Primitive::Sphere { center, radius } => put(&[center[0], center[1], center[2], radius]),
        Primitive::Torus { center, axis, major, minor } => {
            put(&[center[0], center[1], center[2], axis[0], axis[1], axis[2], major, minor])
        }
    }
    out
}

/// 沿軸分量 z 與到軸的距離 ρ。
fn rho_z(v: V3, axis: V3) -> (f64, f64) {
    let z = dot(v, axis);
    (z, norm(sub(v, scale(axis, z))))
}

/// 點到曲面的有號距離。平面不精修，這裡不處理。
fn signed_distance(p: &Primitive, x: V3) -> f64 {
    match *p {
        Primitive::Cylinder { origin, axis, radius } => rho_z(sub(x, origin), axis).1 - radius,
        Primitive::Cone { apex, axis, half_angle } => {
            let (z, rho) = rho_z(sub(x, apex), axis);
            rho * half_angle.cos() - z * half_angle.sin()
        }
        Primitive::Sphere { center, radius } => norm(sub(x, center)) - radius,
        Primitive::Torus { center, axis, major, minor } => {
            let (z, rho) = rho_z(sub(x, center), axis);
            ((rho - major) * (rho - major) + z * z).sqrt() - minor
        }
        Primitive::Plane { origin, normal } => dot(sub(x, origin), normal),
    }
}

/// 垂直單位向量 `axis` 的正交基。
fn perp_basis(axis: V3) -> (V3, V3) {
    let helper = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let c = cross(axis, helper);
    let n = norm(c);
    let u = if n > 1e-12 { scale(c, 1.0 / n) } else { [1.0, 0.0, 0.0] };
    (u, cross(axis, u))
}

fn unit(v: V3) -> Option<V3> {
    let n = norm(v);
    (n.is_finite() && n > 1e-12).then(|| scale(v, 1.0 / n))
}

/// 以起始曲面為基準的參數化：參數向量 q 全為 0 就是起始曲面。
/// 軸向用兩個小角度（在垂直起始軸的平面上偏移後再正規化），位置用偏移量，半徑與角度用差值。
struct Model {
    start: Primitive,
    u: V3,
    v: V3,
    count: usize,
}

impl Model {
    fn new(start: Primitive) -> Option<Self> {
        let (axis, count) = match start {
            Primitive::Cylinder { axis, .. } => (axis, 5),
            Primitive::Cone { axis, .. } => (axis, 6),
            Primitive::Sphere { .. } => ([0.0, 0.0, 1.0], 4),
            Primitive::Torus { axis, .. } => (axis, 7),
            Primitive::Plane { .. } => return None,
        };
        let (u, v) = perp_basis(axis);
        Some(Self { start, u, v, count })
    }

    /// 由參數向量建出曲面；不合法（半徑不為正、圓環自交、半頂角過小或過大）回傳 `None`。
    fn build(&self, q: &[f64]) -> Option<Primitive> {
        let tilt = |axis: V3, a: f64, b: f64| unit(add(axis, add(scale(self.u, a), scale(self.v, b))));
        let shift = |p: V3, i: usize| add(p, add(scale(self.u, q[i]), scale(self.v, q[i + 1])));
        let shift3 = |p: V3| add(p, [q[0], q[1], q[2]]);
        let built = match self.start {
            Primitive::Cylinder { origin, axis, radius } => {
                let r = radius + q[4];
                (r > 0.0).then(|| tilt(axis, q[2], q[3]).map(|a| Primitive::Cylinder { origin: shift(origin, 0), axis: a, radius: r }))?
            }
            Primitive::Cone { apex, axis, half_angle } => {
                let h = half_angle + q[5];
                (h > 1f64.to_radians() && h < 89f64.to_radians())
                    .then(|| tilt(axis, q[3], q[4]).map(|a| Primitive::Cone { apex: shift3(apex), axis: a, half_angle: h }))?
            }
            Primitive::Sphere { center, radius } => {
                let r = radius + q[3];
                (r > 0.0).then_some(Some(Primitive::Sphere { center: shift3(center), radius: r }))?
            }
            Primitive::Torus { center, axis, major, minor } => {
                let (big, small) = (major + q[5], minor + q[6]);
                (small > 0.0 && big > small)
                    .then(|| tilt(axis, q[3], q[4]).map(|a| Primitive::Torus { center: shift3(center), axis: a, major: big, minor: small }))?
            }
            Primitive::Plane { .. } => None,
        };
        built
    }
}

/// 殘差平方和；曲面不合法時回傳 `None`。
fn sse(p: &Primitive, pts: &[V3]) -> Option<f64> {
    let total: f64 = pts.iter().map(|&x| signed_distance(p, x).powi(2)).sum();
    total.is_finite().then_some(total)
}

/// 取殘差點：每個三角形的三個頂點，超過上限就等距抽樣。
fn residual_points(samples: &[TriSample]) -> Vec<V3> {
    let all: Vec<V3> = samples.iter().flat_map(|s| s.p).collect();
    if all.len() <= MAX_POINTS {
        return all;
    }
    let stride = all.len().div_ceil(MAX_POINTS);
    all.into_iter().step_by(stride).collect()
}

/// 對稱正定矩陣的 Cholesky 分解求解 `a·x = b`（只用前 `n` 階）。不是正定回傳 `None`。
fn solve_spd(a: &[[f64; MAX_PARAMS]; MAX_PARAMS], b: &[f64; MAX_PARAMS], n: usize) -> Option<[f64; MAX_PARAMS]> {
    let mut l = [[0.0; MAX_PARAMS]; MAX_PARAMS];
    for i in 0..n {
        for j in 0..=i {
            let mut s = a[i][j];
            for k in 0..j {
                s -= l[i][k] * l[j][k];
            }
            if i == j {
                if !(s > 0.0) {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    let mut y = [0.0; MAX_PARAMS];
    for i in 0..n {
        let mut s = b[i];
        for k in 0..i {
            s -= l[i][k] * y[k];
        }
        y[i] = s / l[i][i];
    }
    let mut x = [0.0; MAX_PARAMS];
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in i + 1..n {
            s -= l[k][i] * x[k];
        }
        x[i] = s / l[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// 用 Levenberg–Marquardt 精修曲面參數。結果的殘差平方和沒有比起始曲面小、
/// 或過程中任何一步失敗，就原樣回傳起始曲面，所以呼叫端不會得到比原來更差的結果。
pub(crate) fn refine(start: &Primitive, samples: &[TriSample]) -> Primitive {
    let Some(model) = Model::new(*start) else { return *start };
    let pts = residual_points(samples);
    if pts.len() < model.count * 2 {
        return *start;
    }
    let n = model.count;
    // 步長依資料尺度決定：頂點座標的最大絕對值（長度與角度共用，角度是弧度）
    let extent = pts.iter().flat_map(|p| p.iter()).fold(1e-9_f64, |m, v| m.max(v.abs()));
    let h = STEP * extent.max(1.0);

    let mut q = vec![0.0; n];
    let Some(mut cost) = sse(start, &pts) else { return *start };
    let cost0 = cost;
    let mut lambda = 1e-3;
    'outer: for _ in 0..MAX_ITER {
        let Some(current) = model.build(&q) else { break };
        // 雅可比（中央差分）；殘差只需要有號距離
        let mut jac = vec![[0.0; MAX_PARAMS]; pts.len()];
        for k in 0..n {
            let (mut hi, mut lo) = (q.clone(), q.clone());
            hi[k] += h;
            lo[k] -= h;
            let (Some(a), Some(b)) = (model.build(&hi), model.build(&lo)) else { break 'outer };
            for (i, &x) in pts.iter().enumerate() {
                jac[i][k] = (signed_distance(&a, x) - signed_distance(&b, x)) / (2.0 * h);
            }
        }
        let mut jtj = [[0.0; MAX_PARAMS]; MAX_PARAMS];
        let mut jtr = [0.0; MAX_PARAMS];
        for (i, &x) in pts.iter().enumerate() {
            let r = signed_distance(&current, x);
            for a in 0..n {
                jtr[a] += jac[i][a] * r;
                for b in 0..n {
                    jtj[a][b] += jac[i][a] * jac[i][b];
                }
            }
        }
        // 阻尼：失敗就加大，直到找到會讓殘差下降的步；加到上限仍找不到就停止
        loop {
            let mut damped = jtj;
            for a in 0..n {
                damped[a][a] += lambda * jtj[a][a].max(1e-12);
            }
            let rhs: [f64; MAX_PARAMS] = std::array::from_fn(|a| -jtr[a]);
            let trial = solve_spd(&damped, &rhs, n).and_then(|d| {
                let cand: Vec<f64> = (0..n).map(|k| q[k] + d[k]).collect();
                let prim = model.build(&cand)?;
                Some((cand, sse(&prim, &pts)?))
            });
            match trial {
                Some((cand, new_cost)) if new_cost < cost => {
                    let drop = (cost - new_cost) / cost.max(f64::MIN_POSITIVE);
                    q = cand;
                    cost = new_cost;
                    lambda = (lambda * 0.1).max(1e-12);
                    if drop < REL_TOL {
                        break 'outer;
                    }
                    break;
                }
                _ => {
                    lambda *= 10.0;
                    if lambda > 1e12 {
                        break 'outer;
                    }
                }
            }
        }
    }
    match model.build(&q) {
        Some(p) if cost < cost0 => p,
        _ => *start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{cylinder_refit, samples_from_mesh, sphere_refit};
    use crate::testmesh::{add_noise, cone, cylinder, sphere, torus};

    fn side(all: &[TriSample]) -> Vec<TriSample> {
        let limit = 80f64.to_radians().cos();
        all.iter().copied().filter(|s| s.n[2].abs() < limit).collect()
    }

    fn cyl_err(p: &Primitive, radius: f64) -> (f64, f64) {
        let Primitive::Cylinder { axis, radius: r, .. } = *p else { panic!("不是圓柱：{p:?}") };
        ((r - radius).abs(), 1.0 - dot(axis, [0.0, 0.0, 1.0]).abs())
    }

    #[test]
    fn refine_cylinder_noisy() {
        let mut m = cylinder(20.0, 40.0, 96);
        add_noise(&mut m, 0.05, 7);
        let s = side(&samples_from_mesh(&m.positions, &m.indices));
        let algebraic = cylinder_refit(&s).expect("代數擬合");
        let refined = refine(&algebraic, &s);
        let (r_alg, a_alg) = cyl_err(&algebraic, 20.0);
        let (r_ref, a_ref) = cyl_err(&refined, 20.0);
        println!("refine_cylinder_noisy：半徑誤差 代數 {r_alg:e} → 精修 {r_ref:e}；軸向誤差 {a_alg:e} → {a_ref:e}");
        assert!(r_ref < 0.01, "精修後半徑誤差 {r_ref}");
        // 整圈圓柱的代數擬合已接近幾何最佳，LM 保證的是殘差不上升，不保證離真值更近
        let pts = residual_points(&s);
        assert!(sse(&refined, &pts).unwrap() <= sse(&algebraic, &pts).unwrap() + 1e-12);
    }

    /// 只取方位角在 `span` 弧度內的側面三角形（部分弧面，Kåsa 擬合在這種情況偏差較大）。
    fn arc_only(all: &[TriSample], span: f64) -> Vec<TriSample> {
        side(all)
            .into_iter()
            .filter(|s| {
                let c = scale(add(add(s.p[0], s.p[1]), s.p[2]), 1.0 / 3.0);
                c[1].atan2(c[0]).abs() < span / 2.0
            })
            .collect()
    }

    #[test]
    fn refine_partial_arc_is_closer_on_average() {
        let (mut sum_alg, mut sum_ref, mut sse_ok) = (0.0, 0.0, true);
        let seeds = 12;
        for seed in 1..=seeds {
            let mut m = cylinder(20.0, 40.0, 96);
            add_noise(&mut m, 0.05, seed);
            let s = arc_only(&samples_from_mesh(&m.positions, &m.indices), 100f64.to_radians());
            let algebraic = cylinder_refit(&s).expect("代數擬合");
            let refined = refine(&algebraic, &s);
            sum_alg += cyl_err(&algebraic, 20.0).0;
            sum_ref += cyl_err(&refined, 20.0).0;
            let pts = residual_points(&s);
            sse_ok &= sse(&refined, &pts).unwrap() <= sse(&algebraic, &pts).unwrap() + 1e-12;
        }
        let (mean_alg, mean_ref) = (sum_alg / f64::from(seeds as u32), sum_ref / f64::from(seeds as u32));
        println!("refine_partial_arc_is_closer_on_average：100° 弧面 12 組雜訊，平均半徑誤差 代數 {mean_alg:e} → 精修 {mean_ref:e}");
        assert!(sse_ok, "精修的殘差平方和不可上升");
        assert!(mean_ref <= mean_alg, "部分弧面平均而言精修應較準：{mean_ref} > {mean_alg}");
    }

    #[test]
    fn refine_exact_is_stable() {
        // 精確 f64 圓柱：精修前後參數變化極小
        let n = 96usize;
        let at = |k: usize, z: f64| -> V3 {
            let th = std::f64::consts::TAU * k as f64 / n as f64;
            [20.0 * th.cos(), 20.0 * th.sin(), z]
        };
        let tri = |p: [V3; 3]| {
            let c = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let len = norm(c);
            TriSample { p, n: scale(c, 1.0 / len), area: 0.5 * len }
        };
        let s: Vec<TriSample> = (0..n)
            .flat_map(|k| {
                let k1 = (k + 1) % n;
                [tri([at(k, 0.0), at(k1, 0.0), at(k1, 40.0)]), tri([at(k, 0.0), at(k1, 40.0), at(k, 40.0)])]
            })
            .collect();
        let start = cylinder_refit(&s).expect("代數擬合");
        let refined = refine(&start, &s);
        let (Primitive::Cylinder { origin: o0, axis: a0, radius: r0 }, Primitive::Cylinder { origin: o1, axis: a1, radius: r1 }) =
            (start, refined)
        else {
            panic!("不是圓柱")
        };
        // 軸向的正負號可能不同，用平行度比較；原點只比垂直軸的分量
        let perp = |o: V3, a: V3| sub(o, scale(a, dot(o, a)));
        let d_origin = norm(sub(perp(o0, a0), perp(o1, a0)));
        println!("refine_exact_is_stable：半徑 {:e}，軸向 {:e}，原點 {d_origin:e}", (r1 - r0).abs(), 1.0 - dot(a0, a1).abs());
        assert!((r1 - r0).abs() < 1e-9 && 1.0 - dot(a0, a1).abs() < 1e-9 && d_origin < 1e-9);
    }

    #[test]
    fn refine_sphere_noisy() {
        let mut m = sphere(20.0, 24, 48);
        add_noise(&mut m, 0.05, 3);
        let s = samples_from_mesh(&m.positions, &m.indices);
        let pts: Vec<V3> = s.iter().flat_map(|t| t.p).collect();
        let algebraic = sphere_refit(&pts).expect("代數擬合");
        let refined = refine(&algebraic, &s);
        let err = |p: &Primitive| match *p {
            Primitive::Sphere { radius, .. } => (radius - 20.0).abs(),
            _ => panic!("不是球"),
        };
        println!("refine_sphere_noisy：半徑誤差 {:e} → {:e}", err(&algebraic), err(&refined));
        assert!(err(&refined) < 0.01 && err(&refined) <= err(&algebraic) + 1e-12);
    }

    #[test]
    fn refine_never_worsens_cone_and_torus() {
        // 圓錐與圓環沒有現成的代數擬合結果可比，改驗證「殘差平方和不上升」與參數仍合法
        let cs = samples_from_mesh(&cone(20.0, 5.0, 40.0, 64).positions, &cone(20.0, 5.0, 40.0, 64).indices);
        let cs: Vec<TriSample> = cs.into_iter().filter(|s| s.n[2].abs() < 0.9).collect();
        let c0 = crate::fit::cone_refit(&cs).expect("圓錐");
        let c1 = refine(&c0, &cs);
        let pts = residual_points(&cs);
        assert!(sse(&c1, &pts).unwrap() <= sse(&c0, &pts).unwrap() + 1e-12);
        assert!(matches!(c1, Primitive::Cone { .. }));

        let t = torus(30.0, 8.0, 24, 48);
        let ts = samples_from_mesh(&t.positions, &t.indices);
        let t0 = crate::fit::torus_from_samples(&ts).expect("圓環");
        let t1 = refine(&t0, &ts);
        let tp = residual_points(&ts);
        assert!(sse(&t1, &tp).unwrap() <= sse(&t0, &tp).unwrap() + 1e-12);
        assert!(matches!(t1, Primitive::Torus { .. }));
    }

    #[test]
    fn refine_pulls_a_wrong_start_toward_the_surface() {
        // 起始值故意偏：半徑 +0.5、軸向歪 1°、原點偏 0.3；精修應顯著收回
        let m = cylinder(20.0, 40.0, 96);
        let s = side(&samples_from_mesh(&m.positions, &m.indices));
        let tilt = 1f64.to_radians();
        let start = Primitive::Cylinder {
            origin: [0.3, -0.2, 0.0],
            axis: [tilt.sin(), 0.0, tilt.cos()],
            radius: 20.5,
        };
        let refined = refine(&start, &s);
        let (r_err, a_err) = cyl_err(&refined, 20.0);
        println!("refine_pulls_a_wrong_start_toward_the_surface：半徑誤差 {r_err:e}，軸向誤差 {a_err:e}");
        assert!(r_err < 1e-4, "半徑誤差 {r_err}");
        assert!(a_err < 1e-9, "軸向誤差 {a_err}");
    }

    #[test]
    fn plane_and_tiny_inputs_are_left_alone() {
        let plane = Primitive::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
        assert_eq!(refine(&plane, &[]), plane);
        let cyl = Primitive::Cylinder { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], radius: 5.0 };
        assert_eq!(refine(&cyl, &[]), cyl);
    }

    #[test]
    fn pack_layout() {
        let p = pack_primitive(&Primitive::Cylinder { origin: [1.0, 2.0, 3.0], axis: [0.0, 0.0, 1.0], radius: 4.0 });
        assert_eq!(p, [1.0, 1.0, 2.0, 3.0, 0.0, 0.0, 1.0, 4.0, 0.0, 0.0, 0.0]);
        let t = pack_primitive(&Primitive::Torus { center: [1.0; 3], axis: [0.0, 0.0, 1.0], major: 30.0, minor: 8.0 });
        assert_eq!(t[0], 4.0);
        assert_eq!((t[7], t[8]), (30.0, 8.0));
    }
}
