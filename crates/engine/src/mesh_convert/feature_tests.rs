//! P5-02 網格特徵辨識補強測試：球、圓環、尖錐整件旋轉體；沉頭孔板不再被擠出吃掉。

use super::recognize_tests::{combine, mesh_geom, prim, shift, tessellate, ID};
use super::*;
use geom::recognize::RebuildKind;
use geom::stl::weld_mesh;
use geom::{BoolOp, PrimKind};

fn assert_revolve(c: &Converted) {
    let r = c.recognized.unwrap_or_else(|| panic!("沒有辨識成功：{:?}", c.rejected));
    assert_eq!(r.kind, RebuildKind::Revolve, "{:?}", c.rejected);
    assert_eq!(c.solids, 1);
    assert!(c.faces <= 4, "面數 {}", c.faces);
    assert!(c.volume_error() < 0.01, "體積誤差 {}", c.volume_error());
}

#[test]
fn sphere_is_rebuilt_as_a_revolve() {
    let mut k = OcctManifoldKernel::new();
    let source = tessellate(&mut k, prim(PrimKind::Sphere, &[("r", 10.0)]), ID, 0.05);
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert_revolve(&c);
}

#[test]
fn torus_is_rebuilt_as_a_revolve() {
    let mut k = OcctManifoldKernel::new();
    let source = tessellate(&mut k, prim(PrimKind::Torus, &[]), ID, 0.05);
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert_revolve(&c);
}

#[test]
fn pointed_cone_is_rebuilt_as_a_revolve() {
    let mut k = OcctManifoldKernel::new();
    let source = tessellate(&mut k, prim(PrimKind::Cone, &[("r1", 10.0), ("r2", 0.0), ("h", 20.0)]), ID, 0.05);
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert_revolve(&c);
}

#[test]
fn countersunk_plate_is_not_a_plain_extrusion() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 80.0), ("d", 60.0), ("h", 8.0)]), ID)],
            vec![
                (prim(PrimKind::Cylinder, &[("r", 2.0), ("h", 12.0)]), shift(0.0, 0.0, -2.0)),
                (prim(PrimKind::Cone, &[("r1", 2.0), ("r2", 4.0), ("h", 2.0)]), shift(0.0, 0.0, 7.0)),
            ],
        ],
    );
    let source = tessellate(&mut k, part, ID, 0.05);
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert!(c.recognized.is_none_or(|r| r.kind != RebuildKind::Extrude), "不應認成擠出：{:?}", c.recognized);
}

#[test]
fn one_bad_cylinder_does_not_drop_the_others() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![
                (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 8.0)]), ID),
                (prim(PrimKind::Cylinder, &[("r", 5.0), ("h", 12.0)]), shift(10.0, 0.0, 8.0)),
            ],
            vec![
                (prim(PrimKind::Cylinder, &[("r", 3.0), ("h", 12.0)]), shift(-10.0, 0.0, -2.0)),
                (prim(PrimKind::Box, &[("w", 20.0), ("d", 20.0), ("h", 20.0)]), super::recognize_tests::place([10.0, 0.0, 15.0], [0.0, 1.0, 0.0], 30.0)),
            ],
        ],
    );
    let source = tessellate(&mut k, part, ID, 0.05);
    let Geom::Mesh { data, .. } = &source else { unreachable!() };
    let welded = decode_mesh_b64(data).unwrap();
    let (r, _others) = k.mesh_to_step_hinted(&welded, 2).unwrap();
    eprintln!("SLANT BOSS AFTER: faces={} solids={} planes={} cylinders={}", r.faces, r.solids, r.planes, r.cylinders);
    assert!(r.cylinders >= 1, "應至少保留通孔圓柱：faces={} cyls={}", r.faces, r.cylinders);
}

