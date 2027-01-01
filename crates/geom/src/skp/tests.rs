//! .skp 匯入測試：測試檔用 OpenSKP 自己的寫入器現場產生（SketchUp 2017 格式），
//! 不放二進位測試檔進 repo。座標單位是英吋。

use openskp::create::{DefinitionOptions, FaceOptions, InstanceOptions, LayerOptions, Point3, create};
use openskp::{ImageCodec, ParseOptions};

use super::codec::ImageCrateCodec;
use super::count::{Counts, expanded_counts};
use super::prep::strip_back;
use super::{SkpLimits, parse_skp, parse_skp_with};
use crate::Geom;

fn square() -> Vec<Point3> {
    vec![
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ]
}

fn placed(name: &str, x: f64, hidden: bool) -> InstanceOptions {
    InstanceOptions {
        name: Some(name.to_owned()),
        translation: [x, 0.0, 0.0],
        hidden,
        ..Default::default()
    }
}

/// 一個紅色方塊面元件「Box」，擺 `n` 個可見的（x 每個隔 20 英吋）＋1 個隱藏的。
fn boxes(n: usize) -> Vec<u8> {
    let mut b = create();
    let red = b.add_material("Red", [255, 0, 0], None).unwrap();
    let mut def = b
        .add_component_definition("Box", &DefinitionOptions::default())
        .unwrap();
    let face = FaceOptions {
        material: Some(red),
        ..Default::default()
    };
    def.add_face(&square(), &face).unwrap();
    let boxed = def.close().unwrap();
    for i in 0..n {
        b.add_instance(boxed, &placed(&format!("Box{i}"), i as f64 * 20.0, false))
            .unwrap();
    }
    b.add_instance(boxed, &placed("Hidden", 0.0, true)).unwrap();
    b.to_bytes().unwrap()
}

/// 三層巢狀：根 10 個 L2，每個 L2 有 10 個 L1，每個 L1 有 10 個 Leaf（各 1 面）。
fn nested() -> Vec<u8> {
    let mut b = create();
    let opts = DefinitionOptions::default();
    let mut def = b.add_component_definition("Leaf", &opts).unwrap();
    def.add_face(&square(), &FaceOptions::default()).unwrap();
    let leaf = def.close().unwrap();
    let mut def = b.add_component_definition("L1", &opts).unwrap();
    for i in 0..10 {
        def.add_instance(leaf, &placed(&format!("leaf{i}"), i as f64 * 20.0, false))
            .unwrap();
    }
    let l1 = def.close().unwrap();
    let mut def = b.add_component_definition("L2", &opts).unwrap();
    for i in 0..10 {
        def.add_instance(l1, &placed(&format!("l1_{i}"), 0.0, false))
            .unwrap();
    }
    let l2 = def.close().unwrap();
    for i in 0..10 {
        b.add_instance(l2, &placed(&format!("l2_{i}"), 0.0, false))
            .unwrap();
    }
    b.to_bytes().unwrap()
}

fn mesh_of(geom: &Geom) -> crate::WeldedMesh {
    let Geom::Mesh { data, .. } = geom else {
        panic!("SKP 匯入應該是網格");
    };
    crate::decode_mesh_b64(data).unwrap()
}

fn axis_range(mesh: &crate::WeldedMesh, axis: usize) -> (f32, f32) {
    mesh.positions
        .chunks_exact(3)
        .map(|p| p[axis])
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[test]
fn skp_元件各成物件_英吋轉mm_隱藏略過() {
    let import = parse_skp(&boxes(2), "house").unwrap();
    let names: Vec<&str> = import.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(import.items.len(), 2, "{names:?}");
    assert!(names.iter().all(|n| n.starts_with("Box")), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("Hidden")), "{names:?}");
    assert!(
        import.warnings.iter().any(|w| w.contains("隱藏")),
        "{:?}",
        import.warnings
    );
    let mut min_xs = Vec::new();
    for item in &import.items {
        let mesh = mesh_of(&item.geom);
        // 背面複本拿掉後：方塊面 = 2 個三角形
        assert_eq!(mesh.indices.len(), 6, "{}", item.name);
        let (x0, x1) = axis_range(&mesh, 0);
        let (y0, y1) = axis_range(&mesh, 1);
        let (z0, z1) = axis_range(&mesh, 2);
        assert!((x1 - x0 - 254.0).abs() < 0.01, "x {x0}..{x1}");
        assert!((y1 - y0 - 254.0).abs() < 0.01, "y {y0}..{y1}");
        assert!(z0.abs() < 0.01 && z1.abs() < 0.01, "z {z0}..{z1}");
        min_xs.push(x0);
    }
    min_xs.sort_by(f32::total_cmp);
    assert!(min_xs[0].abs() < 0.01 && (min_xs[1] - 508.0).abs() < 0.01, "{min_xs:?}");
}

#[test]
fn skp_材質保留() {
    let import = parse_skp(&boxes(1), "house").unwrap();
    let item = &import.items[0];
    assert_eq!(item.color, "#ff0000");
    let mi = item.material.expect("應帶自訂材質");
    let m = &import.materials[mi];
    assert!((m.base_color[0] - 1.0).abs() < 1e-3, "{:?}", m.base_color);
    assert!(m.base_color[1].abs() < 1e-3 && m.base_color[2].abs() < 1e-3);
}

