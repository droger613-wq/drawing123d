//! GLB（glTF 2.0 binary）手寫匯出（0.29.0）：JSON chunk＋BIN chunk 容器，
//! 不引入 gltf crate（匯入導向、依賴重），比照 3MF 手寫 ZIP、MCP 手寫
//! JSON-RPC 的零/少依賴先例。
//!
//! 座標：內部 mm、Z-up → glTF 公尺、Y-up，烘進頂點（node 無 transform）：
//! `(x, y, z)_mm → (x, z, -y) / 1000`（繞 X 軸 -90°，行列式 +1，繞向不翻）。
//! 每物件一個 node＋mesh＋primitive，名稱放 node.name 與 mesh.name。
//! 材質：effective color hex（sRGB）→ baseColorFactor（linear RGBA）；
//! preset 的 metalness/roughness/opacity/clearcoat 對應 metallicFactor /
//! roughnessFactor / alpha＋alphaMode BLEND / KHR_materials_clearcoat。
//! 程序紋理（Brushed/Wood/Frosted）無 glTF 對應，不匯出。

use crate::material::{material_preset, parse_hex_color};
use crate::stl::weld_mesh;
use crate::{AlphaMode, CustomMaterial, MaterialSpec};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// 匯出 GLB 的一個物件：世界座標三角形 soup（mm，每 9 個 f32 一個三角形，
/// 與 kernel `export_stl` 輸出同格式，鏡像繞向已由 kernel 處理）＋名稱＋
/// 實際顯示色 hex＋材質預設引用。
pub struct GlbItem<'a> {
    pub tris: &'a [f32],
    pub name: &'a str,
    /// 實際顯示色（effective color）hex，如 "#8aa4c2"。
    pub color: &'a str,
    pub mat: Option<&'a MaterialSpec>,
    /// 已解析的自訂材質定義（0.29.0）；有值時 PBR 數值以此為準
    /// （貼圖寫回在步驟 5 匯入往返時補）。
    pub custom: Option<&'a CustomMaterial>,
    /// 開放曲面（NURBS capped=false）寫 doubleSided，其餘 false。
    pub double_sided: bool,
}

/// sRGB 分量（0..=1）轉 linear（glTF baseColorFactor 是 linear）。
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// linear 分量轉回 sRGB（GLB 匯入用，步驟 5）。
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

struct MaterialKey {
    color: String,
    metallic: u32,
    roughness: u32,
    opacity: u32,
    clearcoat: u32,
    double_sided: bool,
    /// 自訂材質 id（有值時數值已含在上列欄位，id 區分同數值不同名）。
    custom_id: Option<String>,
}

impl PartialEq for MaterialKey {
    fn eq(&self, other: &Self) -> bool {
        self.color == other.color
            && self.metallic == other.metallic
            && self.roughness == other.roughness
            && self.opacity == other.opacity
            && self.clearcoat == other.clearcoat
            && self.double_sided == other.double_sided
            && self.custom_id == other.custom_id
    }
}
impl Eq for MaterialKey {}
impl std::hash::Hash for MaterialKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.color.hash(state);
        self.metallic.hash(state);
        self.roughness.hash(state);
        self.opacity.hash(state);
        self.clearcoat.hash(state);
        self.double_sided.hash(state);
        self.custom_id.hash(state);
    }
}

/// 解析一個物件的材質數值：無材質引用時用 default 預設的
/// metalness/roughness/opacity/clearcoat（glTF 預設 metallic=1 不能直接省略）。
/// f32 轉 JSON 數字並四捨五入到小數 6 位，避免長小數尾巴。
fn num(v: f32) -> f64 {
    (f64::from(v) * 1e6).round() / 1e6
}

