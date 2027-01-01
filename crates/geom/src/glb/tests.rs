//! glb 的測試（自 glb.rs 搬出）。

use super::*;

/// 10×20×30 方塊（x:-5..5, y:-10..10, z:0..30）的三角形 soup，12 個三角形。
fn box_tris() -> Vec<f32> {
    let c = [
        [-5.0, -10.0, 0.0],
        [5.0, -10.0, 0.0],
        [5.0, 10.0, 0.0],
        [-5.0, 10.0, 0.0],
        [-5.0, -10.0, 30.0],
        [5.0, -10.0, 30.0],
        [5.0, 10.0, 30.0],
        [-5.0, 10.0, 30.0],
    ];
    // 每面兩三角形，繞向朝外
    let faces = [
        [0, 2, 1, 0, 3, 2], // 底 -z
        [4, 5, 6, 4, 6, 7], // 頂 +z
        [0, 1, 5, 0, 5, 4], // 前 -y
        [2, 3, 7, 2, 7, 6], // 後 +y
        [0, 4, 7, 0, 7, 3], // 左 -x
        [1, 2, 6, 1, 6, 5], // 右 +x
    ];
    let mut tris = Vec::new();
    for f in faces {
        for i in f {
            tris.extend_from_slice(&c[i]);
        }
    }
    tris
}

