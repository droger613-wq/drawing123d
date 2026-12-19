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
use crate::{AlphaMode, CustomMaterial, ExportItem, Geom, MaterialSpec, StoredTexture, TextureRef};
use serde_json::{Map, Value, json};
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
    /// 與三角形 soup 頂點對齊的 UV（每頂點 2 個 f32，0.29.0 匯入保留）；
    /// 有值時寫 TEXCOORD_0，焊接以位置＋UV 為鍵保留接縫。
    pub uv: Option<&'a [f32]>,
    /// 文件級保留貼圖（custom 槽位以 id 引用）；匯出原樣嵌入 BIN，
    /// 不重新編碼（無損往返）。
    pub textures: &'a [StoredTexture],
}

/// 網格物件（Geom::Mesh）含 UV 時的 soup＋UV：套世界矩陣烘頂點，
/// 鏡像矩陣（det<0）翻繞向。非網格或無 UV 回 None（呼叫端走 kernel）。
pub fn mesh_uv_soup(item: &ExportItem) -> Option<(Vec<f32>, Vec<f32>)> {
    let Geom::Mesh {
        data,
        uv: Some(uv_b64),
        ..
    } = &item.geom
    else {
        return None;
    };
    let mesh = crate::decode_mesh_b64(data).ok()?;
    let uv_bytes = crate::b64::decode(uv_b64).ok()?;
    if uv_bytes.len() < mesh.positions.len() / 3 * 8 {
        return None;
    }
    let uv_all: Vec<f32> = uv_bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let m = &item.world; // column-major
    let det = m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9])
        + m[8] * (m[1] * m[6] - m[2] * m[5]);
    let mut tris = Vec::with_capacity(mesh.indices.len() * 3);
    let mut uv = Vec::with_capacity(mesh.indices.len() * 2);
    for tri in mesh.indices.chunks_exact(3) {
        let order = if det < 0.0 {
            [tri[0], tri[2], tri[1]]
        } else {
            [tri[0], tri[1], tri[2]]
        };
        for &vid in &order {
            let (x, y, z) = (
                f64::from(mesh.positions[vid as usize * 3]),
                f64::from(mesh.positions[vid as usize * 3 + 1]),
                f64::from(mesh.positions[vid as usize * 3 + 2]),
            );
            tris.push((m[0] * x + m[4] * y + m[8] * z + m[12]) as f32);
            tris.push((m[1] * x + m[5] * y + m[9] * z + m[13]) as f32);
            tris.push((m[2] * x + m[6] * y + m[10] * z + m[14]) as f32);
            uv.push(uv_all[vid as usize * 2]);
            uv.push(uv_all[vid as usize * 2 + 1]);
        }
    }
    Some((tris, uv))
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
fn weld_with_normals(tris: &[f32], uv: Option<&[f32]>) -> (Vec<f32>, Vec<f32>, Vec<u32>, Vec<f32>) {
    // 有 UV 時焊接鍵含 UV（接縫不合併）；soup 來自索引網格展開，
    // 位置位元完全相同，用位元鍵即可。無 UV 走既有容差焊接。
    let (welded_pos, welded_uv, welded_idx);
    let (p, idx): (&Vec<f32>, &Vec<u32>) =
        if let Some(uv) = uv.filter(|u| u.len() * 3 >= tris.len() * 2) {
            let mut map: HashMap<([u32; 3], [u32; 2]), u32> = HashMap::new();
            let mut pos: Vec<f32> = Vec::new();
            let mut uvs: Vec<f32> = Vec::new();
            let mut indices: Vec<u32> = Vec::with_capacity(tris.len() / 3);
            for (i, v) in tris.chunks_exact(3).enumerate() {
                let key = (
                    [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()],
                    [uv[i * 2].to_bits(), uv[i * 2 + 1].to_bits()],
                );
                let id = *map.entry(key).or_insert_with(|| {
                    let id = (pos.len() / 3) as u32;
                    pos.extend_from_slice(v);
                    uvs.extend_from_slice(&uv[i * 2..i * 2 + 2]);
                    id
                });
                indices.push(id);
            }
            welded_pos = pos;
            welded_uv = uvs;
            welded_idx = indices;
            (&welded_pos, &welded_idx)
        } else {
            let welded = weld_mesh(tris, 1e-6);
            welded_pos = welded.positions;
            welded_uv = Vec::new();
            welded_idx = welded.indices;
            (&welded_pos, &welded_idx)
        };
    let nt = idx.len() / 3;
    let nv = p.len() / 3;
    let mut face_normals = vec![0.0f32; nt * 3];
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let (a, b, c) = (
            tri[0] as usize * 3,
            tri[1] as usize * 3,
            tri[2] as usize * 3,
        );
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
    let mut out_uv: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(idx.len());
    // (焊接頂點, 法向量化) → 輸出頂點，銳邊兩側法向不同自然拆開
    let mut cache: HashMap<(u32, [i32; 3]), u32> = HashMap::new();
    for (t, tri) in idx.chunks_exact(3).enumerate() {
        let n0 = [
            face_normals[t * 3],
            face_normals[t * 3 + 1],
            face_normals[t * 3 + 2],
        ];
        for &vid in tri {
            let mut s = [0.0f32; 3];
            for &t2 in &adj[vid as usize] {
                let n1 = [
                    face_normals[t2 * 3],
                    face_normals[t2 * 3 + 1],
                    face_normals[t2 * 3 + 2],
                ];
                if n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2] >= cos_thr {
                    s[0] += n1[0];
                    s[1] += n1[1];
                    s[2] += n1[2];
                }
            }
            let l = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
            let n = if l > 1e-12 {
                [s[0] / l, s[1] / l, s[2] / l]
            } else {
                n0
            };
            let q = [
                (n[0] * 4096.0).round() as i32,
                (n[1] * 4096.0).round() as i32,
                (n[2] * 4096.0).round() as i32,
            ];
            let out_id = *cache.entry((vid, q)).or_insert_with(|| {
                let id = (positions.len() / 3) as u32;
                positions.extend_from_slice(&p[vid as usize * 3..vid as usize * 3 + 3]);
                normals.extend_from_slice(&n);
                if !welded_uv.is_empty() {
                    out_uv.extend_from_slice(&welded_uv[vid as usize * 2..vid as usize * 2 + 2]);
                }
                id
            });
            indices.push(out_id);
        }
    }
    (positions, normals, indices, out_uv)
}