fn resolve_material(item: &GlbItem) -> (MaterialKey, Value) {
    if let Some(c) = item.custom {
        let key = MaterialKey {
            color: c.display_hex(),
            metallic: c.metallic.to_bits(),
            roughness: c.roughness.to_bits(),
            opacity: c.opacity().to_bits(),
            clearcoat: c.clearcoat.to_bits(),
            double_sided: c.double_sided || item.double_sided,
            custom_id: Some(c.id.clone()),
        };
        let mut mat = Map::new();
        mat.insert("name".into(), json!(c.name));
        mat.insert(
            "pbrMetallicRoughness".into(),
            json!({
                "baseColorFactor": [num(c.base_color[0]), num(c.base_color[1]), num(c.base_color[2]), num(c.base_color[3])],
                "metallicFactor": num(c.metallic),
                "roughnessFactor": num(c.roughness),
            }),
        );
        match c.alpha_mode {
            AlphaMode::Blend => {
                mat.insert("alphaMode".into(), json!("BLEND"));
            }
            AlphaMode::Mask { cutoff } => {
                mat.insert("alphaMode".into(), json!("MASK"));
                mat.insert("alphaCutoff".into(), json!(num(cutoff)));
            }
            AlphaMode::Opaque => {}
        }
        if c.emissive.iter().any(|v| *v != 0.0) {
            mat.insert(
                "emissiveFactor".into(),
                json!([num(c.emissive[0]), num(c.emissive[1]), num(c.emissive[2])]),
            );
        }
        if c.double_sided || item.double_sided {
            mat.insert("doubleSided".into(), json!(true));
        }
        if c.clearcoat > 0.0 {
            mat.insert(
                "extensions".into(),
                json!({ "KHR_materials_clearcoat": {
                    "clearcoatFactor": num(c.clearcoat),
                    "clearcoatRoughnessFactor": num(c.clearcoat_roughness),
                } }),
            );
        }
        return (key, Value::Object(mat));
    }
    let preset = match item.mat {
        Some(m) => material_preset(&m.preset),
        None => material_preset("default"),
    };
    let key = MaterialKey {
        color: item.color.to_ascii_lowercase(),
        metallic: preset.metalness.to_bits(),
        roughness: preset.roughness.to_bits(),
        opacity: preset.opacity.to_bits(),
        clearcoat: preset.clearcoat.to_bits(),
        double_sided: item.double_sided,
        custom_id: None,
    };
    let [r, g, b] = parse_hex_color(item.color);
    let mut mat = Map::new();
    mat.insert("name".into(), json!(preset.id));
    mat.insert(
        "pbrMetallicRoughness".into(),
        json!({
            "baseColorFactor": [num(srgb_to_linear(r)), num(srgb_to_linear(g)), num(srgb_to_linear(b)), num(preset.opacity)],
            "metallicFactor": num(preset.metalness),
            "roughnessFactor": num(preset.roughness),
        }),
    );
    if preset.opacity < 1.0 {
        mat.insert("alphaMode".into(), json!("BLEND"));
    }
    if item.double_sided {
        mat.insert("doubleSided".into(), json!(true));
    }
    if preset.clearcoat > 0.0 {
        mat.insert(
            "extensions".into(),
            json!({ "KHR_materials_clearcoat": { "clearcoatFactor": num(preset.clearcoat) } }),
        );
    }
    (key, Value::Object(mat))
}

/// 焊接三角形 soup 並算折角平滑法向（35°，比照顯示網格），
/// 回傳 (positions mm, normals, indices)。同頂點不同法向（銳邊）拆開。
fn weld_with_normals(tris: &[f32]) -> (Vec<f32>, Vec<f32>, Vec<u32>) {
    let welded = weld_mesh(tris, 1e-6);
    let p = &welded.positions;
    let idx = &welded.indices;
    let nt = idx.len() / 3;
    let nv = p.len() / 3;
    let mut face_normals = vec![0.0f32; nt * 3];
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let (a, b, c) = (tri[0] as usize * 3, tri[1] as usize * 3, tri[2] as usize * 3);
        let (ux, uy, uz) = (p[b] - p[a], p[b + 1] - p[a + 1], p[b + 2] - p[a + 2]);
        let (vx, vy, vz) = (p[c] - p[a], p[c + 1] - p[a + 1], p[c + 2] - p[a + 2]);
        let (mut nx, mut ny, mut nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
        let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-12);
        nx /= l;
        ny /= l;
        nz /= l;
        face_normals[t * 3] = nx;
        face_normals[t * 3 + 1] = ny;
        face_normals[t * 3 + 2] = nz;
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        adj[tri[0] as usize].push(t);
        adj[tri[1] as usize].push(t);
        adj[tri[2] as usize].push(t);
    }
    let cos_thr = 35.0f32.to_radians().cos();
    let mut positions: Vec<f32> = Vec::new();
    let mut normals: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(idx.len());
    // (焊接頂點, 法向量化) → 輸出頂點，銳邊兩側法向不同自然拆開
    let mut cache: HashMap<(u32, [i32; 3]), u32> = HashMap::new();
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let n0 = [face_normals[t * 3], face_normals[t * 3 + 1], face_normals[t * 3 + 2]];
        for &vid in tri {
            let mut s = [0.0f32; 3];
            for &t2 in &adj[vid as usize] {
                let n1 = [face_normals[t2 * 3], face_normals[t2 * 3 + 1], face_normals[t2 * 3 + 2]];
                if n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2] >= cos_thr {
                    s[0] += n1[0];
                    s[1] += n1[1];
                    s[2] += n1[2];
                }
            }
            let l = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
            let n = if l > 1e-12 { [s[0] / l, s[1] / l, s[2] / l] } else { n0 };
            let q = [
                (n[0] * 4096.0).round() as i32,
                (n[1] * 4096.0).round() as i32,
                (n[2] * 4096.0).round() as i32,
            ];
            let out_id = *cache.entry((vid, q)).or_insert_with(|| {
                let id = (positions.len() / 3) as u32;
                positions.extend_from_slice(&p[vid as usize * 3..vid as usize * 3 + 3]);
                normals.extend_from_slice(&n);
                id
            });
            indices.push(out_id);
        }
    }
    (positions, normals, indices)
}

