//! 動畫用的小型 f64 矩陣／四元數工具（0.40.0）。
//!
//! `geom` 不引入 glam：矩陣一律是 4×4 欄優先（column-major）`[f64; 16]`，
//! 與 `AssemblyInstance::matrix`、glam `DMat4::to_cols_array` 相同排列；
//! 四元數是 `[x, y, z, w]`，與 `Transform::q` 相同。

use crate::{Quat, Transform, Vec3};

pub type M4 = [f64; 16];

pub const IDENTITY: M4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale3(a: Vec3, k: f64) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn len(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub fn dist(a: Vec3, b: Vec3) -> f64 {
    len(sub(a, b))
}

/// 單位化；長度近 0 時回 `None`。
pub fn normalize(a: Vec3) -> Option<Vec3> {
    let l = len(a);
    (l > 1e-12 && l.is_finite()).then(|| scale3(a, 1.0 / l))
}

pub fn lerp3(a: Vec3, b: Vec3, u: f64) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
    ]
}

#[inline]
fn at(m: &M4, row: usize, col: usize) -> f64 {
    m[col * 4 + row]
}

pub fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += at(a, row, k) * at(b, k, col);
            }
            out[col * 4 + row] = s;
        }
    }
    out
}

pub fn mul3(a: &M4, b: &M4, c: &M4) -> M4 {
    mul(&mul(a, b), c)
}

pub fn transform_point(m: &M4, p: Vec3) -> Vec3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

pub fn transform_vector(m: &M4, v: Vec3) -> Vec3 {
    [
        m[0] * v[0] + m[4] * v[1] + m[8] * v[2],
        m[1] * v[0] + m[5] * v[1] + m[9] * v[2],
        m[2] * v[0] + m[6] * v[1] + m[10] * v[2],
    ]
}

pub fn translation(d: Vec3) -> M4 {
    let mut m = IDENTITY;
    m[12] = d[0];
    m[13] = d[1];
    m[14] = d[2];
    m
}

pub fn origin(m: &M4) -> Vec3 {
    [m[12], m[13], m[14]]
}

pub fn column(m: &M4, c: usize) -> Vec3 {
    [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]]
}

pub fn diag_scale(s: Vec3) -> M4 {
    let mut m = IDENTITY;
    m[0] = s[0];
    m[5] = s[1];
    m[10] = s[2];
    m
}

/// 3×3 部分的行列式。
pub fn det3(m: &M4) -> f64 {
    let a = column(m, 0);
    let b = column(m, 1);
    let c = column(m, 2);
    dot(a, cross(b, c))
}

/// 仿射矩陣反矩陣（最下列假設為 0,0,0,1）；奇異時回 `None`。
pub fn inverse(m: &M4) -> Option<M4> {
    let a = column(m, 0);
    let b = column(m, 1);
    let c = column(m, 2);
    let det = dot(a, cross(b, c));
    if !det.is_finite() || det.abs() < 1e-300 {
        return None;
    }
    let inv_det = 1.0 / det;
    // 3×3 反矩陣的各列 = 交叉積 / det
    let r0 = scale3(cross(b, c), inv_det);
    let r1 = scale3(cross(c, a), inv_det);
    let r2 = scale3(cross(a, b), inv_det);
    let t = origin(m);
    let mut out = IDENTITY;
    for col in 0..3 {
        out[col * 4] = r0[col];
        out[col * 4 + 1] = r1[col];
        out[col * 4 + 2] = r2[col];
    }
    out[12] = -dot(r0, t);
    out[13] = -dot(r1, t);
    out[14] = -dot(r2, t);
    Some(out)
}

