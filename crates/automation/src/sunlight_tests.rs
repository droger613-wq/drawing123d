use super::*;

const UP: P3 = [0.0, 0.0, 1.0];

#[test]
fn 取樣點都在太陽的圓盤裡而且排得均勻() {
    let sun = Sun::new(UP, 11, 0, 1);
    assert_eq!(sun.rays, 64);
    let points: Vec<P3> = (0..64).map(|k| sun.aim(k)).collect();
    assert!(points.iter().all(|p| p[2] > (RADIUS * 1.01).cos()));
    // 切成兩半，兩邊的點差不多多；完全隨機時常常差到十個以上
    for k in 0..2 {
        let one_side = points.iter().filter(|p| p[k] > 0.0).count();
        assert!((29..=35).contains(&one_side), "{one_side}");
    }
}

#[test]
fn 分成很多樣本時每個點都不一樣() {
    let all: Vec<P3> = (0..16)
        .flat_map(|s| {
            let sun = Sun::new(UP, 11, s, 16);
            (0..sun.rays).map(|k| sun.aim(k)).collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(all.len(), 64);
    let whole = Sun::new(UP, 11, 0, 1);
    assert!((0..64).all(|k| all[k as usize] == whole.aim(k)), "合起來和一次取完一樣");
}

#[test]
fn 越粗糙亮點越散() {
    let at = |tilt: f64, rough: f64| highlight(UP, UP, norm([tilt, 0.0, 1.0]), rough, [0.04; 3])[0];
    assert!(at(0.0, 0.0) > 20.0 * at(0.0, 0.6));
    assert!(at(0.5, 0.0) < at(0.5, 0.6), "偏開以後，粗糙的反而亮");
    assert_eq!(highlight(UP, UP, [0.0, 0.0, -1.0], 0.3, [0.04; 3]), [0.0; 3]);
}

/// 亮點反射出去的光不會比照進來的多。
#[test]
fn 亮點不會無中生有() {
    let light = norm([0.3, 0.0, 1.0]);
    for rough in [0.1, 0.3, 0.6, 1.0] {
        let (steps, mut sum) = (400, 0.0);
        for i in 0..steps {
            for j in 0..steps {
                let z = (f64::from(i) + 0.5) / f64::from(steps);
                let phi = (f64::from(j) + 0.5) / f64::from(steps) * std::f64::consts::TAU;
                let r = (1.0 - z * z).sqrt();
                let view = [r * phi.cos(), r * phi.sin(), z];
                sum += highlight(UP, view, light, rough, [1.0; 3])[0] * z;
            }
        }
        // 平均乘上半球 2π，和照進來的 POWER·π·cos 比
        let out = sum / f64::from(steps * steps) * std::f64::consts::TAU;
        let share = out / (POWER * std::f64::consts::PI * light[2]);
        assert!(share < 1.05 && share > 0.3, "{rough}: {share}");
    }
}