fn push_view(
    bin: &mut Vec<u8>,
    views: &mut Vec<Value>,
    bytes: &[u8],
    target: Option<u32>,
) -> usize {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let offset = bin.len();
    bin.extend_from_slice(bytes);
    let mut view = Map::new();
    view.insert("buffer".into(), json!(0));
    view.insert("byteOffset".into(), json!(offset));
    view.insert("byteLength".into(), json!(bytes.len()));
    if let Some(t) = target {
        view.insert("target".into(), json!(t));
    }
    views.push(Value::Object(view));
    views.len() - 1
}

/// GLB 寫出的共用狀態：BIN、accessor、網格與材質（同材質共用）。
/// 靜態匯出（[`write_glb`]）與含階層動畫的匯出（[`write_glb_scene`]）共用。
#[derive(Default)]
struct GlbWriter {
    bin: Vec<u8>,
    buffer_views: Vec<Value>,
    accessors: Vec<Value>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    material_ids: HashMap<MaterialKey, usize>,
    uses_clearcoat: bool,
    uses_tex_transform: bool,
    images: Vec<Value>,
    textures_json: Vec<Value>,
    image_ids: HashMap<String, usize>,
}

impl GlbWriter {
    /// 加入一個網格（mm Z-up 的三角形 soup，換成公尺 Y-up），回傳 mesh 索引。
    /// 三角形不足或焊接後為空回 `None`。
    fn add_mesh(&mut self, item: &GlbItem) -> Option<usize> {
        if item.tris.len() < 9 {
            return None;
        }
        let (positions_mm, normals_mm, indices, uvs) = weld_with_normals(item.tris, item.uv);
        if indices.is_empty() {
            return None;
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
        let pos_view = push_view(
            &mut self.bin,
            &mut self.buffer_views,
            &pos_bytes,
            Some(34962),
        ); // ARRAY_BUFFER
        let nrm_view = push_view(
            &mut self.bin,
            &mut self.buffer_views,
            &nrm_bytes,
            Some(34962),
        );
        let idx_view = push_view(
            &mut self.bin,
            &mut self.buffer_views,
            &idx_bytes,
            Some(34963),
        ); // ELEMENT_ARRAY_BUFFER
        let pos_acc = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": pos_view, "componentType": 5126, "count": positions_mm.len() / 3,
            "type": "VEC3", "min": min, "max": max,
        }));
        let nrm_acc = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": nrm_view, "componentType": 5126, "count": normals_mm.len() / 3, "type": "VEC3",
        }));
        let idx_acc = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": idx_view, "componentType": 5125, "count": indices.len(), "type": "SCALAR",
        }));
        let uv_acc = if uvs.len() * 3 == positions_mm.len() * 2 && !uvs.is_empty() {
            let mut uv_bytes: Vec<u8> = Vec::with_capacity(uvs.len() * 4);
            for v in &uvs {
                uv_bytes.extend_from_slice(&v.to_le_bytes());
            }
            let uv_view = push_view(
                &mut self.bin,
                &mut self.buffer_views,
                &uv_bytes,
                Some(34962),
            );
            let acc = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": uv_view, "componentType": 5126, "count": uvs.len() / 2, "type": "VEC2",
            }));
            Some(acc)
        } else {
            None
        };

        let (key, mut material) = resolve_material(item);
        let material_id = match self.material_ids.get(&key) {
            Some(&id) => id,
            None => {
                if material.get("extensions").is_some() {
                    self.uses_clearcoat = true;
                }
                // 自訂材質貼圖槽位：原樣嵌入 BIN（不重新編碼，無損往返）
                if let Some(custom) = item.custom {
                    let slots: [(&str, bool, &Option<TextureRef>); 5] = [
                        ("baseColorTexture", true, &custom.textures.base_color),
                        (
                            "metallicRoughnessTexture",
                            true,
                            &custom.textures.metallic_roughness,
                        ),
                        ("normalTexture", false, &custom.textures.normal),
                        ("emissiveTexture", false, &custom.textures.emissive),
                        ("occlusionTexture", false, &custom.textures.occlusion),
                    ];
                    for (slot, in_pbr, tref) in slots {
                        let Some(tref) = tref else { continue };
                        let Some(stored) = item.textures.iter().find(|t| t.id == tref.texture)
                        else {
                            return None;
                        };
                        let Ok(bytes) = crate::b64::decode(&stored.data) else {
                            return None;
                        };
                        let image_id = match self.image_ids.get(&stored.id) {
                            Some(&id) => id,
                            None => {
                                let view =
                                    push_view(&mut self.bin, &mut self.buffer_views, &bytes, None);
                                let mut image = Map::new();
                                image.insert("bufferView".into(), json!(view));
                                image.insert("mimeType".into(), json!(stored.mime));
                                if let Some(name) = &stored.name {
                                    image.insert("name".into(), json!(name));
                                }
                                self.images.push(Value::Object(image));
                                self.textures_json
                                    .push(json!({ "source": self.images.len() - 1 }));
                                self.image_ids
                                    .insert(stored.id.clone(), self.textures_json.len() - 1);
                                self.textures_json.len() - 1
                            }
                        };
                        let mut tex = Map::new();
                        tex.insert("index".into(), json!(image_id));
                        if tref.tex_coord != 0 {
                            tex.insert("texCoord".into(), json!(tref.tex_coord));
                        }
                        if let Some(tr) = &tref.transform {
                            self.uses_tex_transform = true;
                            tex.insert(
                                "extensions".into(),
                                json!({ "KHR_texture_transform": {
                                    "offset": [num(tr.offset[0]), num(tr.offset[1])],
                                    "rotation": num(tr.rotation),
                                    "scale": [num(tr.scale[0]), num(tr.scale[1])],
                                } }),
                            );
                        }
                        if in_pbr {
                            if let Some(pbr) = material
                                .as_object_mut()
                                .and_then(|m| m.get_mut("pbrMetallicRoughness"))
                                .and_then(|v| v.as_object_mut())
                            {
                                pbr.insert(slot.into(), Value::Object(tex));
                            }
                        } else if let Some(m) = material.as_object_mut() {
                            m.insert(slot.into(), Value::Object(tex));
                        }
                    }
                }
                self.materials.push(material);
                let id = self.materials.len() - 1;
                self.material_ids.insert(key, id);
                id
            }
        };

        let mut attributes = Map::new();
        attributes.insert("POSITION".into(), json!(pos_acc));
        attributes.insert("NORMAL".into(), json!(nrm_acc));
        if let Some(acc) = uv_acc {
            attributes.insert("TEXCOORD_0".into(), json!(acc));
        }
        let mesh_id = self.meshes.len();
        self.meshes.push(json!({
            "name": item.name,
            "primitives": [{
                "attributes": Value::Object(attributes),
                "indices": idx_acc,
                "material": material_id,
            }],
        }));
        Some(mesh_id)
    }

    /// 浮點 accessor（動畫取樣器用，不設 buffer target）。
    fn push_f32(&mut self, data: &[f32], ty: &str, count: usize, minmax: bool) -> usize {
        let mut bytes: Vec<u8> = Vec::with_capacity(data.len() * 4);
        for v in data {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let view = push_view(&mut self.bin, &mut self.buffer_views, &bytes, None);
        let mut acc = Map::new();
        acc.insert("bufferView".into(), json!(view));
        acc.insert("componentType".into(), json!(5126));
        acc.insert("count".into(), json!(count));
        acc.insert("type".into(), json!(ty));
        if minmax && !data.is_empty() {
            let w = data.len() / count.max(1);
            let mut min = vec![f32::INFINITY; w];
            let mut max = vec![f32::NEG_INFINITY; w];
            for c in data.chunks_exact(w) {
                for k in 0..w {
                    min[k] = min[k].min(c[k]);
                    max[k] = max[k].max(c[k]);
                }
            }
            acc.insert("min".into(), json!(min));
            acc.insert("max".into(), json!(max));
        }
        self.accessors.push(Value::Object(acc));
        self.accessors.len() - 1
    }

    /// 組成 GLB：`nodes`、場景根節點與其他頂層欄位（如 `animations`）。
    fn finish(
        mut self,
        nodes: Vec<Value>,
        roots: Vec<usize>,
        extra: Map<String, Value>,
    ) -> Result<Vec<u8>, String> {
        let mut root = Map::new();
        root.insert(
            "asset".into(),
            json!({ "version": "2.0", "generator": concat!("Drawing123D ", env!("CARGO_PKG_VERSION")) }),
        );
        root.insert("scene".into(), json!(0));
        root.insert("scenes".into(), json!([{ "nodes": roots }]));
        root.insert("nodes".into(), Value::Array(nodes));
        root.insert("meshes".into(), Value::Array(self.meshes));
        root.insert("materials".into(), Value::Array(self.materials));
        root.insert("accessors".into(), Value::Array(self.accessors));
        root.insert("bufferViews".into(), Value::Array(self.buffer_views));
        root.insert("buffers".into(), json!([{ "byteLength": self.bin.len() }]));
        if !self.images.is_empty() {
            root.insert("images".into(), Value::Array(self.images));
            root.insert("textures".into(), Value::Array(self.textures_json));
        }
        let mut extensions_used: Vec<Value> = Vec::new();
        if self.uses_clearcoat {
            extensions_used.push(json!("KHR_materials_clearcoat"));
        }
        if self.uses_tex_transform {
            extensions_used.push(json!("KHR_texture_transform"));
        }
        if !extensions_used.is_empty() {
            root.insert("extensionsUsed".into(), Value::Array(extensions_used));
        }
        root.extend(extra);
        let mut json_bytes = serde_json::to_vec(&Value::Object(root)).map_err(|e| e.to_string())?;
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let bin = self.bin;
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
}

/// 把物件清單寫成 GLB bytes（世界座標烘進頂點，每物件一個節點）。
/// 空三角形物件跳過；全部為空回錯誤。
pub fn write_glb(items: &[GlbItem]) -> Result<Vec<u8>, String> {
    let mut w = GlbWriter::default();
    let mut nodes: Vec<Value> = Vec::new();
    for item in items {
        if let Some(mesh_id) = w.add_mesh(item) {
            nodes.push(json!({ "name": item.name, "mesh": mesh_id }));
        }
    }
    if nodes.is_empty() {
        return Err("沒有可以匯出的實體".into());
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    w.finish(nodes, roots, Map::new())
}

/// 含階層與動畫的 GLB 場景的一個節點（規劃 6.1）。`local` 是父層座標中的
/// 局部矩陣（mm、Z 向上，欄優先）；寫出時換成公尺、Y 向上。
#[derive(Clone, Debug)]
pub struct GlbSceneNode {
    pub name: String,
    pub parent: Option<usize>,
    pub local: [f64; 16],
    /// `write_glb_scene` 的 `meshes` 索引；同一網格可被多個節點共用。
    pub mesh: Option<usize>,
}

/// 動畫軌道的屬性。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlbPath {
    Translation,
    Rotation,
    Scale,
}

impl GlbPath {
    fn name(self) -> &'static str {
        match self {
            GlbPath::Translation => "translation",
            GlbPath::Rotation => "rotation",
            GlbPath::Scale => "scale",
        }
    }

    fn width(self) -> usize {
        if self == GlbPath::Rotation { 4 } else { 3 }
    }
}

