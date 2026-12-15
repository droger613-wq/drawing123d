//! 智慧特徵辨識的端到端測試（案例同 V16 `tests/meshRecognize.test.ts`）。

use super::*;
use geom::recognize::RebuildKind;
use geom::SketchEntity;
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{encode_mesh_b64, BoolOp, Operand, PrimKind, ProfileRef};

pub(super) const ID: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// 繞 `axis` 旋轉 `deg` 度後平移到 `at`（column-major）。
pub(super) fn place(at: [f64; 3], axis: [f64; 3], deg: f64) -> [f64; 16] {
    let l = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
    let [x, y, z] = axis.map(|v| v / l);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0.0,
        t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0.0,
        t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0.0,
        at[0], at[1], at[2], 1.0,
    ]
}

pub(super) fn shift(x: f64, y: f64, z: f64) -> [f64; 16] {
    place([x, y, z], [0.0, 0.0, 1.0], 0.0)
}

pub(super) fn prim(kind: PrimKind, values: &[(&str, f64)]) -> Geom {
    let mut params = kind.default_params();
    for (k, v) in values {
        params.insert((*k).to_owned(), *v);
    }
    Geom::Prim { kind, params }
}

pub(super) fn combine(op: BoolOp, groups: Vec<Vec<(Geom, [f64; 16])>>) -> Geom {
    Geom::Bool { op, groups: groups.into_iter().map(|g| g.into_iter().map(|(geom, m)| Operand { geom, m }).collect()).collect() }
}

pub(super) fn mesh_geom(welded: &WeldedMesh) -> Geom {
    let data = encode_mesh_b64(welded);
    let hash = hash_text(&data);
    Geom::Mesh { data, hash, name: Some("m".into()), uv: None }
}

pub(super) fn tessellate(k: &mut OcctManifoldKernel, geom: Geom, m: [f64; 16], linear: f64) -> Geom {
    mesh_geom(&weld_mesh(&k.export_stl(&[(m, geom)], linear).unwrap(), 1e-4))
}

fn smart(k: &mut OcctManifoldKernel, source: &Geom) -> Converted {
    convert_mesh(k, source, SMART_MODE).unwrap()
}

fn assert_recognized(c: &Converted, kind: RebuildKind, max_faces: u32, max_volume_error: f64) {
    let r = c.recognized.unwrap_or_else(|| panic!("沒有辨識成功：{:?}", c.rejected));
    assert_eq!(r.kind, kind, "{:?}", c.rejected);
    assert_eq!(c.solids, 1);
    assert!(c.faces <= max_faces, "面數 {}", c.faces);
    assert!(c.volume_error() < max_volume_error, "體積誤差 {}", c.volume_error());
}

fn assert_same_bbox(k: &mut OcctManifoldKernel, source: &Geom, c: &Converted, limit: f64) {
    let a = k.mesh(source).unwrap().mesh.bbox;
    let b = &c.mesh.mesh.bbox;
    for i in 0..3 {
        assert!((a.min[i] - b.min[i]).abs() < limit && (a.max[i] - b.max[i]).abs() < limit, "{a:?} {b:?}");
    }
}

#[test]
fn tilted_stepped_cone_with_bore_is_rebuilt_as_a_revolve() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Cylinder, &[("r", 12.0), ("h", 15.0)]), ID), (prim(PrimKind::Cone, &[("r1", 12.0), ("r2", 6.0), ("h", 10.0)]), shift(0.0, 0.0, 15.0))],
            vec![(prim(PrimKind::Cylinder, &[("r", 4.0), ("h", 30.0)]), shift(0.0, 0.0, -2.0))],
        ],
    );
    let source = tessellate(&mut k, part, place([20.0, -15.0, 10.0], [1.0, 0.3, 0.0], 35.0), 0.03);
    let c = smart(&mut k, &source);
    assert_recognized(&c, RebuildKind::Revolve, 10, 0.01);
    assert_same_bbox(&mut k, &source, &c, 0.2);
}

#[test]
fn tilted_hex_bolt_is_rebuilt_as_a_threaded_fastener() {
    let mut k = OcctManifoldKernel::new();
    let bolt = combine(
        BoolOp::Union,
        vec![vec![
            (prim(PrimKind::Thread, &[("d", 12.0), ("pitch", 2.5), ("h", 22.0), ("clearance", 0.0), ("profile", 0.0), ("hand", 1.0), ("leadIn", 1.0)]), ID),
            (prim(PrimKind::Cylinder, &[("r", 4.4665), ("h", 5.5)]), shift(0.0, 0.0, 21.0)),
            (prim(PrimKind::Prism, &[("n", 6.0), ("r", 9.5), ("h", 6.0)]), shift(0.0, 0.0, 26.0)),
        ]],
    );
    let source = tessellate(&mut k, bolt, place([-10.0, 5.0, 0.0], [0.0, 1.0, 0.0], 25.0), 0.08);
    let c = smart(&mut k, &source);
    assert_recognized(&c, RebuildKind::Helical, 25, 0.025);
}

