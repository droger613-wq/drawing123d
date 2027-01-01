//! 輔助線：沒有盡頭的參考線，存在標註清單裡，畫圖時可以吸附。
//!
//! 這裡只算線的位置；取點與畫面在 app 的 `measure_ctrl/construct.rs`。

use crate::annot::AnnotationKind;
use geom::Vec3;
use glam::{DQuat, DVec3};

/// 兩點太近就定不出方向。
const TOO_CLOSE: f64 = 1e-6;

fn v(p: Vec3) -> DVec3 {
    DVec3::from_array(p)
}

fn line(p: DVec3, dir: DVec3) -> AnnotationKind {
    AnnotationKind::Construct { p: p.to_array(), dir: dir.to_array() }
}

/// 通過兩點的輔助線。
pub fn through(a: Vec3, b: Vec3) -> Option<AnnotationKind> {
    let d = v(b) - v(a);
    (d.length() > TOO_CLOSE).then(|| line(v(a), d.normalize()))
}

/// 和通過 `first`、方向 `dir` 的邊平行的輔助線，朝 `cursor` 那一側。
/// 有 `distance` 就離這麼遠，沒有就跟著游標並靠向 `step` 的整數倍。回傳線和距離。
pub fn parallel(first: Vec3, dir: Vec3, cursor: Vec3, distance: Option<f64>, step: f64) -> Option<(AnnotationKind, f64)> {
    let u = v(dir).try_normalize()?;
    let off = v(cursor) - v(first);
    let side = off - u * off.dot(u);
    let n = (side.length() > TOO_CLOSE).then(|| side.normalize())?;
    let free = if step > 0.0 { (side.length() / step).round() * step } else { side.length() };
    let d = distance.unwrap_or(free);
    (d.is_finite()).then(|| (line(v(first) + n * d, u), d))
}

/// 通過 `vertex`、和 `arm` 那一邊夾一個角度的輔助線；角度在法向 `normal` 的平面上量，朝 `cursor` 那一側。
/// 有 `degrees` 就用這個角度，沒有就跟著游標並靠向 `step` 度的整數倍。回傳線和角度。
pub fn angled(vertex: Vec3, arm: Vec3, normal: Vec3, cursor: Vec3, degrees: Option<f64>, step: f64) -> Option<(AnnotationKind, f64)> {
    let n = v(normal).try_normalize()?;
    let flat = |p: Vec3| {
        let d = v(p) - v(vertex);
        let d = d - n * d.dot(n);
        (d.length() > TOO_CLOSE).then(|| d.normalize())
    };
    let base = flat(arm)?;
    let side = n.cross(base);
    let cur = flat(cursor);
    let sign = if cur.is_some_and(|c| c.dot(side) < 0.0) { -1.0 } else { 1.0 };
    let deg = match degrees {
        Some(d) => d,
        None => {
            let free = cur?.dot(base).clamp(-1.0, 1.0).acos().to_degrees();
            if step > 0.0 { (free / step).round() * step } else { free }
        }
    };
    let dir = DQuat::from_axis_angle(n, sign * deg.to_radians()) * base;
    deg.is_finite().then(|| (line(v(vertex), dir), deg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(k: AnnotationKind) -> (DVec3, DVec3) {
        let AnnotationKind::Construct { p, dir } = k else { panic!("要是輔助線") };
        (v(p), v(dir))
    }

    #[test]
    fn parallel_follows_cursor_or_typed_distance() {
        // 沿 X 的邊，游標在 +Y 側 31：格點 10 靠到 30，輸入 45 就是 45
        let (k, d) = parallel([0.0; 3], [2.0, 0.0, 0.0], [80.0, 31.0, 0.0], None, 10.0).unwrap();
        assert_eq!((parts(k).0, d), (DVec3::new(0.0, 30.0, 0.0), 30.0));
        let (k, _) = parallel([0.0; 3], [2.0, 0.0, 0.0], [80.0, -31.0, 0.0], Some(45.0), 10.0).unwrap();
        assert_eq!(parts(k).0, DVec3::new(0.0, -45.0, 0.0));
        assert!(parallel([0.0; 3], [1.0, 0.0, 0.0], [50.0, 0.0, 0.0], None, 10.0).is_none(), "游標在邊上沒有方向");
    }

    #[test]
    fn angled_turns_towards_cursor() {
        let up = [0.0, 0.0, 1.0];
        let (k, d) = angled([0.0; 3], [10.0, 0.0, 0.0], up, [10.0, 9.0, 0.0], None, 15.0).unwrap();
        assert!((d - 45.0).abs() < 1e-9 && parts(k).1.distance(DVec3::new(0.5f64.sqrt(), 0.5f64.sqrt(), 0.0)) < 1e-9);
        let (k, _) = angled([0.0; 3], [10.0, 0.0, 0.0], up, [10.0, -1.0, 0.0], Some(90.0), 15.0).unwrap();
        assert!(parts(k).1.distance(DVec3::NEG_Y) < 1e-9);
        assert!(angled([0.0; 3], [0.0, 0.0, 5.0], up, [1.0, 1.0, 0.0], None, 15.0).is_none(), "第一邊垂直平面沒有角度");
    }

    #[test]
    fn old_versions_keep_the_line_and_new_ones_read_it_back() {
        let k = through([0.0; 3], [0.0, 3.0, 0.0]).unwrap();
        let json = serde_json::to_value(&k).unwrap();
        assert_eq!(json, serde_json::json!({"kind": "construct", "p": [0.0, 0.0, 0.0], "dir": [0.0, 1.0, 0.0]}));
        assert_eq!(serde_json::from_value::<AnnotationKind>(json).unwrap(), k);
        assert!(k.shape().is_none(), "輔助線另外畫，不當成一般標註");
        assert!(through([1.0; 3], [1.0; 3]).is_none());
    }
}