/// 一條動畫軌道（值仍是 mm、Z 向上的局部 TRS：位置 3、四元數 xyzw 4、縮放 3）。
#[derive(Clone, Debug)]
pub struct GlbChannel {
    pub node: usize,
    pub path: GlbPath,
    pub times: Vec<f64>,
    pub values: Vec<f64>,
}

/// glTF `animations` 的一段。
#[derive(Clone, Debug)]
pub struct GlbAnimation {
    pub name: String,
    pub channels: Vec<GlbChannel>,
    /// 寫入 `extras`（播放模式、原段長等，檢視器讀取）。
    pub extras: Value,
}

/// mm Z-up → 公尺 Y-up：位置 `(x, y, z) → (x, z, -y) / 1000`。
pub fn to_gltf_translation(p: [f64; 3]) -> [f64; 3] {
    [p[0] / 1000.0, p[2] / 1000.0, -p[1] / 1000.0]
}

/// 旋轉的軸向量跟著換軸（繞 X -90° 的共軛），`[x, y, z, w]`。
pub fn to_gltf_rotation(q: [f64; 4]) -> [f64; 4] {
    [q[0], q[2], -q[1], q[3]]
}

/// 沿物件軸的縮放：Y、Z 對調。
pub fn to_gltf_scale(s: [f64; 3]) -> [f64; 3] {
    [s[0], s[2], s[1]]
}