/// 把物件清單寫成 GLB bytes。空三角形物件跳過；全部為空回錯誤。
pub fn write_glb(items: &[GlbItem]) -> Result<Vec<u8>, String> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut material_ids: HashMap<MaterialKey, usize> = HashMap::new();
    let mut uses_clearcoat = false;

    let mut push_view = |bin: &mut Vec<u8>, bytes: &[u8], target: u32| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
            "target": target,
        }));
        buffer_views.len() - 1
    };

    for item in items {
        if item.tris.len() < 9 {
            continue;
        }
        let (positions_mm, normals_mm, indices) = weld_with_normals(item.tris);
        if indices.is_empty() {
            continue;
        }
        // mm Z-up → 公尺 Y-up：(x, y, z) → (x, z, -y) / 1000；法向同旋轉
        let mut pos_bytes: Vec<u8> = Vec::with_capacity(positions_mm.len() * 4);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in positions_mm.chunks_exact(3) {
            let q = [p[0] / 1000.0, p[2] / 1000.0, -p[1] / 1000.0];
            for c in 0..3 {
                min[c] = min[c].min(q[c]);
                max[c] = max[c].max(q[c]);
                pos_bytes.extend_from_slice(&q[c].to_le_bytes());
            }
        }
        let mut nrm_bytes: Vec<u8> = Vec::with_capacity(normals_mm.len() * 4);
        for n in normals_mm.chunks_exact(3) {
            for v in [n[0], n[2], -n[1]] {
                nrm_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut idx_bytes: Vec<u8> = Vec::with_capacity(indices.len() * 4);
        for i in &indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }
        let pos_view = push_view(&mut bin, &pos_bytes, 34962); // ARRAY_BUFFER
        let nrm_view = push_view(&mut bin, &nrm_bytes, 34962);
        let idx_view = push_view(&mut bin, &idx_bytes, 34963); // ELEMENT_ARRAY_BUFFER
        let pos_acc = accessors.len();
        accessors.push(json!({
            "bufferView": pos_view, "componentType": 5126, "count": positions_mm.len() / 3,
            "type": "VEC3", "min": min, "max": max,
        }));
        let nrm_acc = accessors.len();
        accessors.push(json!({
            "bufferView": nrm_view, "componentType": 5126, "count": normals_mm.len() / 3, "type": "VEC3",
        }));
        let idx_acc = accessors.len();
        accessors.push(json!({
            "bufferView": idx_view, "componentType": 5125, "count": indices.len(), "type": "SCALAR",
        }));

        let (key, material) = resolve_material(item);
        let material_id = *material_ids.entry(key).or_insert_with(|| {
            if material.get("extensions").is_some() {
                uses_clearcoat = true;
            }
            materials.push(material);
            materials.len() - 1
        });

        let mesh_id = meshes.len();
        meshes.push(json!({
            "name": item.name,
            "primitives": [{
                "attributes": { "POSITION": pos_acc, "NORMAL": nrm_acc },
                "indices": idx_acc,
                "material": material_id,
            }],
        }));
        nodes.push(json!({ "name": item.name, "mesh": mesh_id }));
    }
    if nodes.is_empty() {
        return Err("沒有可以匯出的實體".into());
    }

    let node_ids: Vec<usize> = (0..nodes.len()).collect();
    let mut root = Map::new();
    root.insert(
        "asset".into(),
        json!({ "version": "2.0", "generator": concat!("Drawing123D ", env!("CARGO_PKG_VERSION")) }),
    );
    root.insert("scene".into(), json!(0));
    root.insert("scenes".into(), json!([{ "nodes": node_ids }]));
    root.insert("nodes".into(), Value::Array(nodes));
    root.insert("meshes".into(), Value::Array(meshes));
    root.insert("materials".into(), Value::Array(materials));
    root.insert("accessors".into(), Value::Array(accessors));
    root.insert("bufferViews".into(), Value::Array(buffer_views));
    root.insert("buffers".into(), json!([{ "byteLength": bin.len() }]));
    if uses_clearcoat {
        root.insert("extensionsUsed".into(), json!(["KHR_materials_clearcoat"]));
    }
    let mut json_bytes = serde_json::to_vec(&Value::Object(root)).map_err(|e| e.to_string())?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out: Vec<u8> = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    Ok(out)
}

