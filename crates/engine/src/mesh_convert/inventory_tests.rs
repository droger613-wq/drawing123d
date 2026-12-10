//! P5-01 網格辨識缺口盤點測試：對 17 個自製樣本跑現行 `SMART_MODE`，輸出實測統計。

use super::recognize_tests::{combine, mesh_geom, place, prim, shift, tessellate, ID};
use super::*;
use geom::recognize::max_vertex_distance;
use geom::stl::weld_mesh;
use geom::{decode_mesh_b64, BoolOp, Geom, PrimKind, WeldedMesh};
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

fn add_noise(w: &mut WeldedMesh) {
    let mut s = 1u32;
    for v in &mut w.positions {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        let d = (f64::from(s >> 16) / 65535.0 - 0.5) * 0.04;
        *v = (*v as f64 + d) as f32;
    }
}

fn export_ascii_stl(dir: &Path, name: &str, m: &WeldedMesh) {
    let mut out = String::with_capacity(m.indices.len() * 64);
    let _ = writeln!(out, "solid {name}");
    for tri in m.indices.chunks_exact(3) {
        let _ = writeln!(out, "  facet normal 0 0 0");
        let _ = writeln!(out, "    outer loop");
        for &vi in tri {
            let k = vi as usize * 3;
            let _ = writeln!(out, "      vertex {} {} {}", m.positions[k], m.positions[k + 1], m.positions[k + 2]);
        }
        let _ = writeln!(out, "    endloop");
        let _ = writeln!(out, "  endfacet");
    }
    let _ = writeln!(out, "endsolid {name}");
    std::fs::write(dir.join(format!("{name}.stl")), out).unwrap();
}

fn find_circle_edge_at_z(mesh: &geom::DisplayMesh, z_target: f32) -> u32 {
    mesh.edge_ranges
        .iter()
        .enumerate()
        .find(|(_, er)| {
            if er.count <= 4 {
                return false;
            }
            let mut all_on_z = true;
            for si in er.start..(er.start + er.count) {
                let k = si as usize * 6;
                if k + 5 >= mesh.edges.len() {
                    return false;
                }
                let r1 = (mesh.edges[k] * mesh.edges[k] + mesh.edges[k + 1] * mesh.edges[k + 1]).sqrt();
                let r2 = (mesh.edges[k + 3] * mesh.edges[k + 3] + mesh.edges[k + 4] * mesh.edges[k + 4]).sqrt();
                if (mesh.edges[k + 2] - z_target).abs() > 1e-2 || (mesh.edges[k + 5] - z_target).abs() > 1e-2 || r1 > 8.0 || r2 > 8.0 {
                    all_on_z = false;
                    break;
                }
            }
            all_on_z
        })
        .map(|(i, _)| i as u32)
        .expect("找不到 z=6 圓邊")
}

