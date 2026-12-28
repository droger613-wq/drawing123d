//! 2D 向量與雲形線的基本計算。只用到 `Vec2`；匯出的 Bevy 專案附的是同一份。

use crate::Vec2;
use std::f64::consts::TAU;

pub fn add2(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn sub2(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn mul2(a: Vec2, k: f64) -> Vec2 {
    [a[0] * k, a[1] * k]
}

pub fn dot2(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn cross2(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn len2(a: Vec2) -> f64 {
    a[0].hypot(a[1])
}

pub fn dist2(a: Vec2, b: Vec2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub fn norm2(a: Vec2) -> Vec2 {
    let l = len2(a);
    if l > 1e-12 { [a[0] / l, a[1] / l] } else { [1.0, 0.0] }
}

pub fn polar2(c: Vec2, r: f64, a: f64) -> Vec2 {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

pub fn ang_of(c: Vec2, p: Vec2) -> f64 {
    (p[1] - c[1]).atan2(p[0] - c[0])
}

/// 將角度正規化到 `[0, 2π)`。
pub fn mod2pi(a: f64) -> f64 {
    a.rem_euclid(TAU)
}

/// Catmull-Rom 雲形線轉成三次貝茲曲線段（與 OCCT `d123.cpp` 完全一致）。
pub fn spline_beziers(pts: &[Vec2], closed: bool) -> Vec<[Vec2; 4]> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let pt = |i: isize| -> Vec2 {
        if closed {
            let idx = i.rem_euclid(n as isize) as usize;
            pts[idx]
        } else if i < 0 {
            sub2(mul2(pts[0], 2.0), pts[1])
        } else if i >= n as isize {
            sub2(mul2(pts[n - 1], 2.0), pts[n - 2])
        } else {
            pts[i as usize]
        }
    };
    let count = if closed { n } else { n - 1 };
    let mut segs = Vec::with_capacity(count);
    for i in 0..count as isize {
        let (p0, p1, p2, p3) = (pt(i - 1), pt(i), pt(i + 1), pt(i + 2));
        let c1 = add2(p1, mul2(sub2(p2, p0), 1.0 / 6.0));
        let c2 = sub2(p2, mul2(sub2(p3, p1), 1.0 / 6.0));
        segs.push([p1, c1, c2, p2]);
    }
    segs
}

pub(crate) fn eval_bezier(b: &[Vec2; 4], t: f64) -> Vec2 {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
    [
        w0 * b[0][0] + w1 * b[1][0] + w2 * b[2][0] + w3 * b[3][0],
        w0 * b[0][1] + w1 * b[1][1] + w2 * b[2][1] + w3 * b[3][1],
    ]
}