#[test]
fn tilted_star_plate_with_holes_is_rebuilt_as_an_extrusion() {
    let mut k = OcctManifoldKernel::new();
    let pts: Vec<[f64; 2]> = (0..16)
        .map(|i| {
            let (s, c) = (f64::from(i) * std::f64::consts::PI / 8.0).sin_cos();
            let r = if i % 2 == 0 { 18.0 } else { 13.0 };
            [r * c, r * s]
        })
        .collect();
    let entities = (0..16).map(|i| SketchEntity::Line { id: format!("l{i}"), a: pts[i], b: pts[(i + 1) % 16] }).collect();
    let plate = Geom::Extrude { profile: ProfileRef { entities, point: [0.0, 0.0] }, dist: 8.0, draft: 0.0 };
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(plate, ID)],
            vec![(prim(PrimKind::Cylinder, &[("r", 3.0), ("h", 12.0)]), shift(-5.0, 0.0, -2.0)), (prim(PrimKind::Cylinder, &[("r", 2.5), ("h", 12.0)]), shift(5.0, 0.0, -2.0))],
        ],
    );
    let source = tessellate(&mut k, part, place([5.0, 12.0, -3.0], [1.0, 1.0, 0.0], 30.0), 0.03);
    let c = smart(&mut k, &source);
    assert_recognized(&c, RebuildKind::Extrude, 24, 0.01);
    assert_same_bbox(&mut k, &source, &c, 0.2);
}

#[test]
fn multi_level_part_falls_back_to_the_native_conversion() {
    let mut k = OcctManifoldKernel::new();
    let part = combine(
        BoolOp::Cut,
        vec![
            vec![(prim(PrimKind::Box, &[("w", 30.0), ("d", 20.0), ("h", 10.0)]), ID), (prim(PrimKind::Cylinder, &[("r", 4.0), ("h", 8.0)]), shift(7.0, 3.0, 10.0))],
            vec![(prim(PrimKind::Box, &[("w", 8.0), ("d", 8.0), ("h", 6.0)]), shift(-8.0, -6.0, 6.0))],
        ],
    );
    let source = tessellate(&mut k, part, ID, 0.05);
    let c = smart(&mut k, &source);
    assert!(c.recognized.is_none(), "{:?}", c.recognized);
    // 退回的結果要和直接用原生方式一樣
    let native = convert_mesh(&mut k, &source, NATIVE_MODE).unwrap();
    assert_eq!((c.faces, c.solids, c.planes, c.cylinders), (native.faces, native.solids, native.planes, native.cylinders));
    assert!(c.solids == 1 && c.cylinders >= 1 && c.volume_error() < 0.01);
}

/// 兩端中心是扇形頂點的階梯軸：子午線端點必須剛好落在軸上，不可轉出壞面。
#[test]
fn stepped_shaft_with_fan_caps_has_no_broken_faces() {
    const N: u32 = 96;
    let ring = |r: f64, z: f64, i: u32| {
        let (s, c) = (f64::from(i % N) * std::f64::consts::TAU / f64::from(N)).sin_cos();
        [(r * c) as f32, (r * s) as f32, z as f32]
    };
    let profile = [(0.0, 0.0), (12.0, 0.0), (12.0, 10.0), (8.0, 10.0), (8.0, 25.0), (0.0, 25.0)];
    let mut tris: Vec<f32> = Vec::new();
    for i in 0..N {
        for w in profile.windows(2) {
            let ((r0, z0), (r1, z1)) = (w[0], w[1]);
            let (a, b, c, d) = (ring(r0, z0, i), ring(r0, z0, i + 1), ring(r1, z1, i + 1), ring(r1, z1, i));
            if r0 > 0.0 {
                tris.extend([a, b, c].concat());
            }
            if r1 > 0.0 {
                tris.extend([a, c, d].concat());
            }
        }
    }
    let mut k = OcctManifoldKernel::new();
    let c = smart(&mut k, &mesh_geom(&weld_mesh(&tris, 1e-4)));
    assert_recognized(&c, RebuildKind::Revolve, 5, 0.01);
    assert_eq!(c.mesh.bad_faces, 0);
}

/// 使用者的實際木螺絲檔：資料夾由環境變數 `D123_SAMPLE_DIR` 指定；沒設定或檔案不存在時略過。
#[test]
fn real_wood_screw_is_rebuilt_when_the_sample_exists() {
    let Some(dir) = std::env::var_os("D123_SAMPLE_DIR") else {
        eprintln!("略過：未設定 D123_SAMPLE_DIR");
        return;
    };
    let path = std::path::PathBuf::from(dir).join("SCREW-WOOD.stl");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("略過：找不到 {}", path.display());
        return;
    };
    let mut k = OcctManifoldKernel::new();
    for tolerance in [1e-4, 1e-6] {
        let source = mesh_geom(&weld_mesh(&parse_stl_any(&bytes).unwrap(), tolerance));
        let start = std::time::Instant::now();
        let c = smart(&mut k, &source);
        eprintln!("木螺絲 {tolerance}: {:?} faces={} err={:.4} {:?} {:?}", c.recognized, c.faces, c.volume_error(), c.rejected, start.elapsed());
        assert_recognized(&c, RebuildKind::Helical, 20, 0.01);
        assert!(c.recognized.unwrap().gate.d95 < 1.5);
        assert_same_bbox(&mut k, &source, &c, 0.15);
    }
}
