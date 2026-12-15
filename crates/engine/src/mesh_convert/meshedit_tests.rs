//! P5R-13：網格物件的 STL 快速匯出（不經過實體），以及有機網格切平、打孔後再匯出的驗證。

use super::*;
use geom::encode_mesh_b64;
use geom::stl::{mesh_volume, open_edge_count, parse_stl_any, weld_mesh};
use geom::{BoolOp, Geom, PrimKind, WeldedMesh};
use std::time::Instant;

const IDENT: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

fn load(file: &str) -> WeldedMesh {
    let path = format!("{}/../../tests/fixtures/mesh-samples/{file}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{file}：{e}"));
    weld_mesh(&parse_stl_any(&bytes).unwrap_or_else(|e| panic!("{file}：{e}")), 1e-4)
}

fn source(file: &str) -> Geom {
    let data = encode_mesh_b64(&load(file));
    Geom::Mesh { hash: hash_text(&data), data, name: Some(file.to_owned()), uv: None }
}

fn translate(x: f64, y: f64, z: f64) -> [f64; 16] {
    let mut m = IDENT;
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// 有號體積（三角形朝外為正）。
fn signed_volume(tris: &[f32]) -> f64 {
    tris.chunks_exact(9)
        .map(|t| {
            let a = [f64::from(t[0]), f64::from(t[1]), f64::from(t[2])];
            let b = [f64::from(t[3]), f64::from(t[4]), f64::from(t[5])];
            let c = [f64::from(t[6]), f64::from(t[7]), f64::from(t[8])];
            let cross = [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]];
            (a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]) / 6.0
        })
        .sum()
}

/// 把索引展開成每個三角形三個頂點的座標，和 export_stl 的輸出格式相同。
fn to_tris(positions: &[f32], indices: &[u32]) -> Vec<f32> {
    indices
        .iter()
        .flat_map(|&i| {
            let k = i as usize * 3;
            positions[k..k + 3].to_vec()
        })
        .collect()
}

fn blob_min_z() -> f64 {
    load("organic_blob.stl").positions.chunks_exact(3).map(|p| f64::from(p[2])).fold(f64::INFINITY, f64::min)
}

/// 有機網格減去一個切平底部的大方塊（z < 最低點 + 5），再減去兩支 M3 孔（r = 1.6、高 20，從切平面往上）。
/// 回傳頂點、索引與體積；耗時印在 --nocapture 的輸出裡，供執行回報記錄。
fn drilled_blob(k: &mut OcctManifoldKernel) -> (Vec<f32>, Vec<u32>, f64) {
    let zmin = blob_min_z();
    let cut_plane = zmin + 5.0;
    // 方塊以 XY 中心為原點、從 z=0 往上；平移到頂面正好在切平面
    let block = Geom::Prim {
        kind: PrimKind::Box,
        params: [("w".into(), 1000.0), ("d".into(), 1000.0), ("h".into(), 500.0)].into(),
    };
    // 圓柱從底面（z=0）往上；底端放在切平面下方 2 mm，確保穿透切平面
    let hole = || Geom::Prim { kind: PrimKind::Cylinder, params: [("r".into(), 1.6), ("h".into(), 20.0)].into() };
    let groups = vec![
        vec![(IDENT, source("organic_blob.stl"))],
        vec![(translate(0.0, 0.0, cut_plane - 500.0), block)],
        vec![(translate(10.0, 0.0, zmin + 3.0), hole()), (translate(-10.0, 0.0, zmin + 3.0), hole())],
    ];
    let t0 = Instant::now();
    let res = k.mesh_boolean(BoolOp::Cut, &groups).unwrap();
    println!(
        "organic_flatten_and_drill：耗時 {:.2} s、三角形 {}、體積 {:.1} mm³",
        t0.elapsed().as_secs_f64(),
        res.indices.len() / 3,
        res.volume
    );
    (res.positions, res.indices, res.volume)
}

#[test]
fn stl_export_of_mesh_is_direct() {
    let mut k = OcctManifoldKernel::new();
    let mesh = load("cylinder_r20_h40.stl");
    let tris = k.export_stl(&[(IDENT, source("cylinder_r20_h40.stl"))], 0.1).unwrap();
    // 單位矩陣時應和原網格逐點相同，三角形數也相同
    assert_eq!(tris.len(), mesh.indices.len() * 3);
    assert_eq!(tris, to_tris(&mesh.positions, &mesh.indices));
}

#[test]
fn stl_export_of_mirrored_mesh_stays_outward() {
    let mut k = OcctManifoldKernel::new();
    let plain = k.export_stl(&[(IDENT, source("cylinder_r20_h40.stl"))], 0.1).unwrap();
    // X 軸乘 -1 是鏡像，三角形繞向要交換才會朝外，有號體積應與原網格相同
    let mut mirror = IDENT;
    mirror[0] = -1.0;
    let mirrored = k.export_stl(&[(mirror, source("cylinder_r20_h40.stl"))], 0.1).unwrap();
    assert_eq!(mirrored.len(), plain.len());
    let v0 = signed_volume(&plain);
    let v1 = signed_volume(&mirrored);
    assert!(v0 > 0.0, "原網格有號體積 {v0} 應為正");
    assert!((v1 - v0).abs() < 1e-6 * v0, "鏡像後有號體積 {v1}，應與原網格 {v0} 相同");
}

#[test]
fn organic_flatten_and_drill() {
    let mut k = OcctManifoldKernel::new();
    let blob = load("organic_blob.stl");
    let original = mesh_volume(&blob.positions, &blob.indices);
    let (pos, idx, volume) = drilled_blob(&mut k);
    assert_eq!(open_edge_count(&idx), 0, "布林結果不是封閉網格");
    assert!(volume < original, "體積 {volume} 應小於原網格 {original}");

    // 切平面：所有最低點的 z 應該相同，且就在最低點 + 5 mm
    let min_z = pos.chunks_exact(3).map(|p| f64::from(p[2])).fold(f64::INFINITY, f64::min);
    assert!((min_z - (blob_min_z() + 5.0)).abs() < 1e-3, "切平面 {min_z} 不在最低點 + 5 mm");
    let bottom: Vec<f64> = pos.chunks_exact(3).map(|p| f64::from(p[2])).filter(|&z| z <= min_z + 1e-4).collect();
    let spread = bottom.iter().copied().fold(f64::NEG_INFINITY, f64::max) - min_z;
    assert!(bottom.len() >= 3 && spread < 1e-4, "底面頂點 {} 個，z 差 {spread}", bottom.len());
}

#[test]
fn stl_export_after_boolean() {
    let mut k = OcctManifoldKernel::new();
    let (pos, idx, _) = drilled_blob(&mut k);
    let data = encode_mesh_b64(&WeldedMesh { positions: pos.clone(), indices: idx.clone() });
    let geom = Geom::Mesh { hash: hash_text(&data), data, name: None, uv: None };
    let tris = k.export_stl(&[(IDENT, geom)], 0.1).unwrap();
    assert_eq!(tris.len(), idx.len() * 3, "三角形數應和布林結果相同");
    assert_eq!(tris, to_tris(&pos, &idx));
}