/// 局部矩陣換座標：`C·L·C⁻¹`，C = 繞 X -90° 再縮成公尺。
fn to_gltf_matrix(m: &[f64; 16]) -> [f64; 16] {
    // 欄優先；R 把 e_y → -e_z、e_z → e_y
    let map = |v: [f64; 3]| [v[0], v[2], -v[1]];
    let mut out = [0.0; 16];
    // 新座標第 j 欄 = R · L · Rᵀ · e_j；Rᵀ e_j 依序是 e_x、-e_z、e_y
    let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
    let neg = |v: [f64; 3]| [-v[0], -v[1], -v[2]];
    let cols = [map(col(0)), map(neg(col(2))), map(col(1))];
    for (j, c) in cols.iter().enumerate() {
        out[j * 4] = c[0];
        out[j * 4 + 1] = c[1];
        out[j * 4 + 2] = c[2];
    }
    let t = to_gltf_translation([m[12], m[13], m[14]]);
    out[12] = t[0];
    out[13] = t[1];
    out[14] = t[2];
    out[15] = 1.0;
    out
}

fn nums(v: &[f64]) -> Vec<f64> {
    v.iter().map(|x| num(*x as f32)).collect()
}

/// 寫出含父子階層、共用網格與多段動畫的 GLB。`meshes` 的三角形是各零件
/// 自己座標系（mm、Z 向上）；節點局部矩陣與動畫軌道同樣以 mm、Z 向上給，
/// 這裡統一換成公尺、Y 向上。受動畫控制的節點一律寫 TRS（glTF 規定），
/// 其他節點能精確分解成 TRS 就寫 TRS，否則寫矩陣。
pub fn write_glb_scene(
    meshes: &[GlbItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    extras: Option<Value>,
) -> Result<Vec<u8>, String> {
    let mut w = GlbWriter::default();
    let mesh_ids: Vec<Option<usize>> = meshes.iter().map(|m| w.add_mesh(m)).collect();
    if mesh_ids.iter().all(Option::is_none) {
        return Err("沒有可以匯出的實體".into());
    }
    let animated: std::collections::HashSet<usize> = animations
        .iter()
        .flat_map(|a| a.channels.iter().map(|c| c.node))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots: Vec<usize> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        match n.parent {
            Some(p) if p < nodes.len() && p != i => children[p].push(i),
            _ => roots.push(i),
        }
    }
    let mut out_nodes: Vec<Value> = Vec::with_capacity(nodes.len());
    for (i, n) in nodes.iter().enumerate() {
        let mut node = Map::new();
        node.insert("name".into(), json!(n.name));
        if let Some(mesh) = n.mesh.and_then(|m| mesh_ids.get(m).copied().flatten()) {
            node.insert("mesh".into(), json!(mesh));
        }
        if !children[i].is_empty() {
            node.insert("children".into(), json!(children[i]));
        }
        let (p, q, s, exact) = crate::anim::math::decompose(&n.local);
        let exact = exact
            && crate::anim::math::max_abs_diff(
                &crate::anim::math::trs(&crate::Transform { p, q, s }),
                &n.local,
            ) <= 1e-6 * n.local.iter().fold(1.0f64, |a, v| a.max(v.abs()));
        if exact || animated.contains(&i) {
            let (t, r, sc) = (
                to_gltf_translation(p),
                to_gltf_rotation(q),
                to_gltf_scale(s),
            );
            if t.iter().any(|v| *v != 0.0) {
                node.insert("translation".into(), json!(nums(&t)));
            }
            if r[3] != 1.0 {
                node.insert("rotation".into(), json!(nums(&r)));
            }
            if sc.iter().any(|v| *v != 1.0) {
                node.insert("scale".into(), json!(nums(&sc)));
            }
        } else {
            node.insert("matrix".into(), json!(nums(&to_gltf_matrix(&n.local))));
        }
        out_nodes.push(Value::Object(node));
    }

    let mut anims_json: Vec<Value> = Vec::new();
    for a in animations {
        let mut samplers: Vec<Value> = Vec::new();
        let mut channels: Vec<Value> = Vec::new();
        for c in &a.channels {
            let width = c.path.width();
            if c.times.is_empty()
                || c.values.len() != c.times.len() * width
                || c.node >= nodes.len()
            {
                continue;
            }
            let times: Vec<f32> = c.times.iter().map(|t| *t as f32).collect();
            let mut vals: Vec<f32> = Vec::with_capacity(c.values.len());
            for k in c.values.chunks_exact(width) {
                let conv: Vec<f64> = match c.path {
                    GlbPath::Translation => to_gltf_translation([k[0], k[1], k[2]]).to_vec(),
                    GlbPath::Rotation => to_gltf_rotation([k[0], k[1], k[2], k[3]]).to_vec(),
                    GlbPath::Scale => to_gltf_scale([k[0], k[1], k[2]]).to_vec(),
                };
                vals.extend(conv.iter().map(|v| *v as f32));
            }
            let input = w.push_f32(&times, "SCALAR", times.len(), true);
            let ty = if width == 4 { "VEC4" } else { "VEC3" };
            let output = w.push_f32(&vals, ty, times.len(), false);
            samplers.push(json!({ "input": input, "output": output, "interpolation": "LINEAR" }));
            channels.push(json!({
                "sampler": samplers.len() - 1,
                "target": { "node": c.node, "path": c.path.name() },
            }));
        }
        if channels.is_empty() {
            continue;
        }
        anims_json.push(json!({
            "name": a.name,
            "samplers": samplers,
            "channels": channels,
            "extras": a.extras,
        }));
    }
    let mut extra = Map::new();
    if !anims_json.is_empty() {
        extra.insert("animations".into(), Value::Array(anims_json));
    }
    if let Some(e) = extras {
        extra.insert("extras".into(), e);
    }
    w.finish(out_nodes, roots, extra)
}

