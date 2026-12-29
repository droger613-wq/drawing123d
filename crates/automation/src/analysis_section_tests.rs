//! 剖面剛好貼齊實體的面。
use super::*;

/// x 從 `x0` 起 10mm 的立方體（法線朝外）。
fn cube(x0: f64) -> Vec<[DVec3; 3]> {
    let c: Vec<DVec3> = (0..8)
        .map(|i| {
            let bit = |b: usize| if i & b != 0 { 10.0 } else { 0.0 };
            DVec3::new(x0 + bit(1), bit(2), bit(4))
        })
        .collect();
    let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    quads
        .iter()
        .flat_map(|q| [[c[q[0]], c[q[1]], c[q[2]]], [c[q[0]], c[q[2]], c[q[3]]]])
        .collect()
}

fn loops_at(tris: &[[DVec3; 3]], offset: f64) -> Vec<(Vec<[f64; 2]>, bool)> {
    chain_loops(tris.iter().filter_map(|t| tri_section_segment(t, 0, offset)).collect())
}

#[test]
fn a_cut_on_the_far_face_gives_that_face() {
    for offset in [10.0, 10.000001, 9.999999] {
        let loops = loops_at(&cube(0.0), offset);
        assert_eq!(loops.len(), 1, "{offset}: {loops:?}");
        let (area, per) = loop_area_perimeter(&loops[0].0, loops[0].1);
        assert!(loops[0].1, "{loops:?}");
        assert!((area - 100.0).abs() < 1e-3 && (per - 40.0).abs() < 1e-3, "{area} {per}");
    }
}

#[test]
fn a_cut_on_the_near_face_leaves_the_solid_above_out() {
    assert!(loops_at(&cube(0.0), 0.0).is_empty());
    assert!(loops_at(&cube(10.0), 10.0).is_empty());
}
