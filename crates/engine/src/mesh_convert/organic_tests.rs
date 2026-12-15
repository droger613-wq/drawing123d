//! P5R-11：有機路線（減面 → 平滑曲面實體，失敗退回多面體）的測試。

use super::*;
use geom::encode_mesh_b64;
use geom::stl::{parse_stl_any, weld_mesh};
use std::time::Instant;

fn load(file: &str) -> WeldedMesh {
    let path = format!("{}/../../tests/fixtures/mesh-samples/{file}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{file}：{e}"));
    weld_mesh(&parse_stl_any(&bytes).unwrap_or_else(|e| panic!("{file}：{e}")), 1e-4)
}

fn source(file: &str) -> Geom {
    let data = encode_mesh_b64(&load(file));
    Geom::Mesh { hash: hash_text(&data), data, name: Some(file.to_owned()), uv: None }
}

fn check_smooth(file: &str, target: u32) {
    let mut k = OcctManifoldKernel::new();
    let source = source(file);
    let opts = ConvertOptions { track: Track::Organic, target_faces: target, ..Default::default() };
    let t0 = Instant::now();
    let c = convert_mesh_with(&mut k, &source, &opts).unwrap();
    println!(
        "{file} target={target}：面 {}、體積誤差 {:.3}%、總耗時 {:.2} s、fallback={}",
        c.faces,
        c.volume_error() * 100.0,
        t0.elapsed().as_secs_f64(),
        c.fallback
    );
    assert!(!c.fallback, "不該退回多面體：{:?}", c.rejected);
    assert_eq!(c.track, Track::Organic);
    assert_eq!(c.solids, 1);
    assert!(c.faces >= target - 100 && c.faces <= target, "面數 {}", c.faces);
    assert!(c.volume_error() < 0.03, "體積誤差 {}", c.volume_error());
}

#[test]
fn organic_blob_becomes_smooth_solid() {
    check_smooth("organic_blob.stl", 1500);
}

#[test]
fn bumpy_sphere_target_800() {
    check_smooth("organic_bumpy_sphere.stl", 800);
}

#[test]
fn mechanical_default_unchanged() {
    let mut k = OcctManifoldKernel::new();
    let c = convert_mesh(&mut k, &source("cylinder_r20_h40.stl"), NATIVE_MODE).unwrap();
    // 和改之前的基準列相同（docs/p5r-baseline.tsv 的 cylinder_r20_h40 模式 2）
    assert_eq!((c.faces, c.planes, c.cylinders, c.solids), (3, 2, 1, 1));
    assert_eq!(c.track, Track::Mechanical);
    assert!(!c.fallback);
}

#[test]
fn polyhedral_fallback_works() {
    let mut k = OcctManifoldKernel::new();
    let mesh = load("organic_blob.stl");
    let d = meshfit::decimate(&mesh.positions, &mesh.indices, 800);
    let built = polyhedral_fallback(&mut k, &d, &None).unwrap();
    let source_volume = mesh_volume(&mesh.positions, &mesh.indices);
    let error = (built.mesh.mesh.volume - source_volume).abs() / source_volume;
    println!("polyhedral_fallback：面 {}、體積誤差 {:.3}%", built.faces, error * 100.0);
    assert_eq!(built.mesh.solids, 1);
    assert!(error < 0.05, "體積誤差 {error}");
}