#[test]
fn empty_hints_match_the_old_conversion() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![
                (prim(PrimKind::Box, &[("w", 30.0), ("d", 20.0), ("h", 10.0)]), ID),
                (prim(PrimKind::Cylinder, &[("r", 4.0), ("h", 8.0)]), shift(7.0, 3.0, 10.0)),
            ],
            vec![(prim(PrimKind::Box, &[("w", 8.0), ("d", 8.0), ("h", 6.0)]), shift(-8.0, -6.0, 6.0))],
        ],
    );
    let source = tessellate(&mut k, part, ID, 0.05);
    let Geom::Mesh { data, .. } = &source else { unreachable!() };
    let welded = decode_mesh_b64(data).unwrap();
    let filled = geom::stl::fill_small_holes(&welded).mesh;
    let (s_old, p_old, c_old) = cadrum::d123::Shape::mesh_solid(&welded.positions, &welded.indices, &filled.indices, 2).unwrap();
    let (s_new, p_new, c_new, o_new) = cadrum::d123::Shape::mesh_solid_hinted(&welded.positions, &welded.indices, &filled.indices, 2, &[], &[]).unwrap();
    assert_eq!((s_old.face_count(), p_old, c_old), (s_new.face_count(), p_new, c_new));
    assert_eq!(o_new, 0);
}

/// P5R-15 實驗（手動執行）：卡片的三個樣本在模式 2 本來就是最少面數，量不出「面數減半」。
/// 改用真正有「圓角轉角球面」與「斜切圓柱」的零件，記錄模式 1（只合併共面）與模式 2 的面數、曲面數、體積誤差與時間。
/// `cargo test -p drawing123d-engine p5r15_experiment --locked --offline -- --ignored --nocapture`
#[test]
#[ignore]
fn p5r15_experiment() {
    let mut k = OcctManifoldKernel::new();
    let rounded = |r: f64| Geom::Fillet {
        native_ids: false,
        base: Box::new(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 20.0)])),
        edges: (0..12).collect(),
        r,
    };
    let slanted = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Cylinder, &[("r", 10.0), ("h", 30.0)]), ID)],
            vec![(prim(PrimKind::Box, &[("w", 40.0), ("d", 40.0), ("h", 20.0)]), super::recognize_tests::place([0.0, 0.0, 30.0], [0.0, 1.0, 0.0], 30.0))],
        ],
    );
    let samples: Vec<(&str, Geom)> = vec![("rounded_box_r3", rounded(3.0)), ("rounded_box_r6", rounded(6.0)), ("cylinder_slant_cut", slanted)];
    for (name, geom) in samples {
        let source = tessellate(&mut k, geom, ID, 0.05);
        let Geom::Mesh { data, .. } = &source else { unreachable!() };
        let welded = decode_mesh_b64(data).unwrap();
        for mode in [1u32, 2] {
            let t0 = std::time::Instant::now();
            match k.mesh_to_step_hinted(&welded, mode) {
                Ok((r, others)) => {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let imported = Geom::Imported { format: "step".into(), data: r.step_text.clone(), hash: geom::hash_text(&r.step_text), name: None, part: None };
                    let out = k.mesh(&imported).unwrap();
                    let vol_err = (out.mesh.volume - r.volume).abs() / r.volume.max(1e-9);
                    println!("P5R15 {name} 模式{mode}: tris={} faces={} solids={} planes={} cyls={} others={others} volerr={vol_err:.5} {ms:.0}ms", welded.indices.len() / 3, r.faces, r.solids, r.planes, r.cylinders);
                }
                Err(e) => println!("P5R15 {name} 模式{mode}: 失敗 {e}"),
            }
        }
    }
}

/// P5R-15 診斷（手動執行）：圓角方塊的 Rust 分區到底辨識出哪些曲面。
#[test]
#[ignore]
fn p5r15_segments() {
    let mut k = OcctManifoldKernel::new();
    let rounded = Geom::Fillet {
        native_ids: false,
        base: Box::new(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 20.0)])),
        edges: (0..12).collect(),
        r: 3.0,
    };
    let source = tessellate(&mut k, rounded, ID, 0.05);
    let Geom::Mesh { data, .. } = &source else { unreachable!() };
    let welded = decode_mesh_b64(data).unwrap();
    let filled = geom::stl::fill_small_holes(&welded).mesh;
    let comps = geom::recognize::curved_candidates(&filled);
    let diag = {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in filled.positions.chunks_exact(3) {
            for c in 0..3 {
                lo[c] = lo[c].min(f64::from(p[c]));
                hi[c] = hi[c].max(f64::from(p[c]));
            }
        }
        (0..3).map(|c| (hi[c] - lo[c]).powi(2)).sum::<f64>().sqrt()
    };
    let opts = meshfit::SegmentOptions::for_diagonal(diag);
    let seg = meshfit::segment(&filled.positions, &filled.indices, &comps, &opts).unwrap();
    let curved_tris = comps.iter().filter(|&&c| c >= 0).count();
    println!("P5R15SEG 三角形 {} 曲面候選三角形 {curved_tris} 分區曲面 {}", comps.len(), seg.surfaces.len());
    for (i, s) in seg.surfaces.iter().enumerate() {
        println!("P5R15SEG 曲面 {i}: {:?} 三角形 {}", s.primitive, s.triangles);
    }
    let labeled = seg.labels.iter().filter(|&&l| l >= 0).count();
    println!("P5R15SEG 有標號的三角形 {labeled}");
}

