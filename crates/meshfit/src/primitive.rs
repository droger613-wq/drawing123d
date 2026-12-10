//! 解析曲面的定義、點到曲面的距離與投影點法線。分區與擬合都以這裡的幾何為準。

/// 三維向量（f64）。
pub type V3 = [f64; 3];

/// 解析曲面。軸向一律為單位向量。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Primitive {
    Plane { origin: V3, normal: V3 },
    Cylinder { origin: V3, axis: V3, radius: f64 },
    /// `axis` 從頂點指向圓錐開口；`half_angle` 是弧度
    Cone { apex: V3, axis: V3, half_angle: f64 },
    Sphere { center: V3, radius: f64 },
    Torus { center: V3, axis: V3, major: f64, minor: f64 },
}

impl Primitive {
    /// 曲面種類編號：平面 0、圓柱 1、圓錐 2、球 3、圓環 4。
    /// 和舊 PCL 偵測元件的編號一致，方便比對。
    pub fn kind_id(&self) -> u32 {
        match self {
            Primitive::Plane { .. } => 0,
            Primitive::Cylinder { .. } => 1,
            Primitive::Cone { .. } => 2,
            Primitive::Sphere { .. } => 3,
            Primitive::Torus { .. } => 4,
        }
    }

    /// 點到曲面的無號距離。
    pub fn distance(&self, p: V3) -> f64 {
        match *self {
            Primitive::Plane { origin, normal } => dot(sub(p, origin), normal).abs(),
            Primitive::Cylinder { origin, axis, radius } => {
                let (_, _, rho) = split(sub(p, origin), axis);
                (rho - radius).abs()
            }
            Primitive::Cone { apex, axis, half_angle } => {
                // 圓錐母線在 (ρ, z) 平面上過頂點；點到母線的有號距離為 ρ·cos α − z·sin α
                let (z, _, rho) = split(sub(p, apex), axis);
                (rho * half_angle.cos() - z * half_angle.sin()).abs()
            }
            Primitive::Sphere { center, radius } => (norm(sub(p, center)) - radius).abs(),
            Primitive::Torus { center, axis, major, minor } => {
                // 到大圓（半徑 major）的距離，再減小半徑
                let (z, _, rho) = split(sub(p, center), axis);
                (((rho - major) * (rho - major) + z * z).sqrt() - minor).abs()
            }
        }
    }

    /// 曲面在 `p` 的投影點上的單位法線。方向朝外或朝內都可，使用端會取絕對值。
    /// 退化（點在軸上、在球心等）時回傳固定的垂直方向，不回傳 NaN。
    pub fn normal_at(&self, p: V3) -> V3 {
        match *self {
            Primitive::Plane { normal, .. } => normal,
            Primitive::Cylinder { origin, axis, .. } => {
                let (_, perp, rho) = split(sub(p, origin), axis);
                radial_or_any(perp, rho, axis)
            }
            Primitive::Cone { apex, axis, half_angle } => {
                let (_, perp, rho) = split(sub(p, apex), axis);
                let radial = radial_or_any(perp, rho, axis);
                add(scale(radial, half_angle.cos()), scale(axis, -half_angle.sin()))
            }
            Primitive::Sphere { center, .. } => normalize_or(sub(p, center), [0.0, 0.0, 1.0]),
            Primitive::Torus { center, axis, major, .. } => {
                // 投影點是大圓上離 p 最近的點；法線就是從它指向 p
                let (_, perp, rho) = split(sub(p, center), axis);
                let radial = radial_or_any(perp, rho, axis);
                let on_circle = add(center, scale(radial, major));
                normalize_or(sub(p, on_circle), axis)
            }
        }
    }
}

/// 把 `v` 拆成沿軸分量 z、垂直軸的分量與它的長度 ρ：回傳 (z, 垂直分量, ρ)。
fn split(v: V3, axis: V3) -> (f64, V3, f64) {
    let z = dot(v, axis);
    let perp = sub(v, scale(axis, z));
    (z, perp, norm(perp))
}

/// 垂直軸的徑向單位向量；ρ 接近 0（點在軸上）時改用固定的任一垂直方向。
fn radial_or_any(perp: V3, rho: f64, axis: V3) -> V3 {
    if rho > 1e-12 { scale(perp, 1.0 / rho) } else { any_perpendicular(axis) }
}

