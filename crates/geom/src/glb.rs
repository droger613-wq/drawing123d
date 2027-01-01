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

//!
//! 超過單檔上限的例外（AGENTS.md §1）：主題單一的 GLB 寫出演算法，不得加入不相關功能。
use crate::material::{material_preset, parse_hex_color};
use crate::stl::weld_mesh;
use crate::{AlphaMode, CustomMaterial, ExportItem, Geom, MaterialSpec, StoredTexture, TextureRef};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

mod anims;
mod figure;
mod import;
mod skin;
use import::*;
pub use skin::GlbSkin;
pub use import::{GlbImportItem, GlbImport, parse_glb};

/// 一個物件裡用另一種材質的一段三角形。
#[derive(Clone)]
pub struct GlbPart<'a> {
    /// 從 `GlbItem::tris` 的第幾個 f32 開始。
    pub from: usize,
    pub color: String,
    pub mat: Option<&'a MaterialSpec>,
    pub custom: Option<&'a CustomMaterial>,
    pub textures: &'a [StoredTexture],
}

/// 匯出 GLB 的一個物件：世界座標三角形 soup（mm，每 9 個 f32 一個三角形，
/// 與 kernel `export_stl` 輸出同格式，鏡像繞向已由 kernel 處理）＋名稱＋
/// 實際顯示色 hex＋材質預設引用。
pub struct GlbItem<'a> {
    /// 塗了別的材質的面：從 `tris` 的哪裡開始，到下一段或結尾；前面的用物件自己的材質。
    pub parts: Vec<GlbPart<'a>>,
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
    fn add_mesh(&mut self, item: &GlbItem, skin: Option<&GlbSkin>) -> Option<usize> {
        let ends = item.parts.iter().map(|p| p.from).skip(1).chain([item.tris.len()]);
        let cut = |from: usize, to: usize| (&item.tris[from..to], item.uv.and_then(|u| u.get(from / 3 * 2..to / 3 * 2)));
        let (tris, uv) = cut(0, item.parts.first().map_or(item.tris.len(), |p| p.from));
        let base = GlbItem { parts: Vec::new(), tris, uv, ..*item };
        let pieces = item.parts.iter().zip(ends).map(|(p, to)| {
            let (tris, uv) = cut(p.from, to);
            GlbItem { parts: Vec::new(), tris, uv, color: &p.color, mat: p.mat, custom: p.custom, textures: p.textures, ..*item }
        });
        let primitives: Vec<Value> = std::iter::once(base).chain(pieces).filter_map(|one| self.primitive(&one, skin)).collect();
        if primitives.is_empty() {
            return None;
        }
        self.meshes.push(json!({ "name": item.name, "primitives": primitives }));
        Some(self.meshes.len() - 1)
    }

    /// 同一種材質的三角形。
    fn primitive(&mut self, item: &GlbItem, skin: Option<&GlbSkin>) -> Option<Value> {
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
        if let Some(skin) = skin {
            self.wear(skin, &positions_mm, &mut attributes);
        }
        Some(json!({ "attributes": Value::Object(attributes), "indices": idx_acc, "material": material_id }))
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
        roots: Vec<Vec<usize>>,
        extra: Map<String, Value>,
    ) -> Result<Vec<u8>, String> {
        let mut root = Map::new();
        root.insert(
            "asset".into(),
            json!({ "version": "2.0", "generator": concat!("Drawing123D ", env!("CARGO_PKG_VERSION")) }),
        );
        root.insert("scene".into(), json!(0));
        let scenes: Vec<Value> = roots.iter().map(|nodes| json!({ "nodes": nodes })).collect();
        root.insert("scenes".into(), scenes.into());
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
        if let Some(mesh_id) = w.add_mesh(item, None) {
            nodes.push(json!({ "name": item.name, "mesh": mesh_id }));
        }
    }
    if nodes.is_empty() {
        return Err("沒有可以匯出的實體".into());
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    w.finish(nodes, vec![roots], Map::new())
}