/// P5R-14 比較用的樣本：有圓柱或其他解析曲面的 CAD 類零件。球、圓環、有機網格是上千個面，
/// 除錯模式下轉 STEP 要幾分鐘，而且它們不走圓柱的參數直送（只有圓柱採用 Rust 參數），所以不放進一般測試。
const PRIM_SAMPLES: [&str; 14] = [
    "boss_fillet",
    "box_filleted",
    "box_hole_40x40x10_d10",
    "cone_r20_r5_h40",
    "cylinder_r20_h40",
    "fillet_box_40x30x20_r5",
    "large_cylinder_r200_h800",
    "multi_level",
    "noisy_cylinder",
    "plate_countersink_big",
    "plate_countersink_small",
    "sphere_on_cylinder_r20",
    "stepped_shaft",
    "two_bodies",
];

fn load_sample(name: &str) -> WeldedMesh {
    let path = std::path::PathBuf::from(format!("{}/../../tests/fixtures/mesh-samples/{name}.stl", env!("CARGO_MANIFEST_DIR")));
    weld_mesh(&geom::stl::parse_stl_any(&std::fs::read(&path).unwrap_or_else(|e| panic!("{name}：{e}"))).unwrap(), 1e-4)
}

/// STEP 文字裡第一個圓柱面的半徑。
fn step_cylinder_radius(step: &str) -> Option<f64> {
    let at = step.find("CYLINDRICAL_SURFACE(")?;
    let body = &step[at..step[at..].find(';')? + at];
    body.rsplit(',').next()?.trim().trim_end_matches(')').trim().parse().ok()
}

/// P5R-14：送 Rust 擬合參數與不送（C++ 自己擬合）的結果要一致，體積誤差不能變大。
#[test]
fn prims_match_cpp_fit() {
    let mut k = OcctManifoldKernel::new();
    let mut problems = Vec::new();
    let mut compared = 0;
    for name in PRIM_SAMPLES {
        let welded = load_sample(name);
        let mut run = |send: bool| -> Option<(u32, u32, u32, u32, f64)> {
            let (r, others) = k.mesh_to_step_hinted_with(&welded, 2, send).ok()?;
            let imported = Geom::Imported { format: "step".into(), data: r.step_text.clone(), hash: geom::hash_text(&r.step_text), name: None, part: None };
            let out = k.mesh(&imported).ok()?;
            Some((r.faces, r.planes, r.cylinders, others, (out.mesh.volume - r.volume).abs() / r.volume.max(1e-9)))
        };
        let (without, with) = (run(false), run(true));
        match (without, with) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                compared += 1;
                println!("PRIMS {name}: 不送 faces={} planes={} cyls={} others={} volerr={:.5} | 送 faces={} planes={} cyls={} others={} volerr={:.5}", a.0, a.1, a.2, a.3, a.4, b.0, b.1, b.2, b.3, b.4);
                if (a.0, a.1, a.2, a.3) != (b.0, b.1, b.2, b.3) {
                    problems.push(format!("{name}：面數／曲面數不同 {:?} → {:?}", (a.0, a.1, a.2, a.3), (b.0, b.1, b.2, b.3)));
                }
                if b.4 > a.4 + 1e-4 {
                    problems.push(format!("{name}：體積誤差變大 {:.5} → {:.5}", a.4, b.4));
                }
            }
            _ => problems.push(format!("{name}：只有一邊轉換成功（不送 {} 、送 {}）", without.is_some(), with.is_some())),
        }
    }
    assert_eq!(compared, PRIM_SAMPLES.len(), "每個樣本都該能兩種方式轉換");
    assert!(problems.is_empty(), "送參數後的差異：\n{}", problems.join("\n"));
}

