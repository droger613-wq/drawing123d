use super::*;
use geom::SketchEntity;
use geom::nurbs::{joined, pulled, sweep_around};
use glam::{DMat4, DVec4};
use std::f64::consts::{FRAC_PI_2, PI};

fn line(a: [f64; 2], b: [f64; 2]) -> SketchEntity {
    SketchEntity::Line { id: "l".into(), a, b }
}

fn ring(p: &[[f64; 2]]) -> Vec<SketchEntity> {
    (0..p.len()).map(|i| line(p[i], p[(i + 1) % p.len()])).collect()
}

/// 直立的草圖平面：草圖的 X 往世界 Y、Y 往世界 Z，在 x = 0。
fn upright() -> DMat4 {
    DMat4::from_cols(DVec4::Y, DVec4::Z, DVec4::X, DVec4::W)
}

/// 10×10 的方形斷面（中心離路徑 `off`）沿著路徑走，回傳面數與體積。
fn swept(off: f64, path: &[SketchEntity]) -> (usize, f64) {
    let (a, b) = (off - 5.0, off + 5.0);
    let profile = ring(&[[a, -5.0], [b, -5.0], [b, 5.0], [a, 5.0]]);
    solid(&profile, path)
}

fn solid(profile: &[SketchEntity], path: &[SketchEntity]) -> (usize, f64) {
    let s = sweep_around((profile, &upright()), (path, &DMat4::IDENTITY), 1.0).unwrap().unwrap();
    assert!(s.can_cap());
    let out = OcctManifoldKernel::new().mesh(&Geom::nurbs(s, true)).unwrap();
    assert_eq!((out.solids, out.bad_faces), (1, 0));
    (out.mesh.faces.len(), out.mesh.volume)
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3 * b.abs(), "{a} 應該是 {b}");
}

#[test]
fn a_corner_is_mitred_into_flat_faces() {
    let path = [line([0.0, 0.0], [100.0, 0.0]), line([100.0, 0.0], [100.0, 50.0])];
    let (faces, volume) = swept(0.0, &path);
    assert_eq!(faces, 10, "兩段各四面，加頭尾");
    near(volume, 15000.0);
    // 斷面在路徑左邊（內側）20：兩段都少走 20
    near(swept(20.0, &path).1, 11000.0);
    // 路徑反著畫也一樣
    let back = [line([100.0, 50.0], [100.0, 0.0]), line([100.0, 0.0], [0.0, 0.0])];
    near(swept(20.0, &back).1, 11000.0);
}

#[test]
fn a_loop_closes_on_itself() {
    let room = ring(&[[0.0, -25.0], [100.0, -25.0], [100.0, 25.0], [0.0, 25.0]]);
    // 斷面畫在牆的中間（x = 50），也可以畫在轉角所在的平面上
    let moved: Vec<SketchEntity> = ring(&[[-50.0, 0.0], [50.0, 0.0], [50.0, 60.0], [-50.0, 60.0]]);
    let (faces, volume) = swept(0.0, &moved);
    assert_eq!(faces, 16);
    near(volume, 100.0 * 320.0);
    near(swept(-25.0, &room).1, 100.0 * 300.0);
}

#[test]
fn arcs_stay_round() {
    let arc = SketchEntity::Arc { id: "a".into(), c: [100.0, 20.0], r: 20.0, a0: -FRAC_PI_2, a1: 0.0 };
    let path = [line([0.0, 0.0], [100.0, 0.0]), arc, line([120.0, 20.0], [120.0, 60.0])];
    let (faces, volume) = swept(0.0, &path);
    assert_eq!(faces, 14, "直、彎、直各四面，加頭尾");
    near(volume, 100.0 * (140.0 + 10.0 * PI));
}

#[test]
fn a_pipe_follows_a_circle() {
    let pipe = [SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r: 3.0 }];
    let track = [SketchEntity::Circle { id: "p".into(), c: [0.0, 40.0], r: 40.0 }];
    near(solid(&pipe, &track).1, PI * 9.0 * 2.0 * PI * 40.0);
}

#[test]
fn an_open_line_becomes_faces() {
    let wall = [line([0.0, 0.0], [50.0, 0.0]), line([50.0, 0.0], [50.0, 30.0])];
    let s = pulled(&joined(&wall).unwrap(), [0.0, 0.0, 20.0]).unwrap();
    assert!(!s.can_cap());
    let m = OcctManifoldKernel::new().mesh(&Geom::nurbs(s, false)).unwrap().mesh;
    assert_eq!((m.faces.len(), m.indices.len()), (2, 12));
    assert_eq!((m.bbox.max, m.edge_ranges.len()), ([50.0, 30.0, 20.0], 7));
}