// ===== GLB 匯入（0.29.0 步驟 5）=====

/// GLB 匯入的一個物件：已烘世界座標（mm、Z-up）的網格幾何＋名稱＋
/// 顯示色＋材質索引（指向 `GlbImport::materials`）。
#[derive(Clone, Debug)]
pub struct GlbImportItem {
    pub name: String,
    pub geom: Geom,
    pub color: String,
    pub material: Option<usize>,
}

/// GLB 解析結果：物件、自訂材質定義、保留貼圖與提示（不支援的
/// skin/animation/morph/擴充等）。材質/貼圖 id 是暫時值（`cm_glb…` /
/// `tex_glb…`），寫入文件時由 session 換成不衝突的新 id 並重映射引用。
#[derive(Clone, Debug, Default)]
pub struct GlbImport {
    pub items: Vec<GlbImportItem>,
    pub materials: Vec<CustomMaterial>,
    pub textures: Vec<StoredTexture>,
    pub warnings: Vec<String>,
}

fn get_arr<'a>(root: &'a Value, key: &str) -> &'a [Value] {
    root.get(key)
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[])
}

fn get_usize(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(|x| x.as_u64()).map(|x| x as usize)
}

fn get_f32(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key)
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
        .unwrap_or(default)
}

fn get_name(v: &Value) -> Option<String> {
    v.get("name")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// 讀 accessor 為 f32 清單（支援 normalized 整數、interleaved byteStride）。
fn read_accessor_f32(
    root: &Value,
    bin: &[u8],
    acc_idx: usize,
    comps: usize,
) -> Result<Vec<f32>, String> {
    let acc = get_arr(root, "accessors")
        .get(acc_idx)
        .ok_or("GLB accessor 索引超出範圍")?;
    if acc.get("sparse").is_some() {
        return Err("不支援 sparse accessor 的 GLB".into());
    }
    let count = get_usize(acc, "count").unwrap_or(0);
    let comp_type = get_usize(acc, "componentType").unwrap_or(0);
    let normalized = acc
        .get("normalized")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let Some(view_idx) = get_usize(acc, "bufferView") else {
        return Ok(vec![0.0; count * comps]); // 無 bufferView = 全零（glTF 規格）
    };
    let view = get_arr(root, "bufferViews")
        .get(view_idx)
        .ok_or("GLB bufferView 索引超出範圍")?;
    if get_usize(view, "buffer").unwrap_or(0) != 0 {
        return Err("不支援外部 buffer 的 GLB（只收 .glb 內嵌）".into());
    }
    let view_off = get_usize(view, "byteOffset").unwrap_or(0);
    let view_len = get_usize(view, "byteLength").unwrap_or(0);
    let stride = get_usize(view, "byteStride");
    let acc_off = get_usize(acc, "byteOffset").unwrap_or(0);
    let comp_size = match comp_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(format!("不支援的 GLB componentType {comp_type}")),
    };
    let elem = comp_size * comps;
    let step = stride.unwrap_or(elem);
    if step < elem {
        return Err("GLB byteStride 小於元素大小".into());
    }
    let mut out = Vec::with_capacity(count * comps);
    for i in 0..count {
        for c in 0..comps {
            let off = view_off + acc_off + i * step + c * comp_size;
            if off + comp_size > view_off + view_len || off + comp_size > bin.len() {
                return Err("GLB 資料截斷（accessor 超出 buffer）".into());
            }
            let b = &bin[off..off + comp_size];
            let v = match comp_type {
                5126 => f32::from_le_bytes(b.try_into().unwrap()),
                5125 => u32::from_le_bytes(b.try_into().unwrap()) as f32,
                5123 => {
                    let x = u16::from_le_bytes(b.try_into().unwrap()) as f32;
                    if normalized { x / 65535.0 } else { x }
                }
                5122 => {
                    let x = i16::from_le_bytes(b.try_into().unwrap()) as f32;
                    if normalized {
                        (x / 32767.0).max(-1.0)
                    } else {
                        x
                    }
                }
                5121 => {
                    let x = b[0] as f32;
                    if normalized { x / 255.0 } else { x }
                }
                _ => {
                    let x = b[0] as i8 as f32;
                    if normalized { (x / 127.0).max(-1.0) } else { x }
                }
            };
            out.push(v);
        }
    }
    Ok(out)
}

fn read_indices(root: &Value, bin: &[u8], acc_idx: usize) -> Result<Vec<u32>, String> {
    let acc = get_arr(root, "accessors")
        .get(acc_idx)
        .ok_or("GLB accessor 索引超出範圍")?;
    let count = get_usize(acc, "count").unwrap_or(0);
    let vals = read_accessor_f32(root, bin, acc_idx, 1)?;
    if vals.len() != count {
        return Err("GLB index 數量不符".into());
    }
    Ok(vals.iter().map(|v| *v as u32).collect())
}

/// column-major 4x4 相乘（a × b，先套 b 再套 a）。
fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn node_matrix(node: &Value) -> [f64; 16] {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_array()) {
        if m.len() == 16 {
            let mut out = [0.0f64; 16];
            for (i, v) in m.iter().enumerate() {
                out[i] = v.as_f64().unwrap_or(0.0);
            }
            return out;
        }
    }
    let t = node.get("translation").and_then(|v| v.as_array());
    let r = node.get("rotation").and_then(|v| v.as_array());
    let s = node.get("scale").and_then(|v| v.as_array());
    let tv = |i: usize, d: f64| {
        t.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(d)
    };
    let rv = |i: usize, d: f64| {
        r.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(d)
    };
    let sv = |i: usize| {
        s.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
    };
    let (x, y, z, w) = (rv(0, 0.0), rv(1, 0.0), rv(2, 0.0), rv(3, 1.0));
    let (sx, sy, sz) = (sv(0), sv(1), sv(2));
    // 四元數旋轉矩陣（column-major）× 縮放，平移放最後一欄
    [
        (1.0 - 2.0 * (y * y + z * z)) * sx,
        2.0 * (x * y + z * w) * sx,
        2.0 * (x * z - y * w) * sx,
        0.0,
        2.0 * (x * y - z * w) * sy,
        (1.0 - 2.0 * (x * x + z * z)) * sy,
        2.0 * (y * z + x * w) * sy,
        0.0,
        2.0 * (x * z + y * w) * sz,
        2.0 * (y * z - x * w) * sz,
        (1.0 - 2.0 * (x * x + y * y)) * sz,
        0.0,
        tv(0, 0.0),
        tv(1, 0.0),
        tv(2, 0.0),
        1.0,
    ]
}