/// 證明 C++ 真的採用 Rust 送來的圓柱參數（而不是默默退回自己擬合）：
/// 把半徑加 0.01 後，STEP 裡的圓柱半徑跟著變成 Rust 半徑 + 0.01；不送參數時是 C++ 自己擬合的值。
#[test]
fn cpp_uses_the_rust_cylinder_parameters() {
    let welded = load_sample("cylinder_r20_h40");
    let filled = geom::stl::fill_small_holes(&welded).mesh;
    let (hints, mut prims) = crate::mesh_hint::hints_for(&filled);
    let at = (0..prims.len() / 11).find(|&i| prims[i * 11] == 1.0).expect("應辨識出圓柱");
    let rust_r = prims[at * 11 + 7];
    let radius_in_step = |prims: &[f64]| {
        let (shape, _, cyls, _) =
            cadrum::d123::Shape::mesh_solid_hinted(&welded.positions, &welded.indices, &filled.indices, 2, &hints, prims).unwrap();
        assert_eq!(cyls, 1);
        let text = String::from_utf8(crate::direct::write_step(&shape).unwrap()).unwrap();
        step_cylinder_radius(&text).expect("STEP 裡找不到圓柱面")
    };
    let as_sent = radius_in_step(&prims);
    prims[at * 11 + 7] = rust_r + 0.01;
    let shifted = radius_in_step(&prims);
    let cpp_own = radius_in_step(&[]);
    println!("Rust 半徑 {rust_r:.9}；STEP 半徑：照送 {as_sent:.9}、加 0.01 後 {shifted:.9}、不送 {cpp_own:.9}");
    assert!((as_sent - rust_r).abs() < 1e-6, "照送的半徑應等於 Rust 半徑：{as_sent} vs {rust_r}");
    assert!((shifted - (rust_r + 0.01)).abs() < 1e-6, "改了參數，STEP 半徑應跟著變：{shifted}");
}

/// 送來的參數不合理（半徑差太多，通不過頂點距離驗證）時，C++ 退回自己擬合，結果和不送一樣。
#[test]
fn bad_cylinder_parameters_fall_back_to_cpp_fit() {
    let welded = load_sample("cylinder_r20_h40");
    let filled = geom::stl::fill_small_holes(&welded).mesh;
    let (hints, mut prims) = crate::mesh_hint::hints_for(&filled);
    let at = (0..prims.len() / 11).find(|&i| prims[i * 11] == 1.0).expect("應辨識出圓柱");
    prims[at * 11 + 7] *= 2.0;
    let radius_in_step = |prims: &[f64]| {
        let (shape, _, cyls, _) =
            cadrum::d123::Shape::mesh_solid_hinted(&welded.positions, &welded.indices, &filled.indices, 2, &hints, prims).unwrap();
        assert_eq!(cyls, 1, "退回自己擬合後仍應有圓柱");
        let text = String::from_utf8(crate::direct::write_step(&shape).unwrap()).unwrap();
        step_cylinder_radius(&text).expect("STEP 裡找不到圓柱面")
    };
    let (bad, own) = (radius_in_step(&prims), radius_in_step(&[]));
    assert!((bad - own).abs() < 1e-9, "不合理的參數應被丟掉：{bad} vs {own}");
}

fn check_hinted_sample(k: &mut OcctManifoldKernel, label: &str, geom: Geom, m: [f64; 16], max_faces: u32, max_vol_err: f64, expected_others: u32) {
    let source = tessellate(k, geom, m, 0.05);
    let Geom::Mesh { data, .. } = &source else { unreachable!() };
    let welded = decode_mesh_b64(data).unwrap();
    let (r, others) = k.mesh_to_step_hinted(&welded, 2).unwrap();
    let imported = Geom::Imported { format: "step".into(), data: r.step_text.clone(), hash: geom::hash_text(&r.step_text), name: None, part: None };
    let out = k.mesh(&imported).unwrap();
    let vol_err = (out.mesh.volume - r.volume).abs() / r.volume.max(1e-9);
    let max_d = geom::recognize::max_vertex_distance(&welded, &out.mesh).unwrap_or(f64::INFINITY);
    eprintln!(
        "HINTED {label}: faces={} solids={} planes={} cyls={} others={others} vol_err={vol_err:.6} max_dist={max_d:.4}",
        r.faces, r.solids, r.planes, r.cylinders
    );
    assert_eq!(r.solids, 1, "{label} 實體數 {}", r.solids);
    assert!(r.faces <= max_faces, "{label} 面數 {} > {max_faces}", r.faces);
    assert!(vol_err < max_vol_err, "{label} 體積誤差 {vol_err}");
    assert_eq!(others, expected_others, "{label} 其他曲面 {others} != {expected_others}");
}