fn build_samples(k: &mut OcctManifoldKernel) -> Vec<(&'static str, Geom)> {
    let dimple = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 8.0)]), ID)],
            vec![(prim(PrimKind::Sphere, &[("r", 10.0)]), shift(0.0, 0.0, 5.0))],
        ],
    );

    let box30 = prim(PrimKind::Box, &[("w", 30.0), ("d", 20.0), ("h", 10.0)]);
    let box30_mesh = k.mesh(&box30).unwrap().mesh;
    assert!(!box30_mesh.edge_ranges.is_empty());
    let box_filleted = Geom::Fillet { native_ids: false, base: Box::new(box30.clone()), edges: vec![0], r: 2.0 };

    let boss_base = combine(
        BoolOp::Union,
        vec![vec![
            (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 6.0)]), ID),
            (prim(PrimKind::Cylinder, &[("r", 6.0), ("h", 8.0)]), shift(0.0, 0.0, 6.0)),
        ]],
    );
    let boss_mesh = k.mesh(&boss_base).unwrap().mesh;
    let boss_edge = find_circle_edge_at_z(&boss_mesh, 6.0);
    let boss_fillet = Geom::Fillet {
        native_ids: boss_base.is_reordered(),
        base: Box::new(boss_base),
        edges: vec![boss_edge],
        r: 2.0,
    };

    let mut noisy_cyl_w = weld_mesh(&k.export_stl(&[(ID, prim(PrimKind::Cylinder, &[("r", 10.0), ("h", 20.0)]))], 0.05).unwrap(), 1e-4);
    add_noise(&mut noisy_cyl_w);

    let mut noisy_box_w = weld_mesh(&k.export_stl(&[(ID, box30.clone())], 0.05).unwrap(), 1e-4);
    add_noise(&mut noisy_box_w);

    let mut open_box_w = weld_mesh(&k.export_stl(&[(ID, box30.clone())], 0.05).unwrap(), 1e-4);
    open_box_w.indices.drain(..3);

    let two_bodies_tris = k
        .export_stl(
            &[
                (ID, prim(PrimKind::Box, &[("w", 10.0), ("d", 10.0), ("h", 10.0)])),
                (shift(20.0, 0.0, 0.0), prim(PrimKind::Box, &[("w", 10.0), ("d", 10.0), ("h", 10.0)])),
            ],
            0.05,
        )
        .unwrap();

    vec![
        ("sphere", tessellate(k, prim(PrimKind::Sphere, &[("r", 10.0)]), ID, 0.05)),
        ("torus", tessellate(k, prim(PrimKind::Torus, &[]), ID, 0.05)),
        ("cone_pointed", tessellate(k, prim(PrimKind::Cone, &[("r1", 10.0), ("r2", 0.0), ("h", 20.0)]), ID, 0.05)),
        ("cone_frustum", tessellate(k, prim(PrimKind::Cone, &[("r1", 10.0), ("r2", 5.0), ("h", 15.0)]), ID, 0.05)),
        (
            "plate_countersink_big",
            tessellate(
                k,
                combine(
                    BoolOp::Cut,
                    vec![
                        vec![(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 8.0)]), ID)],
                        vec![
                            (prim(PrimKind::Cylinder, &[("r", 3.0), ("h", 12.0)]), shift(-10.0, 0.0, -2.0)),
                            (prim(PrimKind::Cone, &[("r1", 3.0), ("r2", 7.0), ("h", 4.0)]), shift(-10.0, 0.0, 5.0)),
                            (prim(PrimKind::Cylinder, &[("r", 3.0), ("h", 12.0)]), shift(10.0, 0.0, -2.0)),
                            (prim(PrimKind::Cone, &[("r1", 3.0), ("r2", 7.0), ("h", 4.0)]), shift(10.0, 0.0, 5.0)),
                        ],
                    ],
                ),
                ID,
                0.05,
            ),
        ),
        (
            "plate_countersink_small",
            tessellate(
                k,
                combine(
                    BoolOp::Cut,
                    vec![
                        vec![(prim(PrimKind::Box, &[("w", 80.0), ("d", 60.0), ("h", 8.0)]), ID)],
                        vec![
                            (prim(PrimKind::Cylinder, &[("r", 2.0), ("h", 12.0)]), shift(0.0, 0.0, -2.0)),
                            (prim(PrimKind::Cone, &[("r1", 2.0), ("r2", 4.0), ("h", 2.0)]), shift(0.0, 0.0, 7.0)),
                        ],
                    ],
                ),
                ID,
                0.05,
            ),
        ),
        ("plate_dimple", tessellate(k, dimple.clone(), ID, 0.05)),
        (
            "plate_dome",
            tessellate(
                k,
                combine(
                    BoolOp::Union,
                    vec![vec![
                        (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 10.0)]), ID),
                        (prim(PrimKind::Sphere, &[("r", 8.0)]), shift(0.0, 0.0, 2.0)),
                    ]],
                ),
                ID,
                0.05,
            ),
        ),
        ("box_filleted", tessellate(k, box_filleted, ID, 0.05)),
        (
            "box_slant_cut",
            tessellate(
                k,
                combine(
                    BoolOp::Cut,
                    vec![
                        vec![(box30, ID)],
                        vec![(prim(PrimKind::Box, &[("w", 20.0), ("d", 30.0), ("h", 30.0)]), place([10.0, 0.0, -5.0], [0.0, 1.0, 0.0], 30.0))],
                    ],
                ),
                ID,
                0.05,
            ),
        ),
        (
            "multi_level",
            tessellate(
                k,
                combine(
                    BoolOp::Cut,
                    vec![
                        vec![
                            (prim(PrimKind::Box, &[("w", 30.0), ("d", 20.0), ("h", 10.0)]), ID),
                            (prim(PrimKind::Cylinder, &[("r", 4.0), ("h", 8.0)]), shift(7.0, 3.0, 10.0)),
                        ],
                        vec![(prim(PrimKind::Box, &[("w", 8.0), ("d", 8.0), ("h", 6.0)]), shift(-8.0, -6.0, 6.0))],
                    ],
                ),
                ID,
                0.05,
            ),
        ),
        ("two_bodies", mesh_geom(&weld_mesh(&two_bodies_tris, 1e-4))),
        ("noisy_cylinder", mesh_geom(&noisy_cyl_w)),
        ("noisy_box", mesh_geom(&noisy_box_w)),
        ("fine_sphere_plate", tessellate(k, dimple, ID, 0.002)),
        ("open_box", mesh_geom(&open_box_w)),
        ("boss_fillet", tessellate(k, boss_fillet, ID, 0.05)),
    ]
}

#[test]
#[ignore]
fn inventory() {
    let mut k = OcctManifoldKernel::new();
    let export_dir = std::env::var_os("D123_EXPORT_SAMPLES").map(std::path::PathBuf::from);
    if let Some(dir) = &export_dir {
        std::fs::create_dir_all(dir).unwrap();
    }

    let samples = build_samples(&mut k);
    for (idx, (name, source)) in samples.iter().enumerate() {
        let Geom::Mesh { data, .. } = source else { unreachable!() };
        let welded = decode_mesh_b64(data).unwrap();
        let tris = welded.indices.len() / 3;
        if let Some(dir) = &export_dir {
            export_ascii_stl(dir, name, &welded);
        }
        let t0 = Instant::now();
        match convert_mesh(&mut k, source, SMART_MODE) {
            Ok(c) => {
                let sec = t0.elapsed().as_secs_f64();
                let kind = c.recognized.map_or_else(|| "None".to_owned(), |r| format!("{:?}", r.kind));
                let max_d = max_vertex_distance(&welded, &c.mesh.mesh).map_or_else(|| "None".to_owned(), |d| format!("{d:.4}"));
                eprintln!(
                    "#{:02} {name} | tris={tris} | rec={kind} | faces={} solids={} planes={} cyls={} | vol_err={:.4} | max_dist={max_d} | rejected={:?} | {sec:.3}s",
                    idx + 1,
                    c.faces,
                    c.solids,
                    c.planes,
                    c.cylinders,
                    c.volume_error(),
                    c.rejected,
                );
            }
            Err(e) => {
                let sec = t0.elapsed().as_secs_f64();
                eprintln!("#{:02} {name} | tris={tris} | ERR={e} | {sec:.3}s", idx + 1);
            }
        }
    }
}
