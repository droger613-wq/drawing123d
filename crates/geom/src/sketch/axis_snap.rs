//! 旋轉成形前把貼著旋轉軸的輪廓端點放回軸上。
//!
//! OCCT 以 1e-7 mm 判斷輪廓有沒有碰到軸：軸由畫面點選（實體邊是 f32）而來時，
//! 會和輪廓邊差 1e-6 mm 左右，看起來重合卻被當成「軸穿過輪廓」而拒絕。
use super::Vec2;
use crate::Axis3D;

/// 端點離軸多近（mm）視為在軸上。
const AXIS_SNAP_TOL: f64 = 1e-3;
/// 軸方向的 Z 分量小於此比例時視為落在草圖平面上。
const AXIS_TILT_TOL: f64 = 1e-4;

/// 修正 `encode_loops` 的輸出與旋轉軸，回傳修正後的軸。
/// 軸不在草圖平面上時不處理，交由核心判斷。
pub fn snap_loops_to_axis(loops: &mut [f64], axis: &Axis3D) -> Axis3D {
    let mut out = axis.clone();
    let len = (axis.d[0].powi(2) + axis.d[1].powi(2) + axis.d[2].powi(2)).sqrt();
    if len < 1e-9 || axis.p[2].abs() > AXIS_SNAP_TOL || (axis.d[2] / len).abs() > AXIS_TILT_TOL {
        return out;
    }
    out.p[2] = 0.0;
    out.d[2] = 0.0;
    let flat = out.d[0].hypot(out.d[1]);
    let (origin, dir) = ([out.p[0], out.p[1]], [out.d[0] / flat, out.d[1] / flat]);
    for at in end_point_offsets(loops) {
        let q = foot([loops[at], loops[at + 1]], origin, dir);
        if (q[0] - loops[at]).hypot(q[1] - loops[at + 1]) <= AXIS_SNAP_TOL {
            loops[at..at + 2].copy_from_slice(&q);
        }
    }
    out
}

fn foot(p: Vec2, origin: Vec2, dir: Vec2) -> Vec2 {
    let t = (p[0] - origin[0]) * dir[0] + (p[1] - origin[1]) * dir[1];
    [origin[0] + t * dir[0], origin[1] + t * dir[1]]
}

/// 直線、圓弧、貝茲曲線兩端點在陣列中的位置；圓與橢圓沒有端點。
fn end_point_offsets(loops: &[f64]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 1;
    for _ in 0..loops.first().map_or(0, |n| *n as usize) {
        let Some(curves) = loops.get(at).map(|n| *n as usize) else {
            return out;
        };
        at += 1;
        for _ in 0..curves {
            // （參數個數, 終點位移）
            let (params, end) = match loops.get(at).map(|k| *k as i64) {
                Some(0) => (4, Some(2)),
                Some(1) => (3, None),
                Some(2) => (6, Some(4)),
                Some(3) => (6, None),
                Some(4) => (8, Some(6)),
                _ => return out,
            };
            if at + params >= loops.len() {
                return out;
            }
            if let Some(end) = end {
                out.extend([at + 1, at + 1 + end]);
            }
            at += 1 + params;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(p: [f64; 3], d: [f64; 3]) -> Axis3D {
        Axis3D { p, d }
    }

    #[test]
    fn near_axis_ends_land_on_the_axis_and_others_stay() {
        // 直線（貼軸）、圓弧（終點貼軸）、圓、貝茲（起點貼軸）
        let mut l = vec![
            2.0, 2.0, 0.0, 0.0, 2e-6, 50.0, -3e-6, 2.0, 50.0, 8.0, 40.0, 5.0, 30.0, 1e-6, //
            2.0, 1.0, 5.0, 1e-6, 2.0, 4.0, 1.0, 4e-6, 2.0, 1.0, 3.0, 1.0, 9.0, 7.0,
        ];
        let before = l.clone();
        let a = snap_loops_to_axis(&mut l, &axis([0.0, 0.0, 1e-6], [10.0, 0.0, 1e-6]));
        assert_eq!((a.p[2], a.d[2]), (0.0, 0.0));
        let snapped = [4, 6, 13, 21];
        for i in 0..l.len() {
            let want = if snapped.contains(&i) { 0.0 } else { before[i] };
            assert_eq!(l[i], want, "index {i}");
        }
    }

    #[test]
    fn axis_away_from_or_across_the_profile_changes_nothing() {
        let square = vec![
            1.0, 4.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 10.0, 0.0, 10.0, 10.0, //
            0.0, 10.0, 10.0, 0.0, 10.0, 0.0, 0.0, 10.0, 0.0, 0.0,
        ];
        for a in [
            axis([0.0, -5.0, 0.0], [1.0, 0.0, 0.0]),
            axis([0.0, 4.0, 0.0], [1.0, 0.0, 0.0]),
            axis([0.0, 0.0, 2.0], [1.0, 0.0, 0.0]),
        ] {
            let mut l = square.clone();
            assert_eq!(snap_loops_to_axis(&mut l, &a).p, a.p);
            assert_eq!(l, square);
        }
    }
}