#[test]
fn plate_countersink_big_rebuilds_cones() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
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
    );
    check_hinted_sample(&mut k, "plate_countersink_big", part, ID, 12, 0.003, 2);
}

#[test]
fn plate_countersink_small_rebuilds_cone() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 80.0), ("d", 60.0), ("h", 8.0)]), ID)],
            vec![
                (prim(PrimKind::Cylinder, &[("r", 2.0), ("h", 12.0)]), shift(0.0, 0.0, -2.0)),
                (prim(PrimKind::Cone, &[("r1", 2.0), ("r2", 4.0), ("h", 2.0)]), shift(0.0, 0.0, 7.0)),
            ],
        ],
    );
    check_hinted_sample(&mut k, "plate_countersink_small", part, ID, 10, 0.003, 1);
}

#[test]
fn tilted_plate_countersink_big_rebuilds_cones() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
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
    );
    let m = super::recognize_tests::place([15.0, -8.0, 3.0], [1.0, 1.0, 0.0], 35.0);
    check_hinted_sample(&mut k, "tilted_plate_countersink_big", part, m, 12, 0.003, 2);
}

#[test]
fn chamfered_boss_plate_rebuilds_cone() {
    let mut k = OcctManifoldKernel::new();
    let boss_base = combine(
        BoolOp::Union,
        vec![vec![
            (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 6.0)]), ID),
            (prim(PrimKind::Cylinder, &[("r", 6.0), ("h", 8.0)]), shift(0.0, 0.0, 6.0)),
        ]],
    );
    let dm = k.mesh(&boss_base).unwrap().mesh;
    let top_edge = dm
        .edge_ranges
        .iter()
        .enumerate()
        .find(|(_, er)| {
            er.count > 4
                && (er.start..(er.start + er.count)).all(|si| {
                    let i = si as usize * 6;
                    (dm.edges[i + 2] - 14.0).abs() < 1e-2 && (dm.edges[i + 5] - 14.0).abs() < 1e-2
                })
        })
        .map(|(i, _)| i as u32)
        .expect("找不到 z=14 圓邊");
    let chamfered = Geom::Chamfer { native_ids: boss_base.is_reordered(), base: Box::new(boss_base), edges: vec![top_edge], d: 1.5 };
    check_hinted_sample(&mut k, "chamfered_boss_plate", chamfered, ID, 12, 0.003, 1);
}

#[test]
fn plate_dimple_rebuilds_sphere() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 8.0)]), ID)],
            vec![(prim(PrimKind::Sphere, &[("r", 10.0)]), shift(0.0, 0.0, 5.0))],
        ],
    );
    check_hinted_sample(&mut k, "plate_dimple", part, ID, 8, 0.005, 1);
}

#[test]
fn plate_dome_rebuilds_sphere() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Union,
        vec![vec![
            (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 10.0)]), ID),
            (prim(PrimKind::Sphere, &[("r", 8.0)]), shift(0.0, 0.0, 2.0)),
        ]],
    );
    check_hinted_sample(&mut k, "plate_dome", part, ID, 9, 0.005, 1);
}