fn parse(bytes: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&bytes[0..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    let root: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let bin_off = 20 + json_len;
    let bin_len = u32::from_le_bytes(bytes[bin_off..bin_off + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[bin_off + 4..bin_off + 8], b"BIN\0");
    (root, &bytes[bin_off + 8..bin_off + 8 + bin_len])
}

fn accessor_f32s(root: &Value, bin: &[u8], acc: usize) -> Vec<f32> {
    let a = &root["accessors"][acc];
    let view = &root["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let off = view["byteOffset"].as_u64().unwrap() as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    bin[off..off + len]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn glb_結構與座標轉換() {
    let tris = box_tris();
    let item = GlbItem {
            parts: Vec::new(),
        tris: &tris,
        name: "方塊",
        color: "#8aa4c2",
        mat: None,
        custom: None,
        double_sided: false,
        uv: None,
        textures: &[],
    };
    let bytes = write_glb(&[item]).unwrap();
    let (root, bin) = parse(&bytes);
    assert_eq!(root["asset"]["version"], "2.0");
    assert_eq!(root["nodes"][0]["name"], "方塊");
    assert_eq!(root["meshes"][0]["name"], "方塊");
    // POSITION accessor min/max：x -0.005..0.005、y（原 z）0..0.03、z（原 -y）-0.01..0.01
    let acc = &root["accessors"][0];
    let min: Vec<f64> = acc["min"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let max: Vec<f64> = acc["max"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert!(
        (min[0] + 0.005).abs() < 1e-6 && (max[0] - 0.005).abs() < 1e-6,
        "{min:?} {max:?}"
    );
    assert!(
        min[1].abs() < 1e-6 && (max[1] - 0.03).abs() < 1e-6,
        "{min:?} {max:?}"
    );
    assert!(
        (min[2] + 0.01).abs() < 1e-6 && (max[2] - 0.01).abs() < 1e-6,
        "{min:?} {max:?}"
    );
    // 銳邊拆頂點：方塊 24 頂點、36 index
    assert_eq!(acc["count"], 24);
    assert_eq!(root["accessors"][2]["count"], 36);
    // 頂面法向原 +z → glTF +y
    let normals = accessor_f32s(&root, bin, 1);
    assert!(
        normals.chunks_exact(3).any(|n| (n[1] - 1.0).abs() < 1e-6),
        "應有 +y 法向"
    );
    assert!(
        normals
            .chunks_exact(3)
            .all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-5)
    );
}

#[test]
fn glb_顏色_srgb_轉_linear() {
    // #ffffff → 1.0；#808080（0.502 sRGB）→ 約 0.2158 linear
    assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
    assert!((srgb_to_linear(128.0 / 255.0) - 0.2158).abs() < 1e-3);
    assert!((linear_to_srgb(srgb_to_linear(0.3)) - 0.3).abs() < 1e-6);
    let tris = box_tris();
    let item = GlbItem {
            parts: Vec::new(),
        tris: &tris,
        name: "灰",
        color: "#808080",
        mat: None,
        custom: None,
        double_sided: false,
        uv: None,
        textures: &[],
    };
    let (root, _) = parse(&write_glb(&[item]).unwrap());
    let f = &root["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"];
    assert!((f[0].as_f64().unwrap() - 0.2158).abs() < 1e-3, "{f}");
    assert_eq!(f[3], 1.0);
    // 無材質引用：default 預設 metalness/roughness 明寫（glTF 預設 metallic=1）
    assert_eq!(
        root["materials"][0]["pbrMetallicRoughness"]["metallicFactor"],
        0.05
    );
    assert_eq!(
        root["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"],
        0.55
    );
}

#[test]
fn glb_材質去重與擴充() {
    let tris = box_tris();
    // 找一個有 clearcoat 與 opacity<1 的預設驗證擴充/BLEND（若目錄有）
    let glass = crate::material::MATERIAL_CATEGORIES
        .iter()
        .flat_map(|c| c.items.iter())
        .find(|p| p.opacity < 1.0);
    let gloss = crate::material::MATERIAL_CATEGORIES
        .iter()
        .flat_map(|c| c.items.iter())
        .find(|p| p.clearcoat > 0.0);
    let mut items = vec![
        GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "甲",
            color: "#ff0000",
            mat: None,
            custom: None,
            double_sided: false,
            uv: None,
            textures: &[],
        },
        GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "乙",
            color: "#FF0000",
            mat: None,
            custom: None,
            double_sided: false,
            uv: None,
            textures: &[],
        },
    ];
    let glass_spec = glass.map(|p| MaterialSpec {
        preset: p.id.into(),
        overlay: false,
        custom: None,
    });
    let gloss_spec = gloss.map(|p| MaterialSpec {
        preset: p.id.into(),
        overlay: false,
        custom: None,
    });
    if let Some(s) = &glass_spec {
        items.push(GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "丙",
            color: "#00ff00",
            mat: Some(s),
            custom: None,
            double_sided: true,
            uv: None,
            textures: &[],
        });
    }
    if let Some(s) = &gloss_spec {
        items.push(GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "丁",
            color: "#0000ff",
            mat: Some(s),
            custom: None,
            double_sided: false,
            uv: None,
            textures: &[],
        });
    }
    let (root, _) = parse(&write_glb(&items).unwrap());
    // 甲乙同色同材質去重
    assert_eq!(
        root["meshes"][0]["primitives"][0]["material"],
        root["meshes"][1]["primitives"][0]["material"]
    );
    let mats = root["materials"].as_array().unwrap();
    if glass.is_some() {
        assert!(
            mats.iter()
                .any(|m| m["alphaMode"] == "BLEND" && m["doubleSided"] == true),
            "{mats:?}"
        );
    }
    if gloss.is_some() {
        assert_eq!(root["extensionsUsed"][0], "KHR_materials_clearcoat");
        assert!(mats.iter().any(|m| {
            m["extensions"]["KHR_materials_clearcoat"]["clearcoatFactor"]
                .as_f64()
                .unwrap_or(0.0)
                > 0.0
        }));
    }
}

