//! 主成分分析：3D 頂點主軸與 2D 點群主方向。
//!
//! 為什麼用 PCA 找主軸：匯入的網格方向任意，擠出/旋轉偵測需要先猜
//! 主軸；頂點共變異矩陣的主方向是最便宜的第一猜測，猜錯由 gate 的
//! 重建驗證擋下，不會產生錯誤模型。

use super::math::{cross3, norm3, range, sub3};
use crate::{Vec2, Vec3};

/// 3x3 對稱矩陣 Jacobi 特徵分解，依特徵值由大到小回傳右手基底。
#[allow(clippy::needless_range_loop)]
fn jacobi_eigen3(mut a: [[f64; 3]; 3]) -> [Vec3; 3] {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..30 {
        let (mut p, mut q, mut mx) = (0, 1, a[0][1].abs());
        if a[0][2].abs() > mx {
            (p, q, mx) = (0, 2, a[0][2].abs());
        }
        if a[1][2].abs() > mx {
            (p, q, mx) = (1, 2, a[1][2].abs());
        }
        if mx < 1e-14 {
            break;
        }
        let (app, aqq, apq) = (a[p][p], a[q][q], a[p][q]);
        let tau = (aqq - app) / (2.0 * apq);
        let t = if tau >= 0.0 { 1.0 / (tau + (1.0 + tau * tau).sqrt()) } else { -1.0 / (-tau + (1.0 + tau * tau).sqrt()) };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for r in 0..3 {
            if r != p && r != q {
                let (arp, arq) = (a[r][p], a[r][q]);
                a[r][p] = c * arp - s * arq;
                a[p][r] = a[r][p];
                a[r][q] = s * arp + c * arq;
                a[q][r] = a[r][q];
            }
            let (vrp, vrq) = (v[r][p], v[r][q]);
            v[r][p] = c * vrp - s * vrq;
            v[r][q] = s * vrp + c * vrq;
        }
    }
    let mut pairs: Vec<(f64, Vec3)> = (0..3).map(|i| (a[i][i], norm3([v[0][i], v[1][i], v[2][i]]))).collect();
    pairs.sort_by(|u, w| w.0.total_cmp(&u.0));
    let (v0, v1) = (pairs[0].1, pairs[1].1);
    [v0, v1, norm3(cross3(v0, v1))]
}

pub(crate) fn vertex_pca_axes(pos: &[Vec3]) -> [Vec3; 3] {
    let n = pos.len().max(1) as f64;
    let mean: Vec3 = std::array::from_fn(|c| pos.iter().map(|p| p[c]).sum::<f64>() / n);
    let mut cov = [[0.0; 3]; 3];
    for p in pos {
        let d = sub3(*p, mean);
        for (i, row) in cov.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v += d[i] * d[j];
            }
        }
    }
    jacobi_eigen3(cov)
}

/// 2D 點群主方向：回傳（單位長軸方向、長軸跨距、垂直跨距）。
pub(crate) fn principal_2d(pts: &[Vec2]) -> (Vec2, f64, f64) {
    let n = pts.len().max(1) as f64;
    let mx = pts.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = pts.iter().map(|p| p[1]).sum::<f64>() / n;
    let (mut cxx, mut cxy, mut cyy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (dx, dy) = (p[0] - mx, p[1] - my);
        cxx += dx * dx;
        cxy += dx * dy;
        cyy += dy * dy;
    }
    let theta = 0.5 * f64::atan2(2.0 * cxy, cxx - cyy);
    let dir = [theta.cos(), theta.sin()];
    let perp = [-dir[1], dir[0]];
    let (l0, l1) = range(pts.iter().map(|p| (p[0] - mx) * dir[0] + (p[1] - my) * dir[1]));
    let (p0, p1) = range(pts.iter().map(|p| (p[0] - mx) * perp[0] + (p[1] - my) * perp[1]));
    if p1 - p0 > l1 - l0 {
        (perp, p1 - p0, l1 - l0)
    } else {
        (dir, l1 - l0, p1 - p0)
    }
}