#[test]
fn boss_fillet_rebuilds_torus() {
    let mut k = OcctManifoldKernel::new();
    let boss_base = combine(
        BoolOp::Union,
        vec![vec![
            (prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 6.0)]), ID),
            (prim(PrimKind::Cylinder, &[("r", 6.0), ("h", 8.0)]), shift(0.0, 0.0, 6.0)),
        ]],
    );
    let dm = k.mesh(&boss_base).unwrap().mesh;
    let root_edge = dm
        .edge_ranges
        .iter()
        .enumerate()
        .find(|(_, er)| {
            er.count > 4
                && (er.start..(er.start + er.count)).all(|si| {
                    let i = si as usize * 6;
                    let r1 = (dm.edges[i] * dm.edges[i] + dm.edges[i + 1] * dm.edges[i + 1]).sqrt();
                    let r2 = (dm.edges[i + 3] * dm.edges[i + 3] + dm.edges[i + 4] * dm.edges[i + 4]).sqrt();
                    (dm.edges[i + 2] - 6.0).abs() < 1e-2 && (dm.edges[i + 5] - 6.0).abs() < 1e-2 && r1 < 8.0 && r2 < 8.0
                })
        })
        .map(|(i, _)| i as u32)
        .expect("找不到 z=6 圓邊");
    let filleted = Geom::Fillet { native_ids: boss_base.is_reordered(), base: Box::new(boss_base), edges: vec![root_edge], r: 2.0 };
    check_hinted_sample(&mut k, "boss_fillet", filleted, ID, 12, 0.005, 1);
}

/// 96 段、半徑 20、高 40 的圓柱，頂點與三角形順序和 `tests/fixtures` 的 cylinder_r20_h40 相同：
/// 偵測元件的分區結果和順序有關，換個排列就重現不出問題。
fn segmented_cylinder() -> Vec<f32> {
    let n = 96;
    let rim = |i: usize, z: f64| -> [f32; 3] {
        let th = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        [(20.0 * th.cos()) as f32, (20.0 * th.sin()) as f32, z as f32]
    };
    let mut soup = Vec::new();
    for i in 0..n {
        let (b0, b1, t0, t1) = (rim(i, 0.0), rim(i + 1, 0.0), rim(i, 40.0), rim(i + 1, 40.0));
        for tri in [[[0.0, 0.0, 0.0], b1, b0], [b0, b1, t1], [b0, t1, t0], [t0, t1, [0.0, 0.0, 40.0]]] {
            soup.extend(tri.concat());
        }
    }
    soup
}

fn box_soup(at: [f32; 3], size: [f32; 3]) -> Vec<f32> {
    let v = |i: usize| -> [f32; 3] { std::array::from_fn(|c| at[c] + if i >> c & 1 == 1 { size[c] } else { 0.0 }) };
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    quads.iter().flat_map(|&[a, b, c, d]| [v(a), v(b), v(c), v(a), v(c), v(d)].concat()).collect()
}

#[test]
fn merge_coplanar_keeps_cylinder_strips_whole() {
    let mut k = OcctManifoldKernel::new();
    let source = mesh_geom(&weld_mesh(&segmented_cylinder(), 1e-4));
    let c = convert_mesh(&mut k, &source, 1).unwrap();
    // 96 條長方形側面加上下兩個蓋
    assert_eq!((c.faces, c.solids), (98, 1));
}

#[test]
fn detector_hints_do_not_split_a_whole_cylinder() {
    let mut k = OcctManifoldKernel::new();
    let source = mesh_geom(&weld_mesh(&segmented_cylinder(), 1e-4));
    let c = convert_mesh(&mut k, &source, NATIVE_MODE).unwrap();
    assert_eq!((c.faces, c.solids, c.cylinders), (3, 1, 1));
}

#[test]
fn smart_mode_keeps_cylinder_analytic_beside_another_body() {
    let mut k = OcctManifoldKernel::new();
    let mut soup = segmented_cylinder();
    soup.extend(box_soup([25.0, 0.0, 0.0], [4.0, 3.0, 2.0]));
    let source = mesh_geom(&weld_mesh(&soup, 1e-4));
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert!(c.recognized.is_none());
    assert_eq!((c.faces, c.solids, c.cylinders), (9, 2, 1));
}