#[test]
fn skp_擺放超量改依材質合併() {
    let limits = SkpLimits {
        max_placements: 2,
        ..SkpLimits::default()
    };
    let import = parse_skp_with(&boxes(3), "house", limits).unwrap();
    assert!(
        import.warnings.iter().any(|w| w.contains("合併")),
        "{:?}",
        import.warnings
    );
    assert!(import.items.iter().all(|i| i.name.starts_with("house")));
    let tris: usize = import
        .items
        .iter()
        .map(|i| mesh_of(&i.geom).indices.len() / 3)
        .sum();
    assert_eq!(tris, 6);
}

#[test]
fn skp_巢狀記憶化計數與面數上限() {
    let bytes = nested();
    let model = openskp::parse_skp(&bytes, &ParseOptions::default()).unwrap();
    let c = expanded_counts(&model, true).unwrap();
    assert_eq!(
        c,
        Counts {
            placements: 10 + 10 * (10 + 10 * 10),
            faces: 1000,
            hidden: 0
        }
    );
    let limits = SkpLimits {
        max_faces: 999,
        ..SkpLimits::default()
    };
    let err = parse_skp_with(&bytes, "n", limits).unwrap_err();
    assert!(err.contains("太大"), "{err}");
}

/// 「房子」在標記「外殼」上，裡面一扇在「門」上、一扇沒有標記；另有一個在關著的標記上，裡面也有「門」。
fn tagged() -> Vec<u8> {
    let mut b = create();
    let layer = |hidden| LayerOptions { hidden, ..Default::default() };
    let shell = b.add_layer("外殼", &layer(false)).unwrap();
    let door = b.add_layer("門", &layer(false)).unwrap();
    let off = b.add_layer("舊版", &layer(true)).unwrap();
    let opts = DefinitionOptions::default();
    let mut def = b.add_component_definition("Leaf", &opts).unwrap();
    def.add_face(&square(), &FaceOptions::default()).unwrap();
    let leaf = def.close().unwrap();
    let on = |name: &str, x: f64, layer: Option<i32>| InstanceOptions { layer, ..placed(name, x, false) };
    let mut def = b.add_component_definition("House", &opts).unwrap();
    def.add_instance(leaf, &on("大門", 0.0, Some(door))).unwrap();
    def.add_instance(leaf, &on("牆", 20.0, None)).unwrap();
    let house = def.close().unwrap();
    b.add_instance(house, &on("房子", 0.0, Some(shell))).unwrap();
    b.add_instance(house, &on("舊房子", 50.0, Some(off))).unwrap();
    b.add_instance(leaf, &on("地", 90.0, None)).unwrap();
    b.to_bytes().unwrap()
}

#[test]
fn skp_標記跟著物件_關著的維持關著() {
    let import = parse_skp(&tagged(), "house").unwrap();
    let mut got: Vec<_> = import
        .items
        .iter()
        .map(|i| (i.name.as_str(), i.tag.map(|t| import.tags[t].0.as_str())))
        .collect();
    got.sort();
    let want = [("地", None), ("大門", Some("舊版")), ("大門", Some("門")), ("牆", Some("外殼")), ("牆", Some("舊版"))];
    assert_eq!(got, want);
    let off: Vec<_> = import.tags.iter().filter(|(_, hidden)| *hidden).collect();
    assert_eq!(off, [&("舊版".to_owned(), true)]);
    for item in &import.items {
        assert!(matches!(&item.geom, Geom::Mesh { name, .. } if name.as_ref() == Some(&item.name)));
    }
    // 放不下時只匯入看得到的
    let limits = SkpLimits { max_placements: 4, ..SkpLimits::default() };
    let fewer = parse_skp_with(&tagged(), "house", limits).unwrap();
    assert_eq!(fewer.items.len(), 3, "房子裡兩個加上地");
}

#[test]
fn skp_檔案上限與壞檔報錯() {
    let limits = SkpLimits {
        max_bytes: 10,
        ..SkpLimits::default()
    };
    let err = parse_skp_with(&boxes(1), "x", limits).unwrap_err();
    assert!(err.contains("太大"), "{err}");
    assert!(parse_skp(b"this is not a sketchup file", "x").is_err());
    assert!(parse_skp(&[], "x").is_err());
}

#[test]
fn skp_拿掉背面複本並收頂點() {
    // 正面兩個三角形用頂點 0..4；背面複本兩個三角形用頂點 4..8
    let mut positions: Vec<f32> = (0..8).flat_map(|i| [i as f32, 0.0, 0.0]).collect();
    let mut normals: Vec<f32> = (0..8).flat_map(|_| [0.0, 0.0, 1.0]).collect();
    let mut uvs: Vec<f32> = (0..8).flat_map(|i| [i as f32, 0.5]).collect();
    let mut indices = vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6];
    let mut back = vec![2, 3, 99];
    strip_back(&mut positions, &mut normals, &mut uvs, &mut indices, &mut back);
    assert_eq!(indices, vec![0, 1, 2, 0, 2, 3]);
    assert_eq!(positions.len(), 12);
    assert_eq!(normals.len(), 12);
    assert_eq!(uvs, vec![0.0, 0.5, 1.0, 0.5, 2.0, 0.5, 3.0, 0.5]);
    assert!(back.is_empty());
}

#[test]
fn skp_貼圖編解碼() {
    let rgba: Vec<u8> = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [9, 9, 9, 255]]
        .concat();
    for mime in ["image/jpeg", "image/png"] {
        let bytes = ImageCrateCodec.encode(&rgba, 2, 2, mime, 95).unwrap();
        let back = ImageCrateCodec.decode(&bytes, mime).unwrap();
        assert_eq!((back.width, back.height, back.rgba.len()), (2, 2, 16), "{mime}");
    }
    assert!(ImageCrateCodec.encode(&rgba, 3, 3, "image/png", 95).is_err());
}