fn parse_texture_ref(
    root: &Value,
    image_data: &HashMap<usize, (String, String, Option<String>)>,
    slot: Option<&Value>,
    textures: &mut Vec<StoredTexture>,
    tex_map: &mut HashMap<usize, Option<String>>,
    warnings: &mut Vec<String>,
) -> Option<TextureRef> {
    let slot = slot?;
    let tex_idx = get_usize(slot, "index")?;
    let stored_id = match tex_map.get(&tex_idx) {
        Some(id) => id.clone(),
        None => {
            let id = (|| -> Option<String> {
                let tex = get_arr(root, "textures").get(tex_idx)?;
                let img_idx = get_usize(tex, "source")?;
                let image = get_arr(root, "images").get(img_idx)?;
                if let Some(uri) = image.get("uri").and_then(|v| v.as_str()) {
                    // data URI 內嵌可收；外部檔不支援（只收 .glb）
                    let (mime, data) = uri.strip_prefix("data:")?.split_once(";base64,")?;
                    let id = format!("tex_glb{}", textures.len());
                    textures.push(StoredTexture {
                        id: id.clone(),
                        mime: mime.to_owned(),
                        data: data.to_owned(),
                        name: get_name(image),
                    });
                    return Some(id);
                }
                let (mime, data, name) = image_data.get(&img_idx)?;
                let id = format!("tex_glb{}", textures.len());
                textures.push(StoredTexture {
                    id: id.clone(),
                    mime: mime.clone(),
                    data: data.clone(),
                    name: name.clone(),
                });
                Some(id)
            })();
            if id.is_none() {
                warnings.push("有貼圖無法讀取（外部檔案或不支援的來源），已略過該貼圖".into());
            }
            tex_map.insert(tex_idx, id.clone());
            id
        }
    }?;
    let transform = slot
        .get("extensions")
        .and_then(|e| e.get("KHR_texture_transform"))
        .map(|tr| crate::TextureTransform {
            offset: [
                tr.get("offset")
                    .and_then(|a| a.get(0))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
                tr.get("offset")
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            ],
            rotation: get_f32(tr, "rotation", 0.0),
            scale: [
                tr.get("scale")
                    .and_then(|a| a.get(0))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
                tr.get("scale")
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
            ],
        });
    Some(TextureRef {
        texture: stored_id,
        tex_coord: get_usize(slot, "texCoord").unwrap_or(0) as u32,
        transform,
    })
}

/// 解析 GLB bytes（glTF 2.0 binary，只收 .glb 內嵌 buffer）。
/// 公尺 Y-up → mm Z-up 烘進頂點；每 primitive 一物件；材質/貼圖/UV
/// 完整保留（貼圖原樣 base64，不重新編碼）。
/// 解析流程：chunk 切分 → 不支援內容提示 → 貼圖預抽 → 場景走訪
/// （每 primitive 一物件）。材質/貼圖用到才建、共用一份，狀態收在
/// GlbParser，避免走訪時傳一串對照表。
pub fn parse_glb(bytes: &[u8], fallback_name: &str) -> Result<GlbImport, String> {
    let (root, bin) = parse_glb_chunks(bytes)?;
    let mut parser = GlbParser {
        root: &root,
        bin,
        image_data: extract_image_data(&root, bin),
        fallback_name,
        out: GlbImport::default(),
        mat_map: HashMap::new(),
        tex_map: HashMap::new(),
    };
    glb_warnings(&root, &mut parser.out);
    parser.walk_scene()?;
    if parser.out.items.is_empty() {
        return Err("GLB 裡沒有可匯入的三角形網格".into());
    }
    Ok(parser.out)
}

/// GLB 容器：驗 magic／版本，切出 JSON 與 BIN chunk，擋外部 buffer。
fn parse_glb_chunks(bytes: &[u8]) -> Result<(Value, &[u8]), String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("不是 GLB 檔案（magic 不符）".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        return Err(format!("不支援的 GLB 版本 {version}（只支援 glTF 2.0）"));
    }
    let mut json: Option<Value> = None;
    let mut bin: &[u8] = &[];
    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let kind = &bytes[off + 4..off + 8];
        let start = off + 8;
        if start + len > bytes.len() {
            return Err("GLB chunk 長度超出檔案".into());
        }
        match kind {
            b"JSON" => {
                json = Some(
                    serde_json::from_slice(&bytes[start..start + len])
                        .map_err(|e| format!("GLB JSON 解析失敗：{e}"))?,
                );
            }
            b"BIN\0" => bin = &bytes[start..start + len],
            _ => {}
        }
        off = start + len;
    }
    let root = json.ok_or("GLB 缺少 JSON chunk")?;
    if get_arr(&root, "buffers")
        .iter()
        .any(|b| b.get("uri").is_some())
    {
        return Err("不支援外部 buffer 的 glTF（只收 .glb）".into());
    }
    Ok((root, bin))
}

/// 不支援內容（動畫／骨骼／擴充）的提示，匯入前先講清楚。
fn glb_warnings(root: &Value, out: &mut GlbImport) {
    if !get_arr(root, "animations").is_empty() {
        out.warnings
            .push("GLB 含動畫，已忽略（只匯入靜態幾何）".into());
    }
    if !get_arr(root, "skins").is_empty() {
        out.warnings
            .push("GLB 含骨骼（skin），已忽略（只匯入靜態幾何）".into());
    }
    for ext in get_arr(root, "extensionsUsed") {
        if let Some(name) = ext.as_str() {
            if name != "KHR_materials_clearcoat" && name != "KHR_texture_transform" {
                out.warnings
                    .push(format!("GLB 使用不支援的擴充 {name}，相關效果已忽略"));
            }
        }
    }
}