pub fn quat_normalize(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l < 1e-300 || !l.is_finite() {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    }
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn quat_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub fn quat_from_axis_angle(axis: Vec3, angle_rad: f64) -> Quat {
    let ax = normalize(axis).unwrap_or([0.0, 0.0, 1.0]);
    let (s, c) = (angle_rad * 0.5).sin_cos();
    [ax[0] * s, ax[1] * s, ax[2] * s, c]
}

pub fn quat_dot(a: Quat, b: Quat) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// 球面內插（取最短路徑）。
pub fn quat_slerp(a: Quat, b: Quat, u: f64) -> Quat {
    let mut b = b;
    let mut d = quat_dot(a, b);
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        d = -d;
    }
    if d > 0.9995 {
        return quat_normalize([
            a[0] + (b[0] - a[0]) * u,
            a[1] + (b[1] - a[1]) * u,
            a[2] + (b[2] - a[2]) * u,
            a[3] + (b[3] - a[3]) * u,
        ]);
    }
    let th = d.clamp(-1.0, 1.0).acos();
    let s = th.sin();
    let wa = ((1.0 - u) * th).sin() / s;
    let wb = (u * th).sin() / s;
    quat_normalize([
        a[0] * wa + b[0] * wb,
        a[1] * wa + b[1] * wb,
        a[2] * wa + b[2] * wb,
        a[3] * wa + b[3] * wb,
    ])
}

/// 兩個四元數之間的夾角（弧度，0..=π）。
pub fn quat_angle_between(a: Quat, b: Quat) -> f64 {
    2.0 * quat_dot(quat_normalize(a), quat_normalize(b))
        .abs()
        .min(1.0)
        .acos()
}

/// 四元數 → (單位軸, 角度弧度 0..=π)。角度近 0 時軸為 +Z。
pub fn quat_to_axis_angle(q: Quat) -> (Vec3, f64) {
    let mut q = quat_normalize(q);
    if q[3] < 0.0 {
        q = [-q[0], -q[1], -q[2], -q[3]];
    }
    let s = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
    if s < 1e-12 {
        return ([0.0, 0.0, 1.0], 0.0);
    }
    let angle = 2.0 * s.atan2(q[3]);
    ([q[0] / s, q[1] / s, q[2] / s], angle)
}

