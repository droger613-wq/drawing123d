//! 陣列／鏡射的純數學：產生「世界座標」下套用到來源物體的變換（不含原件本身），行為對齊 V16 `pattern.ts`。

use geom::Vec3;
use glam::{DMat3, DMat4, DQuat, DVec3};

/// 一次陣列最多產生的複本位置數。
pub const MAX_COPIES: usize = 500;

/// 矩形陣列的一個方向：單位向量、相鄰複本距離（可為負）、數量（含原件）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternDir {
    pub dir: Vec3,
    pub spacing: f64,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    /// 一個方向＝直線排列，兩個方向＝二維陣列。
    Rect { dirs: Vec<PatternDir> },
    /// 繞通過 `point`、方向 `axis` 的直線旋轉；`angle_deg` ≥ 360 時等分一圈，否則頭尾落在 0 與該角度。
    Circular { point: Vec3, axis: Vec3, count: u32, angle_deg: f64 },
    /// 沿世界座標折線排列；`spacing` ≤ 0 時把數量均分在整條路徑上。
    Path { points: Vec<Vec3>, count: u32, spacing: f64 },
    /// 對通過 `point`、法向 `normal` 的平面鏡射。
    Mirror { point: Vec3, normal: Vec3 },
}

fn too_many() -> String {
    format!("複本太多（上限 {MAX_COPIES} 個）")
}

fn check_total(total: u64) -> Result<(), String> {
    if total > MAX_COPIES as u64 + 1 { Err(too_many()) } else { Ok(()) }
}

fn unit(v: Vec3, what: &str) -> Result<DVec3, String> {
    DVec3::from_array(v).try_normalize().ok_or_else(|| format!("{what}長度不可為零"))
}

fn about(point: DVec3, m: DMat4) -> DMat4 {
    DMat4::from_translation(point) * m * DMat4::from_translation(-point)
}

impl Pattern {
    pub fn is_mirror(&self) -> bool {
        matches!(self, Self::Mirror { .. })
    }

