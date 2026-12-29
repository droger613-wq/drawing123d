use super::*;

const IDENTITY: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// 邊長 10、中心在原點的正方形區域。
fn square() -> SketchRegion {
    let tris = vec![-5.0, -5.0, 5.0, -5.0, 5.0, 5.0, -5.0, -5.0, 5.0, 5.0, -5.0, 5.0];
    SketchRegion { area: 100.0, point: [0.0, 0.0], tris }
}

fn hits(dist: f64, draft: f64, min: [f32; 3], max: [f32; 3]) -> bool {
    let positions: Vec<f32> =
        (0..8).flat_map(|i| (0..3).map(move |k| if i >> k & 1 == 1 { max[k] } else { min[k] })).collect();
    let quads = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    let indices: Vec<u32> = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).collect();
    Sweep::new([&square()], dist, draft).unwrap().enters(&positions, &indices, &IDENTITY)
}

#[test]
fn only_solids_the_sweep_really_enters_count() {
    let next = ([-10.0, -10.0, -40.0], [10.0, 10.0, -20.0]);
    assert!(hits(-83.0, 0.0, next.0, next.1), "整個穿過");
    assert!(hits(-30.0, 0.0, next.0, next.1), "停在裡面");
    assert!(!hits(-20.0, 0.0, next.0, next.1), "剛好碰到");
    assert!(!hits(30.0, 0.0, next.0, next.1), "另一個方向");
    assert!(!hits(-83.0, 0.0, [5.0, -10.0, -40.0], [20.0, 10.0, -20.0]), "側面貼著");
    assert!(hits(-83.0, 0.0, [4.0, -10.0, -40.0], [20.0, 10.0, -20.0]), "切到一部分");
    assert!(hits(-83.0, 0.0, [-1.0, -1.0, -40.0], [1.0, 1.0, -20.0]), "整個在範圍裡");
    assert!(hits(-83.0, 0.0, [-50.0, -50.0, -200.0], [50.0, 50.0, 100.0]), "範圍整個包在裡面");
    assert!(!hits(-10.0, 0.0, [-50.0, -50.0, 20.0], [50.0, 50.0, 100.0]), "在上方");
}

#[test]
fn a_draft_that_widens_reaches_further() {
    let side = ([8.0, -10.0, -40.0], [20.0, 10.0, -20.0]);
    assert!(!hits(-40.0, 0.0, side.0, side.1));
    assert!(!hits(-40.0, 10.0, side.0, side.1), "往內收");
    assert!(hits(-40.0, -10.0, side.0, side.1), "往外開 7 mm");
}