#[test]
fn convert_mesh_reports_curved_count_when_hinted() {
    let mut k = OcctManifoldKernel::new();
    // 智慧重建成功時 curved 應為 0
    let sph = tessellate(&mut k, prim(PrimKind::Sphere, &[("r", 10.0)]), ID, 0.05);
    let sph_c = convert_mesh(&mut k, &sph, SMART_MODE).unwrap();
    assert!(sph_c.recognized.is_some());
    assert_eq!(sph_c.curved, 0);

    // 退回原生重建時，有 DLL 應還原 1 張球面且面數壓低；缺 DLL 時不應崩潰且 curved == 0
    let dimple = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 40.0), ("d", 30.0), ("h", 8.0)]), ID)],
            vec![(prim(PrimKind::Sphere, &[("r", 10.0)]), shift(0.0, 0.0, 5.0))],
        ],
    );
    let source = tessellate(&mut k, dimple, ID, 0.05);
    let c = convert_mesh(&mut k, &source, SMART_MODE).unwrap();
    assert!(c.recognized.is_none());
    assert_eq!(c.solids, 1);
    // 曲面分區已內建（meshfit），不再依賴外部元件，所以這裡一律檢查
    assert_eq!(c.curved, 1);
    assert!(c.faces <= 8, "預期 7～8 面，實測 {}", c.faces);
}

/// 分析用（手動）：比對外部的網格與同一零件的 STEP。路徑由環境變數給定。
#[test]
#[ignore]
fn analyze_external_pair() {
    let stl_path = std::env::var("D123_ANALYZE_STL").expect("需設定 D123_ANALYZE_STL");
    let step_path = std::env::var("D123_ANALYZE_STEP").expect("需設定 D123_ANALYZE_STEP");
    let out_dir = std::env::var("D123_ANALYZE_OUT").expect("需設定 D123_ANALYZE_OUT");
    let mut k = OcctManifoldKernel::new();
    let welded = weld_mesh(&geom::stl::parse_stl_any(&std::fs::read(&stl_path).unwrap()).unwrap(), 1e-4);
    println!("ANALYZE stl: welded verts {} tris {}", welded.positions.len() / 3, welded.indices.len() / 3);
    let text = String::from_utf8_lossy(&std::fs::read(&step_path).unwrap()).into_owned();
    let imported = Geom::Imported { format: "step".into(), data: text.clone(), hash: geom::hash_text(&text), name: None, part: None };
    let refm = k.mesh(&imported).unwrap();
    println!("ANALYZE ref-step-mesh: tris {} volume {:.3}", refm.mesh.indices.len() / 3, refm.mesh.volume);
    for mode in [1u32, 2] {
        let t0 = std::time::Instant::now();
        let (r, others) = k.mesh_to_step_hinted(&welded, mode).unwrap();
        let ms = t0.elapsed().as_millis();
        println!("ANALYZE mode {mode}: faces {} solids {} planes {} cylinders {} others {} volume {:.3} ms {ms}", r.faces, r.solids, r.planes, r.cylinders, others, r.volume);
        std::fs::write(format!("{out_dir}/analyze_mode{mode}.step"), &r.step_text).unwrap();
    }
}
/// 分析用（手動）：和 app 相同，先經過 `prepare_mesh`，再比較直接送進核心的結果。
#[test]
#[ignore]
fn analyze_external_prepared() {
    let stl_path = std::env::var("D123_ANALYZE_STL").expect("需設定 D123_ANALYZE_STL");
    let out_dir = std::env::var("D123_ANALYZE_OUT").expect("需設定 D123_ANALYZE_OUT");
    let mut k = OcctManifoldKernel::new();
    let welded = weld_mesh(&geom::stl::parse_stl_any(&std::fs::read(&stl_path).unwrap()).unwrap(), 1e-4);
    let t0 = std::time::Instant::now();
    let prep = prepare_mesh(&mut k, &welded).unwrap();
    println!("ANALYZEP prepare: removed_slivers {} open {} non_manifold {} repaired {} tris {} ms {}", prep.stats.removed_slivers, prep.stats.open_edges, prep.stats.non_manifold_edges, prep.repaired, prep.mesh.indices.len() / 3, t0.elapsed().as_millis());
    for mode in [1u32, 2] {
        let t1 = std::time::Instant::now();
        let (r, others) = k.mesh_to_step_hinted(&prep.mesh, mode).unwrap();
        let ms = t1.elapsed().as_millis();
        println!("ANALYZEP mode {mode}: faces {} solids {} planes {} cylinders {} others {} volume {:.3} ms {ms}", r.faces, r.solids, r.planes, r.cylinders, others, r.volume);
        std::fs::write(format!("{out_dir}/analyzep_mode{mode}.step"), &r.step_text).unwrap();
    }
}