    /// 各複本的世界變換；數量為 1（只有原件）時回傳空陣列。
    pub fn matrices(&self) -> Result<Vec<DMat4>, String> {
        let finite = |v: &[f64]| v.iter().all(|x| x.is_finite());
        match self {
            Self::Rect { dirs } => {
                if dirs.is_empty() || dirs.len() > 2 {
                    return Err("矩形陣列需要一或兩個方向".into());
                }
                if dirs.iter().any(|d| !finite(&d.dir) || !d.spacing.is_finite()) {
                    return Err("陣列參數數值不正確".into());
                }
                let a = dirs[0];
                let b = dirs.get(1).copied();
                let (n0, n1) = (a.count.max(1), b.map_or(1, |d| d.count.max(1)));
                check_total(u64::from(n0) * u64::from(n1))?;
                if (n0 > 1 && a.spacing == 0.0) || b.is_some_and(|d| n1 > 1 && d.spacing == 0.0) {
                    return Err("間距不可為 0".into());
                }
                let u = unit(a.dir, "方向")?;
                let v = match b {
                    Some(d) => unit(d.dir, "第二方向")?,
                    None => DVec3::ZERO,
                };
                let spacing1 = b.map_or(0.0, |d| d.spacing);
                Ok((0..n1)
                    .flat_map(|j| (0..n0).map(move |i| (i, j)))
                    .skip(1)
                    .map(|(i, j)| DMat4::from_translation(u * (f64::from(i) * a.spacing) + v * (f64::from(j) * spacing1)))
                    .collect())
            }
            Self::Circular { point, axis, count, angle_deg } => {
                if !finite(point) || !finite(axis) || !angle_deg.is_finite() {
                    return Err("陣列參數數值不正確".into());
                }
                let n = (*count).max(1);
                check_total(u64::from(n))?;
                if n < 2 {
                    return Ok(Vec::new());
                }
                if *angle_deg == 0.0 {
                    return Err("總角度不可為 0".into());
                }
                let ax = unit(*axis, "旋轉軸")?;
                let full = angle_deg.abs() >= 360.0 - 1e-9;
                let step = angle_deg.to_radians() / f64::from(if full { n } else { n - 1 });
                let p = DVec3::from_array(*point);
                Ok((1..n).map(|i| about(p, DMat4::from_quat(DQuat::from_axis_angle(ax, step * f64::from(i))))).collect())
            }
            Self::Path { points, count, spacing } => {
                if points.iter().any(|p| !finite(p)) || !spacing.is_finite() {
                    return Err("陣列參數數值不正確".into());
                }
                let n = (*count).max(1);
                check_total(u64::from(n))?;
                if n < 2 {
                    return Ok(Vec::new());
                }
                let pts: Vec<DVec3> = points.iter().map(|p| DVec3::from_array(*p)).collect();
                let mut cum = vec![0.0];
                for w in pts.windows(2) {
                    cum.push(cum[cum.len() - 1] + w[0].distance(w[1]));
                }
                let total = cum[cum.len() - 1];
                if pts.len() < 2 || total < 1e-9 {
                    return Err("路徑太短，無法排列".into());
                }
                let step = if *spacing > 0.0 { *spacing } else { total / f64::from(n - 1) };
                let at = |s: f64| {
                    let d = s.clamp(0.0, total);
                    let mut k = 1;
                    while k < cum.len() - 1 && cum[k] < d {
                        k += 1;
                    }
                    let seg = cum[k] - cum[k - 1];
                    pts[k - 1].lerp(pts[k], if seg > 0.0 { (d - cum[k - 1]) / seg } else { 0.0 })
                };
                Ok((1..n)
                    .map(|i| f64::from(i) * step)
                    .take_while(|s| *s <= total + 1e-9)
                    .map(|s| DMat4::from_translation(at(s) - pts[0]))
                    .collect())
            }
            Self::Mirror { point, normal } => {
                if !finite(point) || !finite(normal) {
                    return Err("鏡射平面數值不正確".into());
                }
                let n = unit(*normal, "鏡面法向")?;
                let h = DMat3::from_cols(DVec3::X - 2.0 * n.x * n, DVec3::Y - 2.0 * n.y * n, DVec3::Z - 2.0 * n.z * n);
                Ok(vec![about(DVec3::from_array(*point), DMat4::from_mat3(h))])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(m: &DMat4, p: [f64; 3]) -> [f64; 3] {
        let v = m.transform_point3(DVec3::from_array(p));
        v.to_array().map(|x| (x * 1e6).round() / 1e6 + 0.0)
    }

    #[test]
    fn pattern_matrices() {
        let dir = |d, spacing, count| PatternDir { dir: d, spacing, count };
        let rect = Pattern::Rect { dirs: vec![dir([2.0, 0.0, 0.0], 30.0, 3), dir([0.0, 1.0, 0.0], -10.0, 2)] }.matrices().unwrap();
        let moved: Vec<_> = rect.iter().map(|m| at(m, [0.0; 3])).collect();
        assert_eq!(moved, vec![[30.0, 0.0, 0.0], [60.0, 0.0, 0.0], [0.0, -10.0, 0.0], [30.0, -10.0, 0.0], [60.0, -10.0, 0.0]]);

        let circ = |count, angle_deg| Pattern::Circular { point: [10.0, 0.0, 0.0], axis: [0.0, 0.0, 5.0], count, angle_deg }.matrices().unwrap();
        assert_eq!(at(&circ(4, 360.0)[0], [20.0, 0.0, 0.0]), [10.0, 10.0, 0.0]);
        assert_eq!(circ(4, 360.0).len(), 3);
        assert_eq!(at(&circ(3, 180.0)[1], [20.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);

        let path = |count, spacing| {
            let points = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]];
            Pattern::Path { points, count, spacing }.matrices().unwrap()
        };
        assert_eq!(at(&path(3, 0.0)[1], [0.0; 3]), [10.0, 10.0, 0.0]);
        assert_eq!(path(9, 8.0).len(), 2); // 超出路徑長度的不產生
        assert_eq!(at(&path(9, 8.0)[1], [0.0; 3]), [10.0, 6.0, 0.0]);

        let m = Pattern::Mirror { point: [5.0, 0.0, 0.0], normal: [-1.0, 0.0, 0.0] }.matrices().unwrap();
        assert_eq!(at(&m[0], [1.0, 2.0, 3.0]), [9.0, 2.0, 3.0]);
        assert!(m[0].determinant() < 0.0);

        assert!(Pattern::Rect { dirs: vec![dir([1.0, 0.0, 0.0], 1.0, 100_000), dir([0.0, 1.0, 0.0], 1.0, 100_000)] }.matrices().is_err());
        assert!(Pattern::Rect { dirs: vec![dir([1.0, 0.0, 0.0], 0.0, 3)] }.matrices().is_err());
        assert!(Pattern::Mirror { point: [0.0; 3], normal: [0.0; 3] }.matrices().is_err());
    }
}