fn extract_image_data(
    root: &Value,
    bin: &[u8],
) -> HashMap<usize, (String, String, Option<String>)> {
    // 貼圖本體預抽：image index → (mime, base64, name)
    let mut image_data: HashMap<usize, (String, String, Option<String>)> = HashMap::new();
    for (i, image) in get_arr(root, "images").iter().enumerate() {
        if let (Some(view_idx), Some(mime)) = (
            get_usize(image, "bufferView"),
            image.get("mimeType").and_then(|v| v.as_str()),
        ) {
            if let Some(view) = get_arr(root, "bufferViews").get(view_idx) {
                let voff = get_usize(view, "byteOffset").unwrap_or(0);
                let vlen = get_usize(view, "byteLength").unwrap_or(0);
                if voff + vlen <= bin.len() {
                    image_data.insert(
                        i,
                        (
                            mime.to_owned(),
                            crate::b64::encode(&bin[voff..voff + vlen]),
                            get_name(image),
                        ),
                    );
                }
            }
        }
    }
    image_data
}

/// GLB 解析狀態：root/bin/image_data 唯讀，out 與材質/貼圖對照表累積中。
struct GlbParser<'a> {
    root: &'a Value,
    bin: &'a [u8],
    image_data: HashMap<usize, (String, String, Option<String>)>,
    fallback_name: &'a str,
    out: GlbImport,
    mat_map: HashMap<usize, usize>,
    tex_map: HashMap<usize, Option<String>>,
}

