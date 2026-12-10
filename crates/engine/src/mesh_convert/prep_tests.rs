//! P5R-07：前置消毒、分流建議的測試。
//!
//! `track_table` 是 ignore 的表格輸出，用來校正 `suggest_track` 的門檻；
//! `track_for_all_samples` 則把 32 個樣本的分流結果鎖死。

use super::*;
use geom::mesh_prep::{non_manifold_edge_count, remove_slivers, shape_stats};
use geom::stl::{mesh_volume, open_edge_count, parse_stl_any, weld_mesh};
use geom::WeldedMesh;
use std::path::PathBuf;

/// 8 個頂點、12 個三角形的 40×30×20 方塊，三角形朝外。
fn box_mesh() -> WeldedMesh {
    let v: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [40.0, 0.0, 0.0],
        [40.0, 30.0, 0.0],
        [0.0, 30.0, 0.0],
        [0.0, 0.0, 20.0],
        [40.0, 0.0, 20.0],
        [40.0, 30.0, 20.0],
        [0.0, 30.0, 20.0],
    ];
    let faces: [[u32; 3]; 12] = [
        [0, 2, 1], [0, 3, 2], // 底 -Z
        [4, 5, 6], [4, 6, 7], // 頂 +Z
        [0, 1, 5], [0, 5, 4], // 前 -Y
        [3, 7, 6], [3, 6, 2], // 後 +Y
        [0, 4, 7], [0, 7, 3], // 左 -X
        [1, 2, 6], [1, 6, 5], // 右 +X
    ];
    WeldedMesh {
        positions: v.iter().flatten().copied().collect(),
        indices: faces.iter().flatten().copied().collect(),
    }
}

fn sample_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mesh-samples"))
}

fn load_sample(file: &str) -> WeldedMesh {
    let bytes = std::fs::read(sample_dir().join(file)).unwrap_or_else(|e| panic!("{file}：{e}"));
    let tris = parse_stl_any(&bytes).unwrap_or_else(|e| panic!("{file}：{e}"));
    weld_mesh(&tris, 1e-4)
}

fn stl_files() -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(sample_dir())
        .expect("找不到 tests/fixtures/mesh-samples")
        .map(|e| e.expect("讀取目錄項目失敗").file_name().to_string_lossy().into_owned())
        .filter(|f| f.to_ascii_lowercase().ends_with(".stl"))
        .collect();
    files.sort();
    files
}

/// 有機樣本的檔名前綴（gen_samples.py 的 organic_ 開頭）。
fn expected_track(file: &str) -> Track {
    if file.starts_with("organic_") { Track::Organic } else { Track::Mechanical }
}

#[test]
fn slivers_are_removed() {
    let clean = box_mesh();
    let mut m = box_mesh();
    // 第 9 個頂點與 0、1 同一直線：兩個零面積三角形
    m.positions.extend_from_slice(&[20.0, 0.0, 0.0]);
    m.indices.extend_from_slice(&[0, 8, 1, 8, 1, 0]);
    let before = mesh_volume(&m.positions, &m.indices);

    let (cleaned, removed) = remove_slivers(&m);
    assert_eq!(removed, 2);
    assert_eq!(cleaned.indices, clean.indices);
    let after = mesh_volume(&cleaned.positions, &cleaned.indices);
    assert!((before - after).abs() < 1e-6, "體積變了：{before} → {after}");
    assert!((after - 40.0 * 30.0 * 20.0).abs() < 1e-3);
}

#[test]
fn prepare_keeps_clean_mesh() {
    let m = load_sample("cylinder_r20_h40.stl");
    let tris = m.indices.len() / 3;
    let mut k = OcctManifoldKernel::new();
    let p = prepare_mesh(&mut k, &m).expect("prepare_mesh 失敗");
    assert!(!p.repaired, "乾淨的圓柱不應呼叫 mesh_repair：{:?}", p.stats);
    assert_eq!(p.mesh.indices.len() / 3, tris, "三角形數不應改變：{:?}", p.stats);
    assert_eq!(p.stats.open_edges, 0);
    assert_eq!(p.stats.non_manifold_edges, 0);
}

