//! 曲面拼成的小平面，照光時當成圓滑的：用頂點法線內插出每一點的方向。
//! GPU 版（pathtrace-gpu 的 `pathtrace.wgsl`）是同一套規則，改這裡要一起改。

use crate::pathtrace::{P3, add, cross, dot, mul, norm, sub};

/// 三個頂點的法線（世界座標、朝外）。
pub type Normals = [[f32; 3]; 3];

/// 頂點法線和小平面差太多（60 度以上）就不可信。
const TRUST: f64 = 0.5;
/// 差不到這麼多就是平的，不用記。
const FLAT: f64 = 0.999_999;

/// 檢查頂點法線；平的三角形、資料不對的回 None（照小平面算）。
pub(crate) fn normals(v: &[P3; 3], given: [P3; 3]) -> Option<Normals> {
    let face = norm(cross(sub(v[1], v[0]), sub(v[2], v[0])));
    let given = given.map(norm);
    let near = given.map(|n| dot(n, face));
    let good = near.iter().all(|c| *c > TRUST) && near.iter().any(|c| *c < FLAT);
    good.then(|| given.map(|n| n.map(|c| c as f32)))
}

/// 三角形上一點離三個頂點的比重。
fn weights(v: &[P3; 3], p: P3) -> P3 {
    let (a, b, c) = (sub(v[1], v[0]), sub(v[2], v[0]), sub(p, v[0]));
    let (aa, ab, bb, ca, cb) = (dot(a, a), dot(a, b), dot(b, b), dot(c, a), dot(c, b));
    let area = aa * bb - ab * ab;
    if area.abs() < 1e-30 {
        return [1.0, 0.0, 0.0];
    }
    let y = ((bb * ca - ab * cb) / area).clamp(0.0, 1.0);
    let z = ((aa * cb - ab * ca) / area).clamp(0.0, 1.0 - y);
    [1.0 - y - z, y, z]
}

/// 圓滑的法線，和推到圓滑表面上的位置。影子從那裡開始算，明暗交界才不會有鋸齒
/// （Hanika 2021，Hacking the Shadow Terminator）。`side` 是 1（朝外）或 -1。
pub(crate) fn curve(v: &[P3; 3], normals: &Normals, p: P3, side: f64) -> (P3, P3) {
    let w = weights(v, p);
    let (mut n, mut lifted) = ([0.0; 3], p);
    for k in 0..3 {
        let corner = normals[k].map(|c| f64::from(c) * side);
        n = add(n, mul(corner, w[k]));
        let under = dot(sub(p, v[k]), corner).min(0.0);
        lifted = sub(lifted, mul(corner, under * w[k]));
    }
    (norm(n), lifted)
}

/// 法線背對眼睛時（曲面邊緣）轉到剛好看得到。
pub(crate) fn toward(n: P3, view: P3) -> P3 {
    const LEAST: f64 = 0.02;
    let c = dot(n, view);
    if c >= LEAST { n } else { norm(add(n, mul(view, LEAST - c))) }
}

/// 反彈的方向鑽進表面時翻回外面。
pub(crate) fn outward(d: P3, face: P3) -> P3 {
    let c = dot(d, face);
    if c > 0.0 { d } else { sub(d, mul(face, 2.0 * c - 1e-3)) }
}

#[cfg(test)]
#[path = "smooth_tests.rs"]
mod tests;