impl<'a> GlbParser<'a> {
    /// 材質定義：用到才建（同 source index 共用一份，見 `mat_map`）。
    fn material_for(&mut self, mat_idx: usize) -> Option<usize> {
        if let Some(&id) = self.mat_map.get(&mat_idx) {
            return Some(id);
        }
        let m = get_arr(self.root, "materials").get(mat_idx)?;
        let pbr = m
            .get("pbrMetallicRoughness")
            .cloned()
            .unwrap_or(Value::Null);
        let bc = pbr.get("baseColorFactor").and_then(|v| v.as_array());
        let bcv = |i: usize| {
            bc.and_then(|a| a.get(i))
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0) as f32
        };
        let em = m.get("emissiveFactor").and_then(|v| v.as_array());
        let emv = |i: usize| {
            em.and_then(|a| a.get(i))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32
        };
        let alpha_mode = match m
            .get("alphaMode")
            .and_then(|v| v.as_str())
            .unwrap_or("OPAQUE")
        {
            "BLEND" => AlphaMode::Blend,
            "MASK" => AlphaMode::Mask {
                cutoff: get_f32(m, "alphaCutoff", 0.5),
            },
            _ => AlphaMode::Opaque,
        };
        let clearcoat = m
            .get("extensions")
            .and_then(|e| e.get("KHR_materials_clearcoat"))
            .cloned()
            .unwrap_or(Value::Null);
        let textures = self.material_textures(m, &pbr);
        let id = self.out.materials.len();
        self.out.materials.push(CustomMaterial {
            id: format!("cm_glb{id}"),
            name: get_name(m).unwrap_or_else(|| format!("材質 {}", id + 1)),
            base_color: [bcv(0), bcv(1), bcv(2), bcv(3)],
            metallic: get_f32(&pbr, "metallicFactor", 1.0),
            roughness: get_f32(&pbr, "roughnessFactor", 1.0),
            emissive: [emv(0), emv(1), emv(2)],
            double_sided: m
                .get("doubleSided")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            alpha_mode,
            clearcoat: get_f32(&clearcoat, "clearcoatFactor", 0.0),
            clearcoat_roughness: get_f32(&clearcoat, "clearcoatRoughnessFactor", 0.0),
            textures,
            ..Default::default()
        });
        self.mat_map.insert(mat_idx, id);
        Some(id)
    }

    /// 材質的五個貼圖槽：用到才抽貼圖本體（同 source 共用一份）。
    fn material_textures(
        &mut self,
        m: &Value,
        pbr: &Value,
    ) -> crate::MaterialTextures {
        let mut textures = crate::MaterialTextures::default();
        textures.base_color = parse_texture_ref(
            self.root,
            &self.image_data,
            pbr.get("baseColorTexture"),
            &mut self.out.textures,
            &mut self.tex_map,
            &mut self.out.warnings,
        );
        textures.metallic_roughness = parse_texture_ref(
            self.root,
            &self.image_data,
            pbr.get("metallicRoughnessTexture"),
            &mut self.out.textures,
            &mut self.tex_map,
            &mut self.out.warnings,
        );
        textures.normal = parse_texture_ref(
            self.root,
            &self.image_data,
            m.get("normalTexture"),
            &mut self.out.textures,
            &mut self.tex_map,
            &mut self.out.warnings,
        );
        textures.emissive = parse_texture_ref(
            self.root,
            &self.image_data,
            m.get("emissiveTexture"),
            &mut self.out.textures,
            &mut self.tex_map,
            &mut self.out.warnings,
        );
        textures.occlusion = parse_texture_ref(
            self.root,
            &self.image_data,
            m.get("occlusionTexture"),
            &mut self.out.textures,
            &mut self.tex_map,
            &mut self.out.warnings,
        );
        textures
    }

    /// primitive 索引：strip/fan 轉三角形清單、剔除越界；空回 `None` 跳過。
    fn primitive_indices(
        &self,
        prim: &Value,
        mode: usize,
        nv: usize,
    ) -> Result<Option<Vec<u32>>, String> {
        let mut indices: Vec<u32> = match get_usize(prim, "indices") {
            Some(acc) => read_indices(self.root, self.bin, acc)?,
            None => (0..nv as u32).collect(),
        };
        // strip/fan 轉三角形清單
        if mode == 5 {
            let src = indices.clone();
            indices = Vec::new();
            for i in 2..src.len() {
                if i % 2 == 0 {
                    indices.extend_from_slice(&[src[i - 2], src[i - 1], src[i]]);
                } else {
                    indices.extend_from_slice(&[src[i - 1], src[i - 2], src[i]]);
                }
            }
        } else if mode == 6 {
            let src = indices.clone();
            indices = Vec::new();
            for i in 2..src.len() {
                indices.extend_from_slice(&[src[0], src[i - 1], src[i]]);
            }
        }
        indices.retain(|&i| (i as usize) < nv);
        let usable = indices.len() / 3 * 3;
        indices.truncate(usable);
        if indices.is_empty() {
            return Ok(None);
        }
        Ok(Some(indices))
    }

    /// 一個 primitive 匯成一個物件（幾何烘入世界矩陣、材質/UV 保留）。
    fn import_primitive(
        &mut self,
        node: &'a Value,
        mesh: &'a Value,
        prim: &'a Value,
        pi: usize,
        prim_count: usize,
        world: &[f64; 16],
    ) -> Result<(), String> {
        if prim.get("targets").is_some() {
            self.out.warnings.push("GLB 含 morph targets，已忽略變形".into());
        }
        let mode = get_usize(prim, "mode").unwrap_or(4);
        if !(4..=6).contains(&mode) {
            self.out.warnings.push(format!(
                "略過不支援的 primitive mode {mode}（只支援三角形）"
            ));
            return Ok(());
        }
        let attrs = prim.get("attributes").cloned().unwrap_or(Value::Null);
        let Some(pos_acc) = get_usize(&attrs, "POSITION") else {
            return Ok(());
        };
        let positions_m = read_accessor_f32(self.root, self.bin, pos_acc, 3)?;
        let nv = positions_m.len() / 3;
        let Some(mut indices) = self.primitive_indices(prim, mode, nv)? else {
            return Ok(());
        };
        let positions = bake_positions(&positions_m, world, &mut indices);
        let uv = get_usize(&attrs, "TEXCOORD_0")
            .or_else(|| get_usize(&attrs, "TEXCOORD_1"))
            .and_then(|acc| read_accessor_f32(self.root, self.bin, acc, 2).ok())
            .filter(|u| u.len() == nv * 2)
            .map(|u| {
                let mut b = Vec::with_capacity(u.len() * 4);
                for v in &u {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                crate::b64::encode(&b)
            });
        let material =
            get_usize(prim, "material").and_then(|mi| self.material_for(mi));
        let color = material
            .and_then(|mi| self.out.materials.get(mi))
            .map(|m| m.display_hex())
            .unwrap_or_else(|| "#8aa4c2".into());
        let base_name = get_name(node)
            .or_else(|| get_name(mesh))
            .unwrap_or_else(|| self.fallback_name.to_owned());
        let name = if prim_count > 1 {
            format!("{base_name} {}", pi + 1)
        } else {
            base_name
        };
        let welded = crate::WeldedMesh { positions, indices };
        let data = crate::encode_mesh_b64(&welded);
        let hash = crate::hash_text(&data);
        self.out.items.push(GlbImportItem {
            name: name.clone(),
            geom: Geom::Mesh {
                data,
                hash,
                name: Some(name),
                uv,
            },
            color,
            material,
        });
        Ok(())
    }

    /// 場景圖走訪：世界矩陣沿階層累乘，循環分支跳過並提示。
    fn walk_scene(&mut self) -> Result<(), String> {
        // 場景圖走訪
        let nodes = get_arr(self.root, "nodes");
        let scenes = get_arr(self.root, "scenes");
        let scene_idx = get_usize(self.root, "scene").unwrap_or(0);
        let roots: Vec<usize> = scenes
            .get(scene_idx)
            .and_then(|s| s.get("nodes"))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_u64().map(|x| x as usize))
                    .collect()
            })
            .unwrap_or_else(|| (0..nodes.len()).collect());
        let identity = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        // (node index, 父矩陣, 路徑防循環)
        let mut stack: Vec<(usize, [f64; 16], Vec<usize>)> = roots
            .iter()
            .rev()
            .map(|&i| (i, identity, Vec::new()))
            .collect();
        while let Some((node_idx, parent, path)) = stack.pop() {
            if path.contains(&node_idx) || path.len() > 64 {
                self.out.warnings.push("GLB 節點階層有循環，已略過該分支".into());
                continue;
            }
            let Some(node) = nodes.get(node_idx) else {
                continue;
            };
            let world = mat_mul(&parent, &node_matrix(node));
            if node.get("skin").is_some() || node.get("weights").is_some() {
                // skin/morph 已在上方提示，幾何照靜態匯入
            }
            if let Some(mesh_idx) = get_usize(node, "mesh") {
                if let Some(mesh) = get_arr(self.root, "meshes").get(mesh_idx) {
                    let prims = get_arr(mesh, "primitives");
                    for (pi, prim) in prims.iter().enumerate() {
                        self.import_primitive(node, mesh, prim, pi, prims.len(), &world)?;
                    }
                }
            }
            let mut child_path = path.clone();
            child_path.push(node_idx);
            if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                for child in children.iter().rev() {
                    if let Some(ci) = child.as_u64() {
                        stack.push((ci as usize, world, child_path.clone()));
                    }
                }
            }
        }
        Ok(())
    }
}

/// 世界矩陣烘入＋公尺 Y-up → mm Z-up：(x,y,z) → (x,-z,y)*1000；
/// 鏡射（det<0）時翻三角形繞向。
fn bake_positions(positions_m: &[f32], world: &[f64; 16], indices: &mut [u32]) -> Vec<f32> {
    let det = world[0] * (world[5] * world[10] - world[6] * world[9])
        - world[4] * (world[1] * world[10] - world[2] * world[9])
        + world[8] * (world[1] * world[6] - world[2] * world[5]);
    if det < 0.0 {
        for tri in indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
    let mut positions: Vec<f32> = Vec::with_capacity(positions_m.len());
    for p in positions_m.chunks_exact(3) {
        let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        let wx = world[0] * x + world[4] * y + world[8] * z + world[12];
        let wy = world[1] * x + world[5] * y + world[9] * z + world[13];
        let wz = world[2] * x + world[6] * y + world[10] * z + world[14];
        positions.push((wx * 1000.0) as f32);
        positions.push((-wz * 1000.0) as f32);
        positions.push((wy * 1000.0) as f32);
    }
    positions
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
}