/// 含階層與動畫的 GLB 場景的一個節點（規劃 6.1）。`local` 是父層座標中的
/// 局部矩陣（mm、Z 向上，欄優先）；寫出時換成公尺、Y 向上。
#[derive(Clone, Debug)]
pub struct GlbSceneNode {
    pub name: String,
    /// 寫進 `extras`：專案裡的編號與名稱，匯出後還認得出是哪個物件。
    pub extras: Option<Value>,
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
    /// 旋轉用 16 位元整數寫，檔案較小；人物的骨頭很多，用這種。
    pub compact: bool,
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
pub(crate) fn to_gltf_matrix(m: &[f64; 16]) -> [f64; 16] {
    // 欄優先；R 把 e_y → -e_z、e_z → e_y
    let map = |v: [f64; 3]| [v[0], v[2], -v[1]];
    let mut out = [0.0; 16];
    // 新座標第 j 欄 = R · L · Rᵀ · e_j；Rᵀ e_j 依序是 e_x、e_z、-e_y
    let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
    let neg = |v: [f64; 3]| [-v[0], -v[1], -v[2]];
    let cols = [map(col(0)), map(col(2)), map(neg(col(1)))];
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

/// 節點的名稱與位置。受動畫控制的一律寫 TRS。
fn scene_node(n: &GlbSceneNode, animated: bool) -> Map<String, Value> {
    let mut node = Map::new();
    node.insert("name".into(), json!(n.name));
    if let Some(extras) = &n.extras {
        node.insert("extras".into(), extras.clone());
    }
    let (p, q, s, exact) = crate::anim::math::decompose(&n.local);
    let exact = exact
        && crate::anim::math::max_abs_diff(
            &crate::anim::math::trs(&crate::Transform { p, q, s }),
            &n.local,
        ) <= 1e-6 * n.local.iter().fold(1.0f64, |a, v| a.max(v.abs()));
    if exact || animated {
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
    node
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
    write_glb_figures(meshes, nodes, animations, &[], &[0], extras)
}

/// 同 [`write_glb_scene`]，`skins` 裡的節點跟著骨頭動。
/// `scenes` 是每個場景從第幾個節點開始；網格可以共用，節點各場景自己一份。
pub fn write_glb_figures(
    meshes: &[GlbItem],
    nodes: &[GlbSceneNode],
    animations: &[GlbAnimation],
    skins: &[GlbSkin],
    scenes: &[usize],
    extras: Option<Value>,
) -> Result<Vec<u8>, String> {
    let mut w = GlbWriter::default();
    let skin_of = |i: usize| skins.iter().find(|s| nodes.get(s.node).is_some_and(|n| n.mesh == Some(i)));
    let mesh_ids: Vec<Option<usize>> = meshes.iter().enumerate().map(|(i, m)| w.add_mesh(m, skin_of(i))).collect();
    if mesh_ids.iter().all(Option::is_none) {
        return Err("沒有可以匯出的實體".into());
    }
    let animated: std::collections::HashSet<usize> = animations
        .iter()
        .flat_map(|a| a.channels.iter().map(|c| c.node))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut roots: Vec<Vec<usize>> = vec![Vec::new(); scenes.len().max(1)];
    for (i, n) in nodes.iter().enumerate() {
        match n.parent {
            Some(p) if p < nodes.len() && p != i => children[p].push(i),
            _ => roots[scenes.partition_point(|first| *first <= i).saturating_sub(1)].push(i),
        }
    }
    let mut out_nodes: Vec<Value> = Vec::with_capacity(nodes.len());
    for (i, n) in nodes.iter().enumerate() {
        let mut node = scene_node(n, animated.contains(&i));
        if let Some(mesh) = n.mesh.and_then(|m| mesh_ids.get(m).copied().flatten()) {
            node.insert("mesh".into(), json!(mesh));
            if let Some(skin) = skins.iter().position(|s| s.node == i) {
                node.insert("skin".into(), json!(skin));
            }
        }
        if !children[i].is_empty() {
            node.insert("children".into(), json!(children[i]));
        }
        out_nodes.push(Value::Object(node));
    }
    let skins_json: Vec<Value> = skins.iter().map(|s| w.skin(s)).collect();
    let anims_json: Vec<Value> = animations.iter().filter_map(|a| w.animation(a, nodes.len())).collect();
    let mut extra = Map::new();
    if !anims_json.is_empty() {
        extra.insert("animations".into(), Value::Array(anims_json));
    }
    if !skins_json.is_empty() {
        extra.insert("skins".into(), Value::Array(skins_json));
    }
    if let Some(e) = extras {
        extra.insert("extras".into(), e);
    }
    w.finish(out_nodes, roots, extra)
}

// ===== GLB 匯入（0.29.0 步驟 5）=====

#[cfg(test)]
mod tests;