#[test]
fn glb_空物件跳過全空報錯() {
    let tris = box_tris();
    let empty: &[f32] = &[];
    let items = [
        GlbItem {
            parts: Vec::new(),
            tris: empty,
            name: "空",
            color: "#ffffff",
            mat: None,
            custom: None,
            double_sided: false,
            uv: None,
            textures: &[],
        },
        GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "實",
            color: "#ffffff",
            mat: None,
            custom: None,
            double_sided: false,
            uv: None,
            textures: &[],
        },
    ];
    let (root, _) = parse(&write_glb(&items).unwrap());
    assert_eq!(root["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(root["nodes"][0]["name"], "實");
    let only_empty = [GlbItem {
            parts: Vec::new(),
        tris: empty,
        name: "空",
        color: "#ffffff",
        mat: None,
        custom: None,
        double_sided: false,
        uv: None,
        textures: &[],
    }];
    assert!(write_glb(&only_empty).is_err());
}

#[test]
fn glb_往返_材質貼圖_uv_保留() {
    // 方塊 soup＋每頂點 UV＋自訂材質（含貼圖）→ write → parse → 再 write → parse
    let tris = box_tris();
    let uv: Vec<f32> = (0..tris.len() / 3)
        .flat_map(|i| [(i % 4) as f32 * 0.25, (i % 3) as f32 * 0.5])
        .collect();
    let png = crate::b64::encode(b"\x89PNG-fake-image-bytes");
    let stored = StoredTexture {
        id: "tex_1".into(),
        mime: "image/png".into(),
        data: png.clone(),
        name: Some("oak".into()),
    };
    let custom = CustomMaterial {
        id: "cm_1".into(),
        name: "橡木".into(),
        base_color: [0.5, 0.25, 0.1, 0.8],
        metallic: 0.2,
        roughness: 0.7,
        emissive: [0.1, 0.0, 0.0],
        double_sided: true,
        alpha_mode: AlphaMode::Blend,
        clearcoat: 0.6,
        clearcoat_roughness: 0.3,
        textures: crate::MaterialTextures {
            base_color: Some(TextureRef {
                texture: "tex_1".into(),
                tex_coord: 0,
                transform: None,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let textures = [stored];
    let item = GlbItem {
            parts: Vec::new(),
        tris: &tris,
        name: "木塊",
        color: "#ffffff",
        mat: None,
        custom: Some(&custom),
        double_sided: false,
        uv: Some(&uv),
        textures: &textures,
    };
    let bytes = write_glb(&[item]).unwrap();
    let (root, _) = parse(&bytes);
    assert!(root["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"].is_number());
    assert_eq!(root["images"][0]["mimeType"], "image/png");
    assert!(root["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"].is_object());

    let imported = parse_glb(&bytes, "fallback").unwrap();
    assert_eq!(imported.items.len(), 1);
    assert_eq!(imported.items[0].name, "木塊");
    assert_eq!(imported.materials.len(), 1);
    let m = &imported.materials[0];
    assert_eq!(m.name, "橡木");
    assert_eq!(m.base_color, [0.5, 0.25, 0.1, 0.8]);
    assert_eq!(m.metallic, 0.2);
    assert_eq!(m.roughness, 0.7);
    assert_eq!(m.emissive, [0.1, 0.0, 0.0]);
    assert!(m.double_sided);
    assert_eq!(m.alpha_mode, AlphaMode::Blend);
    assert_eq!(m.clearcoat, 0.6);
    assert_eq!(imported.textures.len(), 1);
    assert_eq!(imported.textures[0].data, png, "貼圖原樣保留");
    assert_eq!(
        m.textures.base_color.as_ref().unwrap().texture,
        imported.textures[0].id
    );
    // 座標往返：mm Z-up 尺寸 10×20×30
    let Geom::Mesh {
        data,
        uv: Some(uv_b64),
        ..
    } = &imported.items[0].geom
    else {
        panic!("應為含 UV 的網格");
    };
    let mesh = crate::decode_mesh_b64(data).unwrap();
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in mesh.positions.chunks_exact(3) {
        for c in 0..3 {
            min[c] = min[c].min(p[c]);
            max[c] = max[c].max(p[c]);
        }
    }
    assert!((max[0] - min[0] - 10.0).abs() < 1e-3, "{min:?} {max:?}");
    assert!((max[1] - min[1] - 20.0).abs() < 1e-3, "{min:?} {max:?}");
    assert!((max[2] - min[2] - 30.0).abs() < 1e-3, "{min:?} {max:?}");
    let uv_back = crate::b64::decode(uv_b64).unwrap();
    assert_eq!(uv_back.len(), mesh.positions.len() / 3 * 8);

    // 再匯出：soup＋UV＋材質＋貼圖寫回，第二次解析仍完整
    let mut soup: Vec<f32> = Vec::new();
    let mut soup_uv: Vec<f32> = Vec::new();
    let uv_all: Vec<f32> = uv_back
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    for &i in &mesh.indices {
        soup.extend_from_slice(&mesh.positions[i as usize * 3..i as usize * 3 + 3]);
        soup_uv.extend_from_slice(&uv_all[i as usize * 2..i as usize * 2 + 2]);
    }
    let item2 = GlbItem {
            parts: Vec::new(),
        tris: &soup,
        name: "木塊",
        color: "#ffffff",
        mat: None,
        custom: Some(m),
        double_sided: false,
        uv: Some(&soup_uv),
        textures: &imported.textures,
    };
    let imported2 = parse_glb(&write_glb(&[item2]).unwrap(), "x").unwrap();
    assert_eq!(imported2.materials[0].base_color, [0.5, 0.25, 0.1, 0.8]);
    assert_eq!(imported2.textures[0].data, png);
}

#[test]
fn glb_匯入_trs_場景圖與_interleaved() {
    // 手組外部風格 GLB：interleaved POSITION+NORMAL（stride 24）、
    // u16 index、node TRS（平移 1m、縮放 2）、父子階層
    let verts: [[f32; 6]; 3] = [
        [0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        [0.01, 0.0, 0.0, 0.0, 0.0, 1.0],
        [0.0, 0.01, 0.0, 0.0, 0.0, 1.0],
    ];
    let mut bin: Vec<u8> = Vec::new();
    for v in &verts {
        for x in v {
            bin.extend_from_slice(&x.to_le_bytes());
        }
    }
    let idx_off = bin.len();
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let root = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "父", "translation": [1.0, 0.0, 0.0], "children": [1]},
            {"name": "三角", "mesh": 0, "scale": [2.0, 2.0, 2.0]}
        ],
        "meshes": [{"name": "m", "primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1},
            "indices": 2,
            "material": 0
        }]}],
        "materials": [{"name": "紅", "pbrMetallicRoughness": {
            "baseColorFactor": [1.0, 0.0, 0.0, 1.0],
            "metallicFactor": 0.0, "roughnessFactor": 0.5
        }}],
        "accessors": [
            {"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [0.01,0.01,0]},
            {"bufferView": 0, "byteOffset": 12, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": idx_off, "byteStride": 24},
            {"buffer": 0, "byteOffset": idx_off, "byteLength": 6}
        ],
        "buffers": [{"byteLength": bin.len()}]
    });
    let mut json_bytes = serde_json::to_vec(&root).unwrap();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&(total as u32).to_le_bytes());
    bytes.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend_from_slice(&json_bytes);
    bytes.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    bytes.extend_from_slice(b"BIN\0");
    bytes.extend_from_slice(&bin);

    let imported = parse_glb(&bytes, "fallback").unwrap();
    assert_eq!(imported.items.len(), 1);
    assert_eq!(imported.items[0].name, "三角");
    assert_eq!(imported.items[0].color, "#ff0000");
    let Geom::Mesh { data, .. } = &imported.items[0].geom else {
        panic!("網格")
    };
    let mesh = crate::decode_mesh_b64(data).unwrap();
    // (0.01,0,0)m ×縮放2 ＋平移1m → x=1020mm；(0,0.01,0) → z=20mm
    let xs: Vec<f32> = mesh.positions.chunks_exact(3).map(|p| p[0]).collect();
    let zs: Vec<f32> = mesh.positions.chunks_exact(3).map(|p| p[2]).collect();
    assert!(xs.iter().any(|x| (x - 1020.0).abs() < 1e-2), "{xs:?}");
    assert!(xs.iter().any(|x| (x - 1000.0).abs() < 1e-2), "{xs:?}");
    assert!(zs.iter().any(|z| (z - 20.0).abs() < 1e-2), "{zs:?}");
    // 壞檔報錯
    assert!(parse_glb(b"not a glb", "x").is_err());
}

#[test]
fn a_node_matrix_moves_points_like_the_model() {
    let at = |m: &[f64; 16], p: [f64; 3]| {
        [0, 1, 2].map(|i| m[i] * p[0] + m[4 + i] * p[1] + m[8 + i] * p[2] + m[12 + i])
    };
    // 每一欄都不同，軸或正負號弄錯都會被抓到
    let sheared = [1.0, 0.2, 0.0, 0.0, -0.5, 2.0, 0.3, 0.0, 0.1, 0.4, 3.0, 0.0, 5.0, -4.0, 9.0, 1.0];
    let still = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    for m in [still, sheared] {
        let p = [11.0, -7.0, 23.0];
        let moved = at(&to_gltf_matrix(&m), to_gltf_translation(p));
        let want = to_gltf_translation(at(&m, p));
        assert!((0..3).all(|i| (moved[i] - want[i]).abs() < 1e-12), "{moved:?} {want:?}");
    }
}
