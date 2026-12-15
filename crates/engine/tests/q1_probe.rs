//! Q1 網格辨識盤點的暫時探針：對樣本資料夾裡的每個 STL，跑既有的「網格轉實體」流程並印出結果。
//! 這個檔只用來量測，盤點完成後會刪除；執行方式：Q1_DIR=<樣本資料夾> cargo test -p drawing123d-engine --test q1_probe -- --ignored --nocapture
use drawing123d_engine::direct::OcctManifoldKernel;
use drawing123d_engine::mesh_convert::{convert_mesh, NATIVE_MODE, SMART_MODE};
use geom::stl::{parse_stl_any, weld_mesh};
use geom::{encode_mesh_b64, hash_text, Geom};
use std::time::Instant;

#[test]
#[ignore]
fn q1_probe() {
    let dir = std::env::var("Q1_DIR").expect("請設定 Q1_DIR");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "stl"))
        .collect();
    paths.sort();
    let mut k = OcctManifoldKernel::new();
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let tris = parse_stl_any(&bytes).unwrap();
        let welded = weld_mesh(&tris, 1e-4);
        let raw = welded.indices.len() / 3;
        let data = encode_mesh_b64(&welded);
        let source = Geom::Mesh { hash: hash_text(&data), data, name: Some(name.clone()), uv: None };
        for (label, mode) in [("native", NATIVE_MODE), ("smart", SMART_MODE)] {
            let t0 = Instant::now();
            let r = convert_mesh(&mut k, &source, mode);
            let ms = t0.elapsed().as_millis();
            match r {
                Ok(c) => println!(
                    "Q1|{name}|{label}|ok|tris {raw}|faces {}|solids {}|planes {}|cyl {}|rec {:?}|rej {:?}|volerr {:.4}|{ms}ms",
                    c.faces,
                    c.solids,
                    c.planes,
                    c.cylinders,
                    c.recognized.map(|r| r.kind.label()),
                    c.rejected,
                    c.volume_error()
                ),
                Err(e) => println!("Q1|{name}|{label}|err|{e}|{ms}ms"),
            }
        }
    }
}