/// 旋轉矩陣（僅 3×3，原點不動）。
pub fn quat_to_mat(q: Quat) -> M4 {
    let [x, y, z, w] = quat_normalize(q);
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    [
        1.0 - (yy + zz),
        xy + wz,
        xz - wy,
        0.0,
        xy - wz,
        1.0 - (xx + zz),
        yz + wx,
        0.0,
        xz + wy,
        yz - wx,
        1.0 - (xx + yy),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

/// 正交旋轉矩陣的 3×3 部分 → 四元數。
pub fn mat_to_quat(m: &M4) -> Quat {
    let (m00, m11, m22) = (at(m, 0, 0), at(m, 1, 1), at(m, 2, 2));
    let tr = m00 + m11 + m22;
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [
            (at(m, 2, 1) - at(m, 1, 2)) / s,
            (at(m, 0, 2) - at(m, 2, 0)) / s,
            (at(m, 1, 0) - at(m, 0, 1)) / s,
            0.25 * s,
        ]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [
            0.25 * s,
            (at(m, 0, 1) + at(m, 1, 0)) / s,
            (at(m, 0, 2) + at(m, 2, 0)) / s,
            (at(m, 2, 1) - at(m, 1, 2)) / s,
        ]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [
            (at(m, 0, 1) + at(m, 1, 0)) / s,
            0.25 * s,
            (at(m, 1, 2) + at(m, 2, 1)) / s,
            (at(m, 0, 2) - at(m, 2, 0)) / s,
        ]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [
            (at(m, 0, 2) + at(m, 2, 0)) / s,
            (at(m, 1, 2) + at(m, 2, 1)) / s,
            0.25 * s,
            (at(m, 1, 0) - at(m, 0, 1)) / s,
        ]
    };
    quat_normalize(q)
}

/// 繞 `pivot`、軸 `axis` 旋轉 `angle_rad` 的矩陣。
pub fn rotation_about(pivot: Vec3, axis: Vec3, angle_rad: f64) -> M4 {
    let r = quat_to_mat(quat_from_axis_angle(axis, angle_rad));
    mul3(&translation(pivot), &r, &translation(scale3(pivot, -1.0)))
}

/// `Transform`（T·R·S）→ 矩陣，與 doc `t_to_mat` 相同。
pub fn trs(t: &Transform) -> M4 {
    let mut m = mul(&quat_to_mat(t.q), &diag_scale(t.s));
    m[12] = t.p[0];
    m[13] = t.p[1];
    m[14] = t.p[2];
    m
}

/// 矩陣 → (位置, 旋轉, 縮放)。與 glam `to_scale_rotation_translation`
/// 相同慣例：行列式為負時 X 縮放取負。帶剪切的矩陣無法精確表示時
/// 第四個值為 `false`（呼叫端應回報）。
pub fn decompose(m: &M4) -> (Vec3, Quat, Vec3, bool) {
    let det = det3(m);
    let mut sx = len(column(m, 0));
    let sy = len(column(m, 1));
    let sz = len(column(m, 2));
    if det < 0.0 {
        sx = -sx;
    }
    if sx.abs() < 1e-300 || sy < 1e-300 || sz < 1e-300 {
        return (origin(m), [0.0, 0.0, 0.0, 1.0], [sx, sy, sz], false);
    }
    let mut r = IDENTITY;
    for (c, s) in [sx, sy, sz].into_iter().enumerate() {
        let col = scale3(column(m, c), 1.0 / s);
        r[c * 4] = col[0];
        r[c * 4 + 1] = col[1];
        r[c * 4 + 2] = col[2];
    }
    // 正交性檢查：剪切矩陣的各欄單位化後彼此不垂直
    let c0 = column(&r, 0);
    let c1 = column(&r, 1);
    let c2 = column(&r, 2);
    let ortho = dot(c0, c1).abs() < 1e-6 && dot(c0, c2).abs() < 1e-6 && dot(c1, c2).abs() < 1e-6;
    let q = mat_to_quat(&r);
    (origin(m), q, [sx, sy, sz], ortho)
}

/// 去掉縮放後的「物件座標」框架（位置＋旋轉，正交且行列式 +1）。
/// 用於物件局部參照系：位移與樞軸以毫米計，不受物件縮放影響。
pub fn rigid_frame(m: &M4) -> M4 {
    let (p, q, _, _) = decompose(m);
    let mut f = quat_to_mat(q);
    f[12] = p[0];
    f[13] = p[1];
    f[14] = p[2];
    f
}

/// 物件軸向縮放：沿 `rot`（四元數）的三軸、以 `pivot` 為不動點縮放 `factor`。
pub fn scale_about(pivot: Vec3, rot: Quat, factor: Vec3) -> M4 {
    let r = quat_to_mat(rot);
    let rt = quat_to_mat(quat_conj(rot));
    let a = mul3(&translation(pivot), &r, &diag_scale(factor));
    mul3(&a, &rt, &translation(scale3(pivot, -1.0)))
}

pub fn max_abs_diff(a: &M4, b: &M4) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

pub fn is_finite(m: &M4) -> bool {
    m.iter().all(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_roundtrip() {
        let t = Transform {
            p: [10.0, -3.0, 7.0],
            q: quat_from_axis_angle([1.0, 2.0, 3.0], 0.7),
            s: [2.0, 0.5, -1.5],
        };
        let m = trs(&t);
        let inv = inverse(&m).unwrap();
        assert!(max_abs_diff(&mul(&m, &inv), &IDENTITY) < 1e-12);
        let (p, q, s, ok) = decompose(&m);
        assert!(ok);
        let back = trs(&Transform { p, q, s });
        assert!(max_abs_diff(&back, &m) < 1e-9);
    }

    #[test]
    fn rotation_about_pivot_keeps_pivot() {
        let m = rotation_about(
            [5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            std::f64::consts::FRAC_PI_2,
        );
        let p = transform_point(&m, [5.0, 0.0, 0.0]);
        assert!(dist(p, [5.0, 0.0, 0.0]) < 1e-12);
        let q = transform_point(&m, [6.0, 0.0, 0.0]);
        assert!(dist(q, [5.0, 1.0, 0.0]) < 1e-12);
    }

    #[test]
    fn quat_matrix_roundtrip() {
        for (ax, ang) in [
            ([0.0, 0.0, 1.0], 3.0),
            ([1.0, 1.0, 0.0], 2.9),
            ([0.3, -1.0, 0.2], 0.1),
        ] {
            let q = quat_from_axis_angle(ax, ang);
            let back = mat_to_quat(&quat_to_mat(q));
            assert!(quat_angle_between(q, back) < 1e-9);
        }
    }
}