#[cfg(test)]
mod tests {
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
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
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
        let item = GlbItem { tris: &tris, name: "方塊", color: "#8aa4c2", mat: None, custom: None, double_sided: false };
        let bytes = write_glb(&[item]).unwrap();
        let (root, bin) = parse(&bytes);
        assert_eq!(root["asset"]["version"], "2.0");
        assert_eq!(root["nodes"][0]["name"], "方塊");
        assert_eq!(root["meshes"][0]["name"], "方塊");
        // POSITION accessor min/max：x -0.005..0.005、y（原 z）0..0.03、z（原 -y）-0.01..0.01
        let acc = &root["accessors"][0];
        let min: Vec<f64> = acc["min"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let max: Vec<f64> = acc["max"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert!((min[0] + 0.005).abs() < 1e-6 && (max[0] - 0.005).abs() < 1e-6, "{min:?} {max:?}");
        assert!(min[1].abs() < 1e-6 && (max[1] - 0.03).abs() < 1e-6, "{min:?} {max:?}");
        assert!((min[2] + 0.01).abs() < 1e-6 && (max[2] - 0.01).abs() < 1e-6, "{min:?} {max:?}");
        // 銳邊拆頂點：方塊 24 頂點、36 index
        assert_eq!(acc["count"], 24);
        assert_eq!(root["accessors"][2]["count"], 36);
        // 頂面法向原 +z → glTF +y
        let normals = accessor_f32s(&root, bin, 1);
        assert!(normals.chunks_exact(3).any(|n| (n[1] - 1.0).abs() < 1e-6), "應有 +y 法向");
        assert!(normals.chunks_exact(3).all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-5));
    }

    #[test]
    fn glb_顏色_srgb_轉_linear() {
        // #ffffff → 1.0；#808080（0.502 sRGB）→ 約 0.2158 linear
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
        assert!((srgb_to_linear(128.0 / 255.0) - 0.2158).abs() < 1e-3);
        assert!((linear_to_srgb(srgb_to_linear(0.3)) - 0.3).abs() < 1e-6);
        let tris = box_tris();
        let item = GlbItem { tris: &tris, name: "灰", color: "#808080", mat: None, custom: None, double_sided: false };
        let (root, _) = parse(&write_glb(&[item]).unwrap());
        let f = &root["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"];
        assert!((f[0].as_f64().unwrap() - 0.2158).abs() < 1e-3, "{f}");
        assert_eq!(f[3], 1.0);
        // 無材質引用：default 預設 metalness/roughness 明寫（glTF 預設 metallic=1）
        assert_eq!(root["materials"][0]["pbrMetallicRoughness"]["metallicFactor"], 0.05);
        assert_eq!(root["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"], 0.55);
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
            GlbItem { tris: &tris, name: "甲", color: "#ff0000", mat: None, custom: None, double_sided: false },
            GlbItem { tris: &tris, name: "乙", color: "#FF0000", mat: None, custom: None, double_sided: false },
        ];
        let glass_spec = glass.map(|p| MaterialSpec { preset: p.id.into(), overlay: false, custom: None });
        let gloss_spec = gloss.map(|p| MaterialSpec { preset: p.id.into(), overlay: false, custom: None });
        if let Some(s) = &glass_spec {
            items.push(GlbItem { tris: &tris, name: "丙", color: "#00ff00", mat: Some(s), custom: None, double_sided: true });
        }
        if let Some(s) = &gloss_spec {
            items.push(GlbItem { tris: &tris, name: "丁", color: "#0000ff", mat: Some(s), custom: None, double_sided: false });
        }
        let (root, _) = parse(&write_glb(&items).unwrap());
        // 甲乙同色同材質去重
        assert_eq!(root["meshes"][0]["primitives"][0]["material"], root["meshes"][1]["primitives"][0]["material"]);
        let mats = root["materials"].as_array().unwrap();
        if glass.is_some() {
            assert!(mats.iter().any(|m| m["alphaMode"] == "BLEND" && m["doubleSided"] == true), "{mats:?}");
        }
        if gloss.is_some() {
            assert_eq!(root["extensionsUsed"][0], "KHR_materials_clearcoat");
            assert!(mats.iter().any(|m| m["extensions"]["KHR_materials_clearcoat"]["clearcoatFactor"].as_f64().unwrap_or(0.0) > 0.0));
        }
    }

    #[test]
    fn glb_空物件跳過全空報錯() {
        let tris = box_tris();
        let empty: &[f32] = &[];
        let items = [
            GlbItem { tris: empty, name: "空", color: "#ffffff", mat: None, custom: None, double_sided: false },
            GlbItem { tris: &tris, name: "實", color: "#ffffff", mat: None, custom: None, double_sided: false },
        ];
        let (root, _) = parse(&write_glb(&items).unwrap());
        assert_eq!(root["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(root["nodes"][0]["name"], "實");
        let only_empty = [GlbItem { tris: empty, name: "空", color: "#ffffff", mat: None, custom: None, double_sided: false }];
        assert!(write_glb(&only_empty).is_err());
    }
}
