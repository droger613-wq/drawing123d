//! GLB 匯入（0.29.0 步驟 5）。

use super::figure::{Figure, Spot};
use super::*;

/// GLB 匯入的一個物件：已烘世界座標（mm、Z-up）的網格幾何＋名稱＋
/// 顯示色＋材質索引（指向 `GlbImport::materials`）。
#[derive(Clone, Debug)]
pub struct GlbImportItem {
    pub name: String,
    pub geom: Geom,
    pub color: String,
    pub material: Option<usize>,
    /// 怎麼跟著 [`GlbImport::rig`] 動。
    pub skin: Option<crate::figure::Skin>,
    /// 屬於 [`GlbImport::tags`] 的哪一個（SKP 匯入才有）。
    pub tag: Option<usize>,
}

/// GLB 解析結果：物件、自訂材質定義、保留貼圖與提示（不支援的
/// morph／擴充等）。材質/貼圖 id 是暫時值（`cm_glb…` /
/// `tex_glb…`），寫入文件時由 session 換成不衝突的新 id 並重映射引用。
#[derive(Clone, Debug, Default)]
pub struct GlbImport {
    pub items: Vec<GlbImportItem>,
    pub materials: Vec<CustomMaterial>,
    pub textures: Vec<StoredTexture>,
    pub warnings: Vec<String>,
    /// 標記名稱與是否關著。
    pub tags: Vec<(String, bool)>,
    /// 骨架與動作；有的話整份是一個人物。
    pub rig: Option<crate::figure::Rig>,
    /// 來源格式名（匯入訊息用）；空字串代表 GLB。SKP 匯入填 "SKP"。
    pub source_format: &'static str,
}

pub(super) fn get_arr<'a>(root: &'a Value, key: &str) -> &'a [Value] {
    root.get(key)
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[])
}

pub(super) fn get_usize(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(|x| x.as_u64()).map(|x| x as usize)
}

pub(super) fn get_f32(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key)
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
        .unwrap_or(default)
}

pub(super) fn get_name(v: &Value) -> Option<String> {
    v.get("name")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// 讀 accessor 為 f32 清單（支援 normalized 整數、interleaved byteStride）。
pub(super) fn read_accessor_f32(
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

pub(super) fn read_indices(root: &Value, bin: &[u8], acc_idx: usize) -> Result<Vec<u32>, String> {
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
pub(super) fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

pub(super) fn node_matrix(node: &Value) -> [f64; 16] {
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

pub(super) fn parse_texture_ref(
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
        figure: None,
        out: GlbImport::default(),
        mat_map: HashMap::new(),
        tex_map: HashMap::new(),
    };
    glb_warnings(&root, &mut parser.out);
    parser.walk_scene()?;
    if parser.out.items.is_empty() {
        return Err("GLB 裡沒有可匯入的三角形網格".into());
    }
    parser.out.rig = parser.figure.map(|f| f.rig);
    Ok(parser.out)
}

/// GLB 容器：驗 magic／版本，切出 JSON 與 BIN chunk，擋外部 buffer。
pub(super) fn parse_glb_chunks(bytes: &[u8]) -> Result<(Value, &[u8]), String> {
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

/// 不支援內容（擴充）的提示，匯入前先講清楚。
pub(super) fn glb_warnings(root: &Value, out: &mut GlbImport) {
    for ext in get_arr(root, "extensionsUsed") {
        if let Some(name) = ext.as_str() {
            if name != "KHR_materials_clearcoat" && name != "KHR_texture_transform" {
                out.warnings
                    .push(format!("GLB 使用不支援的擴充 {name}，相關效果已忽略"));
            }
        }
    }
}

pub(super) fn extract_image_data(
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
pub(super) struct GlbParser<'a> {
    pub(super) root: &'a Value,
    pub(super) bin: &'a [u8],
    pub(super) image_data: HashMap<usize, (String, String, Option<String>)>,
    pub(super) fallback_name: &'a str,
    pub(super) figure: Option<Figure>,
    pub(super) out: GlbImport,
    pub(super) mat_map: HashMap<usize, usize>,
    pub(super) tex_map: HashMap<usize, Option<String>>,
}

impl<'a> GlbParser<'a> {
    /// 材質定義：用到才建（同 source index 共用一份，見 `mat_map`）。
    pub(super) fn material_for(&mut self, mat_idx: usize) -> Option<usize> {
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
    pub(super) fn material_textures(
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
    pub(super) fn primitive_indices(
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
    pub(super) fn import_primitive(
        &mut self,
        node: &'a Value,
        mesh: &'a Value,
        prim: &'a Value,
        pi: usize,
        prim_count: usize,
        spot: &Spot,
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
        let worn = match &self.figure {
            Some(f) => f.skin((self.root, self.bin), node, &attrs, spot, nv)?,
            None => None,
        };
        let place = worn.as_ref().map_or(&spot.world, |w| &w.place);
        let positions = bake_positions(&positions_m, place, &mut indices);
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
            tag: None,
            skin: worn.map(|w| w.skin(&hash)),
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
    pub(super) fn walk_scene(&mut self) -> Result<(), String> {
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
        match Figure::read(self.root, self.bin, &roots, self.fallback_name) {
            Ok(figure) => self.figure = figure,
            Err(e) => self.out.warnings.push(format!("骨架與動作讀不進來，只匯入靜態形狀：{e}")),
        }
        // (node index, 上一層, 路徑防循環)
        let mut stack: Vec<(usize, Spot, Vec<usize>)> = roots
            .iter()
            .rev()
            .map(|&i| (i, Spot::root(), Vec::new()))
            .collect();
        while let Some((node_idx, parent, path)) = stack.pop() {
            if path.contains(&node_idx) || path.len() > 64 {
                self.out.warnings.push("GLB 節點階層有循環，已略過該分支".into());
                continue;
            }
            let Some(node) = nodes.get(node_idx) else {
                continue;
            };
            let spot = parent.below(self.figure.as_ref(), node_idx, node);
            if let Some(mesh_idx) = get_usize(node, "mesh") {
                if let Some(mesh) = get_arr(self.root, "meshes").get(mesh_idx) {
                    let prims = get_arr(mesh, "primitives");
                    for (pi, prim) in prims.iter().enumerate() {
                        self.import_primitive(node, mesh, prim, pi, prims.len(), &spot)?;
                    }
                }
            }
            let mut child_path = path.clone();
            child_path.push(node_idx);
            if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                for child in children.iter().rev() {
                    if let Some(ci) = child.as_u64() {
                        stack.push((ci as usize, spot, child_path.clone()));
                    }
                }
            }
        }
        Ok(())
    }
}

/// 世界矩陣烘入＋公尺 Y-up → mm Z-up：(x,y,z) → (x,-z,y)*1000；
/// 鏡射（det<0）時翻三角形繞向。
pub(super) fn bake_positions(positions_m: &[f32], world: &[f64; 16], indices: &mut [u32]) -> Vec<f32> {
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