/// 與單位向量 `axis` 垂直的一個固定方向。
fn any_perpendicular(axis: V3) -> V3 {
    let helper = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    normalize_or(cross(axis, helper), [1.0, 0.0, 0.0])
}

fn normalize_or(v: V3, fallback: V3) -> V3 {
    let n = norm(v);
    if n > 1e-12 { scale(v, 1.0 / n) } else { fallback }
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(crate) fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    const TOL: f64 = 1e-12;

    fn assert_dist(s: Primitive, p: V3, expected: f64) {
        let d = s.distance(p);
        assert!((d - expected).abs() < TOL, "{s:?} 在 {p:?}：距離 {d}，預期 {expected}");
    }

    #[test]
    fn plane_distance() {
        let s = Primitive::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
        assert_dist(s, [3.0, 4.0, 0.0], 0.0);
        assert_dist(s, [1.0, 2.0, 1.0], 1.0);
        assert_dist(s, [-5.0, 2.0, -1.0], 1.0);
    }

    #[test]
    fn cylinder_distance() {
        let s = Primitive::Cylinder { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], radius: 20.0 };
        assert_dist(s, [20.0, 0.0, 5.0], 0.0);
        assert_dist(s, [0.0, 0.0, 100.0], 20.0);
        assert_dist(s, [21.0, 0.0, 0.0], 1.0);
    }

    #[test]
    fn cone_distance() {
        // 半頂角 45°：母線方向 (s, 0, s)，s = 1/√2
        let s = Primitive::Cone { apex: [0.0; 3], axis: [0.0, 0.0, 1.0], half_angle: std::f64::consts::FRAC_PI_4 };
        let f = FRAC_1_SQRT_2;
        assert_dist(s, [10.0 * f, 0.0, 10.0 * f], 0.0); // 母線上的點
        assert_dist(s, [11.0 * f, 0.0, 9.0 * f], 1.0); // 母線外側 1
        assert_dist(s, [9.0 * f, 0.0, 11.0 * f], 1.0); // 母線內側 1
    }

    #[test]
    fn sphere_distance() {
        let s = Primitive::Sphere { center: [0.0; 3], radius: 10.0 };
        assert_dist(s, [6.0, 8.0, 0.0], 0.0);
        assert_dist(s, [0.0, 0.0, 11.0], 1.0);
        assert_dist(s, [0.0, 0.0, 0.0], 10.0);
    }

    #[test]
    fn torus_distance() {
        let s = Primitive::Torus { center: [0.0; 3], axis: [0.0, 0.0, 1.0], major: 30.0, minor: 8.0 };
        assert_dist(s, [0.0, 38.0, 0.0], 0.0);
        assert_dist(s, [30.0, 0.0, -8.0], 0.0);
        assert_dist(s, [39.0, 0.0, 0.0], 1.0);
    }

    fn assert_parallel(n: V3, expected: V3) {
        let d = dot(n, expected).abs();
        assert!(d > 1.0 - 1e-12, "法線 {n:?} 與 {expected:?} 不平行（內積 {d}）");
    }

    #[test]
    fn normals_match_hand_calculation() {
        let cyl = Primitive::Cylinder { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], radius: 20.0 };
        assert_parallel(cyl.normal_at([3.0, 4.0, 5.0]), [0.6, 0.8, 0.0]);

        let sph = Primitive::Sphere { center: [1.0, 0.0, 0.0], radius: 2.0 };
        assert_parallel(sph.normal_at([1.0, 3.0, 0.0]), [0.0, 1.0, 0.0]);

        let tor = Primitive::Torus { center: [0.0; 3], axis: [0.0, 0.0, 1.0], major: 30.0, minor: 8.0 };
        assert_parallel(tor.normal_at([30.0, 0.0, 4.0]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn degenerate_normals_are_finite() {
        let cyl = Primitive::Cylinder { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], radius: 20.0 };
        let n = cyl.normal_at([0.0, 0.0, 5.0]);
        assert!(n.iter().all(|v| v.is_finite()) && (norm(n) - 1.0).abs() < 1e-12);
        let sph = Primitive::Sphere { center: [0.0; 3], radius: 2.0 };
        assert!(sph.normal_at([0.0; 3]).iter().all(|v| v.is_finite()));
    }
}