#[test]
fn prepare_repairs_open_box() {
    // 拿掉頂面兩個三角形（第 2、3 個，索引 6..12），留下一個四邊形的洞（補洞會處理）
    let mut m = box_mesh();
    m.indices.drain(6..12);
    assert_eq!(open_edge_count(&m.indices), 4);

    let mut k = OcctManifoldKernel::new();
    let p = prepare_mesh(&mut k, &m).expect("prepare_mesh 失敗");
    // PrepStats 是補洞之後才量的，所以這裡只能看結果：洞被補上（三角形變多）且沒有開放邊
    assert!(p.mesh.indices.len() > m.indices.len(), "洞沒有被補上：{:?}", p.stats);
    assert_eq!(p.stats.open_edges, 0, "{:?}", p.stats);
    assert_eq!(open_edge_count(&p.mesh.indices), 0, "補洞或修復後仍有開放邊：{:?}", p.stats);
}

#[test]
fn non_manifold_edge_is_counted() {
    // 三個三角形共用同一條邊 (0,1)
    let indices = [0, 1, 2, 0, 1, 3, 0, 1, 4];
    assert_eq!(non_manifold_edge_count(&indices), 1);
}

#[test]
fn shape_stats_separates_box_from_sphere() {
    let box_s = shape_stats(&box_mesh());
    assert!(box_s.planar_area_ratio > 0.99, "方塊全部是平面：{box_s:?}");
    // 方塊 12 條稜線銳利、6 條面對角線是平的：12 / 18
    assert!((box_s.sharp_edge_ratio - 12.0 / 18.0).abs() < 1e-9, "方塊的銳利邊比例不對：{box_s:?}");

    let sphere = load_sample("sphere_r20.stl");
    let sphere_s = shape_stats(&sphere);
    assert!(sphere_s.planar_area_ratio < 0.01, "球面沒有平面：{sphere_s:?}");
    assert!(sphere_s.sharp_edge_ratio < 0.01, "球面沒有銳利邊：{sphere_s:?}");
}

/// 校正用：印出 32 個樣本的形狀統計與曲面分塊數，供挑選 `suggest_track` 的門檻。
#[test]
#[ignore]
fn track_table() {
    println!("name\tsharp\tplanar\ttris\tblocks");
    for file in stl_files() {
        let s = shape_stats(&load_sample(&file));
        let stem = file.trim_end_matches(".stl");
        println!("{stem}\t{:.4}\t{:.4}\t{}\t{}", s.sharp_edge_ratio, s.planar_area_ratio, s.triangles, s.curved_blocks);
    }
}

/// 診斷用：印出每個樣本經過 `prepare_mesh` 後的統計與三角形數，看前置清理有沒有改到網格。
#[test]
#[ignore]
fn prep_table() {
    println!("name\ttris_in\ttris_out\tslivers\topen\tnonmanifold\trepaired\tprep_ms");
    let mut k = OcctManifoldKernel::new();
    for file in stl_files() {
        let m = load_sample(&file);
        let t0 = std::time::Instant::now();
        let p = prepare_mesh(&mut k, &m).expect("prepare_mesh 失敗");
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let stem = file.trim_end_matches(".stl");
        println!(
            "{stem}\t{}\t{}\t{}\t{}\t{}\t{}\t{ms:.1}",
            m.indices.len() / 3,
            p.mesh.indices.len() / 3,
            p.stats.removed_slivers,
            p.stats.open_edges,
            p.stats.non_manifold_edges,
            p.repaired,
        );
    }
}

#[test]
fn track_for_all_samples() {
    let mut wrong = Vec::new();
    for file in stl_files() {
        let got = suggest_track(&shape_stats(&load_sample(&file)));
        if got != expected_track(&file) {
            wrong.push(format!("{file}：得到 {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "分流判錯：\n{}", wrong.join("\n"));
}
