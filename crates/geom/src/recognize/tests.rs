use super::*;
use crate::WeldedMesh;
use std::f64::consts::TAU;

/// 邊長 `size` 的方塊三角網格。
fn box_mesh(size: [f32; 3]) -> WeldedMesh {
    let mut positions = Vec::new();
    for i in 0..8u32 {
        for (c, s) in size.iter().enumerate() {
            positions.push(if i & (1 << c) != 0 { *s } else { 0.0 });
        }
    }
    let quads: [[u32; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let indices = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).collect();
    WeldedMesh { positions, indices }
}

#[test]
fn box_slices_to_a_counter_clockwise_rectangle() {
    let m = Tri::new(&box_mesh([30.0, 20.0, 10.0])).unwrap();
    assert!((m.volume - 6000.0).abs() < 1e-6);
    let loops = slice_mesh_at_z(&m.pos, &m.tris, 5.0, m.diag);
    assert_eq!(loops.len(), 1);
    let fitted = fit_closed_loop(&loops[0], m.diag, false).unwrap();
    assert!((fitted.area() - 600.0).abs() < 1e-6);
    assert!(matches!(fitted, FittedLoop::Chain { ref segs, .. } if segs.len() == 4));
}

#[test]
fn polygonal_circle_fits_a_circle() {
    let pts: Vec<_> = (0..64).map(|i| (f64::from(i) * TAU / 64.0).sin_cos()).map(|(s, c)| [3.0 + 5.0 * c, -2.0 + 5.0 * s]).collect();
    let Some(FittedLoop::Circle { center, r, area }) = fit_closed_loop(&pts, 14.0, false) else { panic!("不是圓") };
    assert!((center[0] - 3.0).abs() < 1e-6 && (center[1] + 2.0).abs() < 1e-6 && (r - 5.0).abs() < 1e-6 && area > 0.0);
}

#[test]
fn box_is_recognized_as_an_extrusion_not_a_revolve() {
    let mesh = box_mesh([30.0, 20.0, 10.0]);
    assert!(detect_revolve(&mesh).is_none());
    assert!(detect_helical(&mesh).is_none());
    let spec = detect_extrude(&mesh).unwrap();
    assert!((spec.height - 10.0).abs() < 1e-6 && spec.holes.is_empty());
    let plan = plan_rebuild(&mesh, RebuildKind::Extrude).unwrap();
    assert_eq!(plan.data[0], 4.0);
}

#[test]
fn empty_or_broken_meshes_are_ignored() {
    for mesh in [WeldedMesh { positions: Vec::new(), indices: Vec::new() }, WeldedMesh { positions: vec![0.0; 9], indices: vec![0, 1, 7] }] {
        assert!(RebuildKind::ALL.iter().all(|&k| plan_rebuild(&mesh, k).is_none()));
    }
}
