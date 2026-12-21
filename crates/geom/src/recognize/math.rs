//! 辨識共用的向量與統計小工具（純數學，輸入輸出都是基本型別）。
//!
//! 為什麼獨立：這些小工具被所有偵測模組共用，放 mod.rs 會讓「宣告檔」
//! 混入實作；獨立後 mod.rs 只剩宣告。percentile/median 用來對雜訊取穩健
//! 統計（網格頂點常有離群點，平均值不可靠）。

use crate::Vec3;

pub(crate) fn dot3(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross3(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn sub3(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn len3(v: Vec3) -> f64 {
    dot3(v, v).sqrt()
}

pub(crate) fn norm3(v: Vec3) -> Vec3 {
    let l = len3(v);
    let l = if l > 0.0 { l } else { 1.0 };
    [v[0] / l, v[1] / l, v[2] / l]
}

pub(crate) fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let idx = (p / 100.0) * (s.len() - 1) as f64;
    let (lo, hi) = (idx.floor() as usize, idx.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (idx - lo as f64)
}

pub(crate) fn median(values: &[f64]) -> f64 {
    percentile(values, 50.0)
}

/// 軸向最小、最大值（空集合回傳（+∞, −∞））。
pub(crate) fn range(values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    values.into_iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// 法向正規化到上半球，讓兩端端蓋歸為同一方向。
pub(crate) fn upper_hemisphere(n: Vec3) -> Vec3 {
    if n[2] < 0.0 || (n[2].abs() < 1e-6 && (n[1] < 0.0 || (n[1].abs() < 1e-6 && n[0] < 0.0))) {
        [-n[0], -n[1], -n[2]]
    } else {
        n
    }
}

/// 由 Z 軸方向建立右手座標系基底（回傳 x、y、z）。
pub(crate) fn basis_from_z(z_axis: Vec3) -> (Vec3, Vec3, Vec3) {
    let z = norm3(z_axis);
    let reference = if z[0].abs() < 0.8 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let y = norm3(cross3(z, reference));
    let x = norm3(cross3(y, z));
    (x, y, z)
}
