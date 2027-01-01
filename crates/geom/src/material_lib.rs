//! 個人材質庫與材質匯入（0.31.0）。
//!
//! - **個人材質庫**：存在本機（桌面版設定資料夾、網頁版瀏覽器
//!   IndexedDB），所有檔案共用；每筆是一個自訂材質定義加上它用到的
//!   貼圖本體。套用到物體時把定義與貼圖複製進文件
//!   （`doc.custom_materials`／`doc.textures`），檔案因此自帶材質，
//!   在別台電腦打開也看得到。
//! - **匯入**：單張 JPG／PNG（當底色貼圖）或一組 PBR 貼圖（多選或 zip），
//!   依檔名關鍵字自動對應槽位（[`classify_texture_name`]）；
//!   分開的粗糙度／金屬度／AO 圖打包成 glTF 慣例的 metallic_roughness
//!   （G＝粗糙、B＝金屬），DirectX 法線翻轉綠色通道。
//! - **解析度建議**：渲染端貼圖邊長上限是 [`MAX_TEXTURE_DIM`]，
//!   更大的原圖只會讓檔案變大（[`resolution_advice`]）。
//!
//! 本模組不碰 egui／檔案系統／瀏覽器，存放與介面在 app 端。

use crate::texture::MAX_TEXTURE_DIM;
use crate::{CustomMaterial, MaterialTextures, StoredTexture, TextureRef};
use serde::{Deserialize, Serialize};

/// 個人材質庫在設定資料夾裡的檔名。
pub const LIBRARY_FILE: &str = "material_library.json";
/// 材質庫匯出檔的副檔名。
pub const LIBRARY_EXT: &str = "d123mat";
/// 材質庫檔案格式名稱（`format` 欄位）。
pub const LIBRARY_FORMAT: &str = "Drawing123D-MaterialLibrary";
/// 材質庫檔案格式版本。
pub const LIBRARY_VERSION: u32 = 1;
/// 低於這個邊長提醒「近看會糊」。
pub const LOW_RES_DIM: u32 = 256;
/// 匯入時可選的縮圖邊長（0＝保留原圖）。
pub const SIZE_CHOICES: &[u32] = &[0, 512, 1024, 2048];

/// 材質庫裡的一筆：材質定義＋它引用的貼圖本體。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryMaterial {
    pub material: CustomMaterial,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<StoredTexture>,
}

impl LibraryMaterial {
    /// 所有貼圖的原始位元組總量（base64 解碼前估算）。
    pub fn texture_bytes(&self) -> usize {
        self.textures.iter().map(|t| t.data.len() * 3 / 4).sum()
    }
}

/// 個人材質庫（整份存成一個 JSON）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialLibrary {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub materials: Vec<LibraryMaterial>,
}

impl Default for MaterialLibrary {
    fn default() -> Self {
        Self {
            format: LIBRARY_FORMAT.into(),
            version: LIBRARY_VERSION,
            materials: Vec::new(),
        }
    }
}

impl MaterialLibrary {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let lib: MaterialLibrary =
            serde_json::from_str(text).map_err(|e| format!("材質庫檔案格式不正確：{e}"))?;
        if lib.format != LIBRARY_FORMAT {
            return Err("不是 Drawing123D 材質庫檔案".into());
        }
        Ok(lib)
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| format!("材質庫序列化失敗：{e}"))
    }

    pub fn get(&self, id: &str) -> Option<&LibraryMaterial> {
        self.materials.iter().find(|m| m.material.id == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// 新增或以同 id 取代；回傳是否為新增。
    pub fn upsert(&mut self, item: LibraryMaterial) -> bool {
        if let Some(slot) = self
            .materials
            .iter_mut()
            .find(|m| m.material.id == item.material.id)
        {
            *slot = item;
            false
        } else {
            self.materials.push(item);
            true
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.materials.len();
        self.materials.retain(|m| m.material.id != id);
        before != self.materials.len()
    }

    /// 合併另一份材質庫（匯入材質庫檔）：同 id 以傳入者為準。回傳新增筆數。
    pub fn merge(&mut self, other: MaterialLibrary) -> usize {
        other
            .materials
            .into_iter()
            .map(|m| usize::from(self.upsert(m)))
            .sum()
    }
}

/// 材質定義引用的貼圖 id（各槽位，去重）。
pub fn referenced_texture_ids(m: &CustomMaterial) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for r in [
        m.textures.base_color.as_ref(),
        m.textures.metallic_roughness.as_ref(),
        m.textures.normal.as_ref(),
        m.textures.emissive.as_ref(),
        m.textures.occlusion.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if !out.contains(&r.texture.as_str()) {
            out.push(&r.texture);
        }
    }
    out
}

/// 由文件裡的定義與貼圖池組一筆材質庫項目（「加入我的材質庫」）。
pub fn library_item_from(material: &CustomMaterial, pool: &[StoredTexture]) -> LibraryMaterial {
    let ids = referenced_texture_ids(material);
    let textures = pool
        .iter()
        .filter(|t| ids.contains(&t.id.as_str()))
        .cloned()
        .collect();
    LibraryMaterial {
        material: material.clone(),
        textures,
    }
}

// ───────────────────────── 檔名 → 槽位 ─────────────────────────

/// 匯入貼圖的槽位判斷結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PbrSlot {
    BaseColor,
    /// OpenGL 慣例法線（Y+）。
    Normal,
    /// DirectX 慣例法線（Y−），匯入時翻轉綠色通道。
    NormalDx,
    Roughness,
    /// 光澤度（1－粗糙度）。
    Gloss,
    Metallic,
    Occlusion,
    /// 已打包的 ORM／ARM（R＝AO、G＝粗糙、B＝金屬）。
    Packed,
    Emissive,
    /// 高度／位移／凹凸：渲染不支援，略過。
    Height,
    /// 不使用。
    Ignore,
}

impl PbrSlot {
    /// 下拉選單順序。
    pub const ALL: &'static [PbrSlot] = &[
        PbrSlot::BaseColor,
        PbrSlot::Normal,
        PbrSlot::NormalDx,
        PbrSlot::Roughness,
        PbrSlot::Gloss,
        PbrSlot::Metallic,
        PbrSlot::Occlusion,
        PbrSlot::Packed,
        PbrSlot::Emissive,
        PbrSlot::Height,
        PbrSlot::Ignore,
    ];

    /// 語系 key 尾碼（`dialog.mat_import.slot.<key>`）。
    pub fn key(self) -> &'static str {
        match self {
            PbrSlot::BaseColor => "base_color",
            PbrSlot::Normal => "normal",
            PbrSlot::NormalDx => "normal_dx",
            PbrSlot::Roughness => "roughness",
            PbrSlot::Gloss => "gloss",
            PbrSlot::Metallic => "metallic",
            PbrSlot::Occlusion => "occlusion",
            PbrSlot::Packed => "packed",
            PbrSlot::Emissive => "emissive",
            PbrSlot::Height => "height",
            PbrSlot::Ignore => "ignore",
        }
    }

    /// 由 `key()` 的字串找回槽位（命令列 `--slot` 用）。
    pub fn from_key(key: &str) -> Option<PbrSlot> {
        PbrSlot::ALL.iter().copied().find(|s| s.key() == key)
    }

    /// 會進渲染的槽位（Height／Ignore 不會）。
    pub fn is_used(self) -> bool {
        !matches!(self, PbrSlot::Height | PbrSlot::Ignore)
    }
}

/// 檔名切成小寫詞（以 `_ - . 空白` 分隔，並在小寫→大寫交界切開：
/// `RockBaseColor` → rock base color）。
fn name_tokens(stem: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in stem.chars() {
        if ch == '_' || ch == '-' || ch == '.' || ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        cur.extend(ch.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn file_stem(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    }
}

/// 依檔名判斷 PBR 槽位；認不出回 None（單張圖時呼叫端當底色）。
/// 例：`Wood_4K_Color.jpg`、`rock_nor_gl_2k.png`、`Metal_ARM.png`、
/// `PaintedPlaster017_1K-JPG_Roughness.jpg`。
pub fn classify_texture_name(name: &str) -> Option<PbrSlot> {
    let toks = name_tokens(file_stem(name));
    // 用途字通常在檔名最後（Shiny_Silver_Metal_4k_Albedo）；先只看最後一個
    // 有意義的字，避免材質名稱裡的 metal、color 之類被誤判，判不出再看全名。
    let tail: Vec<String> = toks
        .iter()
        .rev()
        .find(|t| !is_size_token(t))
        .cloned()
        .into_iter()
        .collect();
    if toks.len() > 1
        && let Some(slot) = classify_tokens(&tail)
    {
        return Some(slot);
    }
    classify_tokens(&toks)
}

/// 解析度、序號之類不代表用途的字（4k、2048、01）。
fn is_size_token(t: &str) -> bool {
    t.chars().all(|c| c.is_ascii_digit())
        || t.strip_suffix('k')
            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
        || t.strip_suffix("px")
            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
}

fn classify_tokens(toks: &[String]) -> Option<PbrSlot> {
    let has = |w: &str| toks.iter().any(|t| t == w);
    let joined = toks.join("");
    // 合併詞先判（basecolor、ambientocclusion、normalgl…）
    if has("arm") || has("orm") || joined.contains("occlusionroughnessmetal") {
        return Some(PbrSlot::Packed);
    }
    let normal = has("normal")
        || has("nor")
        || has("nrm")
        || has("norm")
        || has("n")
        || joined.contains("normalgl")
        || joined.contains("normaldx")
        || joined.contains("normalmap");
    if normal {
        let dx =
            has("dx") || joined.contains("normaldx") || joined.contains("nordx") || has("directx");
        return Some(if dx {
            PbrSlot::NormalDx
        } else {
            PbrSlot::Normal
        });
    }
    if joined.contains("ambientocclusion") || has("ao") || has("occlusion") || has("occ") {
        return Some(PbrSlot::Occlusion);
    }
    if has("roughness") || has("rough") || has("rgh") {
        return Some(PbrSlot::Roughness);
    }
    if has("gloss") || has("glossiness") || has("smoothness") {
        return Some(PbrSlot::Gloss);
    }
    if has("metallic") || has("metalness") || has("metal") || has("met") || has("mtl") {
        return Some(PbrSlot::Metallic);
    }
    if has("emissive") || has("emission") || has("emit") || has("glow") {
        return Some(PbrSlot::Emissive);
    }
    if has("height") || has("displacement") || has("disp") || has("bump") || has("depth") {
        return Some(PbrSlot::Height);
    }
    if joined.contains("basecolor")
        || has("albedo")
        || has("diffuse")
        || has("diff")
        || has("color")
        || has("colour")
        || has("col")
        || has("base")
    {
        return Some(PbrSlot::BaseColor);
    }
    if has("opacity") || has("alpha") || has("specular") || has("spec") || has("preview") {
        return Some(PbrSlot::Ignore);
    }
    None
}

/// 解析度標記與槽位詞以外的部分當材質名稱（`Wood049_2K_Color` → `Wood049`）。
pub fn suggest_material_name(names: &[&str]) -> String {
    let slot_words = [
        "basecolor",
        "base",
        "color",
        "colour",
        "col",
        "albedo",
        "diffuse",
        "diff",
        "normal",
        "nor",
        "nrm",
        "norm",
        "gl",
        "dx",
        "roughness",
        "rough",
        "rgh",
        "metallic",
        "metalness",
        "metal",
        "met",
        "ao",
        "occlusion",
        "ambientocclusion",
        "arm",
        "orm",
        "height",
        "displacement",
        "disp",
        "bump",
        "emissive",
        "emission",
        "gloss",
        "glossiness",
        "opacity",
        "jpg",
        "png",
        "jpeg",
        "map",
        "tex",
        "texture",
    ];
    // 解析度標記：1k、2k、4k、8k、16k
    let is_res = |t: &str| {
        t.strip_suffix('k')
            .is_some_and(|d| !d.is_empty() && d.len() <= 2 && d.chars().all(|c| c.is_ascii_digit()))
    };
    let parts_of = |n: &str| -> Vec<String> {
        file_stem(n)
            .split(['_', '-', '.', ' '])
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    };
    // 多張：取所有檔名共同的開頭（用途字各張不同，自然被排除），
    // 只去掉結尾的解析度標記；材質名稱裡的 Metal、Color 保留。
    // 一張：從結尾去掉用途字與解析度，但至少留一個字。
    let best: Option<Vec<String>> = if names.len() > 1 {
        let mut common: Option<Vec<String>> = None;
        for n in names {
            let parts = parts_of(n);
            common = Some(match common {
                None => parts,
                Some(prev) => prev
                    .into_iter()
                    .zip(parts)
                    .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
                    .map(|(a, _)| a)
                    .collect(),
            });
        }
        common.map(|mut c| {
            while c.last().is_some_and(|t| is_res(&t.to_lowercase())) {
                c.pop();
            }
            c
        })
    } else {
        names.first().map(|n| {
            let mut c = parts_of(n);
            while c.len() > 1
                && c.last().is_some_and(|t| {
                    let l = t.to_lowercase();
                    slot_words.contains(&l.as_str())
                        || is_res(&l)
                        || l == "normalgl"
                        || l == "normaldx"
                })
            {
                c.pop();
            }
            c
        })
    };
    let name = best.unwrap_or_default().join(" ");
    if name.trim().is_empty() {
        names
            .first()
            .map(|n| file_stem(n).to_owned())
            .unwrap_or_else(|| "material".into())
    } else {
        name
    }
}

// ───────────────────────── 解析度建議 ─────────────────────────

/// 單張點陣圖的解析度建議。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolutionAdvice {
    pub width: u32,
    pub height: u32,
    /// 建議的最長邊（0＝保留原圖）。
    pub suggested: u32,
    /// 比渲染上限大：原圖只會讓檔案變大。
    pub over_limit: bool,
    /// 太小：近看會糊。
    pub low: bool,
    /// 不是正方形：平鋪時會被拉成正方形。
    pub non_square: bool,
}

/// 依尺寸給建議：最長邊超過渲染上限建議縮到上限；否則保留。
pub fn resolution_advice(width: u32, height: u32) -> ResolutionAdvice {
    let longest = width.max(height);
    let over_limit = longest > MAX_TEXTURE_DIM;
    ResolutionAdvice {
        width,
        height,
        suggested: if over_limit { MAX_TEXTURE_DIM } else { 0 },
        over_limit,
        low: longest < LOW_RES_DIM,
        non_square: width != height
            && width.max(height) > width.min(height) + width.min(height) / 20,
    }
}

/// 一組貼圖共用一個建議（以最大的一張為準）。
pub fn set_advice(sizes: &[(u32, u32)]) -> Option<ResolutionAdvice> {
    let (w, h) = sizes.iter().copied().max_by_key(|(w, h)| (*w).max(*h))?;
    let mut a = resolution_advice(w, h);
    a.low = sizes.iter().all(|(w, h)| (*w).max(*h) < LOW_RES_DIM);
    a.non_square = sizes
        .iter()
        .any(|(w, h)| resolution_advice(*w, *h).non_square);
    Some(a)
}

/// 讀圖片尺寸（只解標頭；png／jpeg 以外回 Err）。
pub fn image_size(bytes: &[u8]) -> Result<(u32, u32), String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("讀取圖片失敗：{e}"))?;
    match reader.format() {
        Some(image::ImageFormat::Png) | Some(image::ImageFormat::Jpeg) => {}
        _ => return Err("只支援 PNG 與 JPEG".into()),
    }
    reader
        .into_dimensions()
        .map_err(|e| format!("讀取圖片尺寸失敗：{e}"))
}

// ───────────────────────── 建立材質 ─────────────────────────

/// 匯入的一張貼圖（已決定槽位）。
#[derive(Clone, Debug)]
pub struct ImportImage {
    pub name: String,
    pub bytes: Vec<u8>,
    pub slot: PbrSlot,
}

/// 匯入設定。
#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub name: String,
    /// 最長邊上限（0＝保留原圖）。
    pub max_dim: u32,
    /// triplanar 比例 mm／張。
    pub texture_scale_mm: f32,
}

fn load(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    image::load_from_memory(bytes).map_err(|e| format!("貼圖解碼失敗：{e}"))
}

fn shrink(img: image::DynamicImage, max_dim: u32) -> image::DynamicImage {
    if max_dim > 0 && img.width().max(img.height()) > max_dim {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Lanczos3)
    } else {
        img
    }
}

fn encode_png(img: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("PNG 編碼失敗：{e}"))?;
    Ok(out)
}

fn encode_jpeg(img: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let rgb = img.to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode_image(&rgb)
        .map_err(|e| format!("JPEG 編碼失敗：{e}"))?;
    Ok(out)
}

/// 依上限縮圖；不需縮時回原始位元組（不重新編碼、不失真）。
/// 縮了就以原格式重新編碼（JPEG 品質 90），回傳 (mime, 位元組)。
pub fn fit_image_bytes(bytes: &[u8], max_dim: u32) -> Result<(&'static str, Vec<u8>), String> {
    let mime = crate::texture::image_mime(bytes).ok_or("只支援 PNG 與 JPEG")?;
    let (w, h) = image_size(bytes)?;
    if max_dim == 0 || w.max(h) <= max_dim {
        return Ok((mime, bytes.to_vec()));
    }
    let img = shrink(load(bytes)?, max_dim);
    let out = if mime == "image/jpeg" {
        encode_jpeg(&img)?
    } else {
        encode_png(&img)?
    };
    Ok((mime, out))
}

fn stored(name: &str, mime: &str, bytes: &[u8]) -> StoredTexture {
    StoredTexture {
        id: format!("tex_{}", crate::hash_bytes(bytes)),
        mime: mime.to_owned(),
        data: crate::b64::encode(bytes),
        name: Some(name.to_owned()),
    }
}

fn tref(t: &StoredTexture) -> Option<TextureRef> {
    Some(TextureRef {
        texture: t.id.clone(),
        tex_coord: 0,
        transform: None,
    })
}

/// 灰階通道（取 R；彩色圖取亮度）。
fn gray(img: &image::DynamicImage) -> image::GrayImage {
    img.to_luma8()
}

/// 由一組貼圖建出材質庫項目。圖片解碼失敗回 Err；沒有任何會用到的貼圖也回 Err。
pub fn build_material(
    images: &[ImportImage],
    opts: &ImportOptions,
) -> Result<LibraryMaterial, String> {
    let pick = |s: PbrSlot| images.iter().find(|i| i.slot == s);
    if !images.iter().any(|i| i.slot.is_used()) {
        return Err("沒有可用的貼圖（請至少指定一張底色或其他槽位）".into());
    }
    let mut textures: Vec<StoredTexture> = Vec::new();
    let mut slots = MaterialTextures::default();
    let mut metallic = 0.0;
    let mut roughness = 0.8;
    let push = |t: StoredTexture, textures: &mut Vec<StoredTexture>| -> Option<TextureRef> {
        let r = tref(&t);
        if !textures.iter().any(|x| x.id == t.id) {
            textures.push(t);
        }
        r
    };

    if let Some(img) = pick(PbrSlot::BaseColor) {
        let (mime, b) = fit_image_bytes(&img.bytes, opts.max_dim)?;
        slots.base_color = push(stored(&img.name, mime, &b), &mut textures);
    }
    if let Some(img) = pick(PbrSlot::Emissive) {
        let (mime, b) = fit_image_bytes(&img.bytes, opts.max_dim)?;
        slots.emissive = push(stored(&img.name, mime, &b), &mut textures);
    }
    if let Some(img) = pick(PbrSlot::Normal) {
        let (mime, b) = fit_image_bytes(&img.bytes, opts.max_dim)?;
        slots.normal = push(stored(&img.name, mime, &b), &mut textures);
    } else if let Some(img) = pick(PbrSlot::NormalDx) {
        // DirectX 法線翻轉 G 成 OpenGL 慣例；PNG 存避免壓縮雜訊
        let mut rgba = shrink(load(&img.bytes)?, opts.max_dim).to_rgba8();
        for p in rgba.pixels_mut() {
            p.0[1] = 255 - p.0[1];
        }
        let b = encode_png(&image::DynamicImage::ImageRgba8(rgba))?;
        slots.normal = push(stored(&img.name, "image/png", &b), &mut textures);
    }

    if let Some(img) = pick(PbrSlot::Packed) {
        // ORM／ARM 本來就是 glTF 排法：MR 與 AO 共用同一張
        let (mime, b) = fit_image_bytes(&img.bytes, opts.max_dim)?;
        let t = stored(&img.name, mime, &b);
        slots.metallic_roughness = push(t.clone(), &mut textures);
        slots.occlusion = push(t, &mut textures);
        metallic = 1.0;
        roughness = 1.0;
    } else {
        let rough = pick(PbrSlot::Roughness).or(pick(PbrSlot::Gloss));
        let metal = pick(PbrSlot::Metallic);
        if rough.is_some() || metal.is_some() {
            let rough_img = rough
                .map(|i| {
                    load(&i.bytes).map(|im| (shrink(im, opts.max_dim), i.slot == PbrSlot::Gloss))
                })
                .transpose()?;
            let metal_img = metal
                .map(|i| load(&i.bytes).map(|im| shrink(im, opts.max_dim)))
                .transpose()?;
            // 尺寸以較大者為準，另一張縮放對齊
            let (w, h) = [
                rough_img.as_ref().map(|(i, _)| (i.width(), i.height())),
                metal_img.as_ref().map(|i| (i.width(), i.height())),
            ]
            .into_iter()
            .flatten()
            .max_by_key(|(w, h)| w * h)
            .unwrap_or((1, 1));
            let fit = |im: &image::DynamicImage| {
                let g = gray(im);
                if g.dimensions() == (w, h) {
                    g
                } else {
                    image::imageops::resize(&g, w, h, image::imageops::FilterType::Triangle)
                }
            };
            let rg = rough_img.as_ref().map(|(im, gloss)| (fit(im), *gloss));
            let mg = metal_img.as_ref().map(fit);
            let mut out = image::RgbImage::new(w, h);
            for (x, y, p) in out.enumerate_pixels_mut() {
                let r = rg.as_ref().map_or(255, |(g, gloss)| {
                    let v = g.get_pixel(x, y).0[0];
                    if *gloss { 255 - v } else { v }
                });
                let m = mg.as_ref().map_or(255, |g| g.get_pixel(x, y).0[0]);
                p.0 = [255, r, m];
            }
            let b = encode_png(&image::DynamicImage::ImageRgb8(out))?;
            let name = rough.or(metal).map_or("mr", |i| i.name.as_str());
            slots.metallic_roughness = push(stored(name, "image/png", &b), &mut textures);
            roughness = if rough.is_some() { 1.0 } else { 0.8 };
            metallic = if metal.is_some() { 1.0 } else { 0.0 };
        }
        if let Some(img) = pick(PbrSlot::Occlusion) {
            let (mime, b) = fit_image_bytes(&img.bytes, opts.max_dim)?;
            slots.occlusion = push(stored(&img.name, mime, &b), &mut textures);
        }
    }

    let mut hash_src = String::new();
    for t in &textures {
        hash_src.push_str(&t.id);
    }
    let name = if opts.name.trim().is_empty() {
        "material".to_owned()
    } else {
        opts.name.trim().to_owned()
    };
    let material = CustomMaterial {
        id: format!("cm_lib_{}", crate::hash_text(&hash_src)),
        name,
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic,
        roughness,
        textures: slots,
        texture_scale_mm: opts.texture_scale_mm.clamp(1.0, 100_000.0),
        ..Default::default()
    };
    Ok(LibraryMaterial { material, textures })
}

/// 展開後的匯入檔：貼圖（png／jpeg）、GLB（內含 PBR 材質）與略過的檔數。
#[derive(Clone, Debug, Default)]
pub struct ExpandedImport {
    pub images: Vec<(String, Vec<u8>)>,
    pub glbs: Vec<(String, Vec<u8>)>,
    pub skipped: usize,
}

fn is_glb(bytes: &[u8]) -> bool {
    bytes.starts_with(b"glTF")
}

/// 展開匯入的檔案：zip 取出裡面的 png／jpeg／glb，其他直接分類。
/// 其餘格式略過並計數。
pub fn expand_import_files(files: Vec<(String, Vec<u8>)>) -> Result<ExpandedImport, String> {
    let mut out = ExpandedImport::default();
    let take = |out: &mut ExpandedImport, name: String, bytes: Vec<u8>| {
        if crate::texture::image_mime(&bytes).is_some() {
            out.images.push((name, bytes));
        } else if is_glb(&bytes) {
            out.glbs.push((name, bytes));
        } else {
            out.skipped += 1;
        }
    };
    for (name, bytes) in files {
        if bytes.starts_with(b"PK\x03\x04") || name.to_ascii_lowercase().ends_with(".zip") {
            let entries =
                crate::dx123::read_zip(&bytes).map_err(|_| format!("無法讀取壓縮檔：{name}"))?;
            for e in entries {
                // 略過 macOS 壓縮附帶的 __MACOSX/._ 檔
                let base = e.name.rsplit('/').next().unwrap_or(&e.name);
                if e.name.starts_with("__MACOSX") || base.starts_with("._") || base.is_empty() {
                    continue;
                }
                take(&mut out, base.to_owned(), e.data);
            }
        } else {
            take(&mut out, name, bytes);
        }
    }
    Ok(out)
}

// ───────────────────────── GLB 內的 PBR 材質 ─────────────────────────

/// GLB 檔裡找到的一個材質，附它最大貼圖的尺寸（解析度建議用）。
#[derive(Clone, Debug)]
pub struct GlbMaterial {
    pub item: LibraryMaterial,
    /// 最大貼圖的寬高；沒有貼圖時為 None。
    pub largest: Option<(u32, u32)>,
}

/// 由 GLB 取出 PBR 材質（含內嵌貼圖），轉成材質庫項目。
/// glTF 的 metallicRoughness／normal／occlusion／emissive 慣例與本程式
/// 的渲染一致，直接沿用；材質與貼圖改用內容雜湊 id，同一檔重匯不重複。
pub fn materials_from_glb(bytes: &[u8], file_name: &str) -> Result<Vec<GlbMaterial>, String> {
    let stem = file_stem(file_name).to_owned();
    let imp = crate::glb::parse_glb(bytes, &stem)?;
    let mut out: Vec<GlbMaterial> = Vec::new();
    for (i, m) in imp.materials.iter().enumerate() {
        let mut item = library_item_from(m, &imp.textures);
        // 貼圖 id 換成內容雜湊
        let mut remap: Vec<(String, String)> = Vec::new();
        for t in &mut item.textures {
            let new_id = format!("tex_{}", crate::hash_text(&t.data));
            remap.push((t.id.clone(), new_id.clone()));
            t.id = new_id;
        }
        let mat = &mut item.material;
        for r in [
            &mut mat.textures.base_color,
            &mut mat.textures.metallic_roughness,
            &mut mat.textures.normal,
            &mut mat.textures.emissive,
            &mut mat.textures.occlusion,
        ]
        .into_iter()
        .flatten()
        {
            if let Some((_, n)) = remap.iter().find(|(o, _)| *o == r.texture) {
                r.texture = n.clone();
            }
        }
        if mat.name.trim().is_empty() {
            mat.name = if imp.materials.len() > 1 {
                format!("{stem} {}", i + 1)
            } else {
                stem.clone()
            };
        }
        mat.id = String::new();
        let key = serde_json::to_string(&*mat).unwrap_or_default();
        mat.id = format!("cm_lib_{}", crate::hash_text(&key));
        if out.iter().any(|g| g.item.material.id == item.material.id) {
            continue;
        }
        let largest = item
            .textures
            .iter()
            .filter_map(|t| crate::b64::decode(&t.data).ok())
            .filter_map(|b| image_size(&b).ok())
            .max_by_key(|(w, h)| (*w).max(*h));
        out.push(GlbMaterial { item, largest });
    }
    if out.is_empty() {
        return Err("這個 GLB 裡沒有材質".into());
    }
    Ok(out)
}

/// 底色貼圖縮圖（材質庫清單用）：回傳 (寬, 高, RGBA)。
pub fn thumbnail_rgba(bytes: &[u8], max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = load(bytes).ok()?.thumbnail(max_dim, max_dim).to_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

/// 匯入預覽用的小圖：解碼後縮到最長邊 `max_dim`，存成 PNG。
/// 預覽時拿這些小圖代替原圖組材質，改槽位才不會每次都重新解碼大圖。
pub fn preview_image_bytes(bytes: &[u8], max_dim: u32) -> Result<Vec<u8>, String> {
    let img = load(bytes)?;
    // 預覽不需要 Lanczos 的銳利度，用快速的區域平均縮圖
    let img = if max_dim > 0 && img.width().max(img.height()) > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    encode_png(&img)
}

/// 把材質庫項目的貼圖解成渲染用的槽位（內建貼圖也算進去）。
/// 解不開的貼圖略過，不讓整個預覽失敗。
pub fn texture_slots(item: &LibraryMaterial) -> crate::texture::TextureSlots {
    let m = &item.material;
    let mut slots = m
        .builtin_texture
        .as_deref()
        .map(crate::texture::builtin_texture_slots)
        .unwrap_or_default();
    let decode = |r: Option<&TextureRef>| {
        let r = r?;
        let t = item.textures.iter().find(|t| t.id == r.texture)?;
        let bytes = crate::b64::decode(&t.data).ok()?;
        crate::texture::decode_image_bytes(&bytes).ok()
    };
    if let Some(t) = decode(m.textures.base_color.as_ref()) {
        slots.base_color = Some(t);
    }
    if let Some(t) = decode(m.textures.metallic_roughness.as_ref()) {
        slots.metallic_roughness = Some(t);
    }
    if let Some(t) = decode(m.textures.normal.as_ref()) {
        slots.normal = Some(t);
    }
    if let Some(t) = decode(m.textures.emissive.as_ref()) {
        slots.emissive = Some(t);
    }
    if let Some(t) = decode(m.textures.occlusion.as_ref()) {
        slots.occlusion = Some(t);
    }
    slots
}

/// 把材質庫項目的貼圖縮到最長邊不超過 `max_dim`（0＝不動）。
/// 縮圖後貼圖 id 跟著換（內容雜湊），定義的引用一併更新。
pub fn fit_library_material(item: &mut LibraryMaterial, max_dim: u32) -> Result<(), String> {
    if max_dim == 0 {
        return Ok(());
    }
    let mut remap: Vec<(String, String)> = Vec::new();
    for t in &mut item.textures {
        let bytes = crate::b64::decode(&t.data).map_err(|e| e.to_string())?;
        let (mime, fitted) = fit_image_bytes(&bytes, max_dim)?;
        if fitted == bytes {
            continue;
        }
        let new_id = format!("tex_{}", crate::hash_bytes(&fitted));
        remap.push((t.id.clone(), new_id.clone()));
        t.id = new_id;
        t.mime = mime.to_owned();
        t.data = crate::b64::encode(&fitted);
    }
    let m = &mut item.material;
    for r in [
        &mut m.textures.base_color,
        &mut m.textures.metallic_roughness,
        &mut m.textures.normal,
        &mut m.textures.emissive,
        &mut m.textures.occlusion,
    ]
    .into_iter()
    .flatten()
    {
        if let Some((_, n)) = remap.iter().find(|(o, _)| *o == r.texture) {
            r.texture = n.clone();
        }
    }
    Ok(())
}

/// 檔名自動配槽：每個槽位只給第一張；認不出的在只有一張圖時當底色，
/// 否則標成不使用。同槽位重複的也標不使用。
pub fn auto_assign(names: &[&str]) -> Vec<PbrSlot> {
    let single = names.len() == 1;
    let classified: Vec<PbrSlot> = names
        .iter()
        .map(|n| match classify_texture_name(n) {
            Some(s) => s,
            None if single => PbrSlot::BaseColor,
            None => PbrSlot::Ignore,
        })
        .collect();
    // 同一用途有多張時挑最合適的一張，其餘不使用：
    // 底色 basecolor／albedo 優先於 diffuse（diffuse 常烘進光影）、
    // 粗糙度優先於光澤度、OpenGL 法線優先於 DirectX。
    let group = |s: PbrSlot| match s {
        PbrSlot::Roughness | PbrSlot::Gloss => 1,
        PbrSlot::Normal | PbrSlot::NormalDx => 2,
        PbrSlot::BaseColor => 3,
        PbrSlot::Metallic => 4,
        PbrSlot::Occlusion => 5,
        PbrSlot::Packed => 6,
        PbrSlot::Emissive => 7,
        PbrSlot::Height | PbrSlot::Ignore => 0,
    };
    let rank = |i: usize| -> u8 {
        match classified[i] {
            PbrSlot::Gloss | PbrSlot::NormalDx => 1,
            PbrSlot::BaseColor => {
                let toks = name_tokens(file_stem(names[i]));
                let joined = toks.join("");
                if joined.contains("basecolor") || toks.iter().any(|t| t == "albedo") {
                    0
                } else if toks.iter().any(|t| t == "diffuse" || t == "diff") {
                    2
                } else {
                    1
                }
            }
            _ => 0,
        }
    };
    let mut out = classified.clone();
    for i in 0..names.len() {
        let g = group(classified[i]);
        if g == 0 {
            continue;
        }
        let best = (0..names.len())
            .filter(|&j| group(classified[j]) == g)
            .min_by_key(|&j| (rank(j), j))
            .unwrap_or(i);
        if best != i {
            out[i] = PbrSlot::Ignore;
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn 槽位_key_可以找回() {
        for &s in PbrSlot::ALL {
            assert_eq!(PbrSlot::from_key(s.key()), Some(s));
        }
        assert_eq!(PbrSlot::from_key("nope"), None);
    }

    use super::*;

    fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
        encode_png(&image::DynamicImage::ImageRgb8(img)).unwrap()
    }

    #[test]
    fn 預覽小圖_縮小後組出材質_解得開槽位() {
        let big = png(600, 300, [200, 10, 10]);
        let small = preview_image_bytes(&big, 256).unwrap();
        assert_eq!(image_size(&small).unwrap(), (256, 128));
        let rough = preview_image_bytes(&png(64, 64, [90, 90, 90]), 256).unwrap();
        assert_eq!(image_size(&rough).unwrap(), (64, 64));
        let images = [
            ImportImage {
                name: "a_color.png".into(),
                bytes: small,
                slot: PbrSlot::BaseColor,
            },
            ImportImage {
                name: "a_rough.png".into(),
                bytes: rough,
                slot: PbrSlot::Roughness,
            },
        ];
        let opts = ImportOptions {
            name: "a".into(),
            max_dim: 0,
            texture_scale_mm: 100.0,
        };
        let item = build_material(&images, &opts).unwrap();
        let slots = texture_slots(&item);
        let base = slots.base_color.unwrap();
        assert_eq!((base.width, base.height), (256, 128));
        assert_eq!(base.rgba[0], 200);
        assert!(slots.metallic_roughness.is_some());
        assert!(slots.normal.is_none());
    }

    #[test]
    fn classify_common_names() {
        use PbrSlot::*;
        let cases = [
            ("Wood049_2K_Color.jpg", BaseColor),
            ("Wood049_2K_NormalGL.jpg", Normal),
            ("Wood049_2K_NormalDX.jpg", NormalDx),
            ("Wood049_2K_Roughness.jpg", Roughness),
            ("Wood049_2K_Displacement.jpg", Height),
            ("Metal_4K_Metalness.png", Metallic),
            ("Metal_4K_AmbientOcclusion.png", Occlusion),
            ("brick_wall_diff_1k.jpg", BaseColor),
            ("brick_wall_nor_gl_1k.png", Normal),
            ("brick_wall_nor_dx_1k.png", NormalDx),
            ("brick_wall_rough_1k.png", Roughness),
            ("brick_wall_arm_1k.png", Packed),
            ("brick_wall_ao_1k.png", Occlusion),
            ("RockBaseColor.png", BaseColor),
            ("rock_albedo.png", BaseColor),
            ("rock_gloss.png", Gloss),
            ("rock_emissive.png", Emissive),
            ("rock_opacity.png", Ignore),
        ];
        for (n, want) in cases {
            assert_eq!(classify_texture_name(n), Some(want), "{n}");
        }
        assert_eq!(classify_texture_name("photo123.jpg"), None);
    }

    #[test]
    fn auto_assign_single_and_duplicates() {
        assert_eq!(auto_assign(&["photo.jpg"]), vec![PbrSlot::BaseColor]);
        assert_eq!(
            auto_assign(&["a_color.png", "a_nor_gl.png", "a_nor_dx.png", "misc.png"]),
            vec![
                PbrSlot::BaseColor,
                PbrSlot::Normal,
                PbrSlot::Ignore,
                PbrSlot::Ignore
            ]
        );
    }

    #[test]
    fn suggests_name_from_common_prefix() {
        assert_eq!(
            suggest_material_name(&["Wood049_2K_Color.jpg", "Wood049_2K_NormalGL.jpg"]),
            "Wood049"
        );
        assert_eq!(
            suggest_material_name(&["brick_wall_diff_1k.jpg", "brick_wall_rough_1k.png"]),
            "brick wall"
        );
        assert_eq!(suggest_material_name(&["photo.jpg"]), "photo");
    }

    #[test]
    fn resolution_advice_rules() {
        let a = resolution_advice(4096, 4096);
        assert!(a.over_limit && !a.low && !a.non_square);
        assert_eq!(a.suggested, MAX_TEXTURE_DIM);
        let b = resolution_advice(800, 600);
        assert!(!b.over_limit && b.non_square && !b.low);
        assert_eq!(b.suggested, 0);
        assert!(resolution_advice(128, 128).low);
        let s = set_advice(&[(2048, 2048), (512, 512)]).unwrap();
        assert_eq!(s.suggested, MAX_TEXTURE_DIM);
    }

    #[test]
    fn fit_keeps_original_when_small_and_shrinks_big() {
        let small = png(64, 64, [10, 20, 30]);
        let (_, same) = fit_image_bytes(&small, 1024).unwrap();
        assert_eq!(same, small);
        let big = png(300, 150, [10, 20, 30]);
        let (mime, out) = fit_image_bytes(&big, 100).unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(image_size(&out).unwrap(), (100, 50));
    }

    #[test]
    fn builds_pbr_set_with_packed_mr_and_dx_flip() {
        let images = vec![
            ImportImage {
                name: "x_color.png".into(),
                bytes: png(8, 8, [200, 100, 50]),
                slot: PbrSlot::BaseColor,
            },
            ImportImage {
                name: "x_nor_dx.png".into(),
                bytes: png(8, 8, [128, 40, 255]),
                slot: PbrSlot::NormalDx,
            },
            ImportImage {
                name: "x_rough.png".into(),
                bytes: png(8, 8, [60, 60, 60]),
                slot: PbrSlot::Roughness,
            },
            ImportImage {
                name: "x_metal.png".into(),
                bytes: png(4, 4, [255, 255, 255]),
                slot: PbrSlot::Metallic,
            },
            ImportImage {
                name: "x_ao.png".into(),
                bytes: png(8, 8, [90, 90, 90]),
                slot: PbrSlot::Occlusion,
            },
            ImportImage {
                name: "x_disp.png".into(),
                bytes: png(8, 8, [0, 0, 0]),
                slot: PbrSlot::Height,
            },
        ];
        let item = build_material(
            &images,
            &ImportOptions {
                name: "X".into(),
                max_dim: 0,
                texture_scale_mm: 200.0,
            },
        )
        .unwrap();
        let m = &item.material;
        assert!(m.id.starts_with("cm_lib_"));
        assert_eq!(m.name, "X");
        assert_eq!((m.metallic, m.roughness), (1.0, 1.0));
        assert_eq!(m.texture_scale_mm, 200.0);
        assert!(m.textures.base_color.is_some() && m.textures.normal.is_some());
        assert!(m.textures.metallic_roughness.is_some() && m.textures.occlusion.is_some());
        assert_eq!(item.textures.len(), 4);
        let find = |r: &Option<TextureRef>| {
            let id = &r.as_ref().unwrap().texture;
            let t = item.textures.iter().find(|t| &t.id == id).unwrap();
            image::load_from_memory(&crate::b64::decode(&t.data).unwrap())
                .unwrap()
                .to_rgb8()
        };
        let mr = find(&m.textures.metallic_roughness);
        assert_eq!(mr.dimensions(), (8, 8));
        assert_eq!(mr.get_pixel(3, 3).0, [255, 60, 255]);
        let n = find(&m.textures.normal);
        assert_eq!(n.get_pixel(0, 0).0[1], 255 - 40);
        // 同一組貼圖 id 穩定
        let again = build_material(
            &images,
            &ImportOptions {
                name: "Y".into(),
                max_dim: 0,
                texture_scale_mm: 100.0,
            },
        )
        .unwrap();
        assert_eq!(again.material.id, m.id);
    }

    #[test]
    fn gloss_inverts_and_missing_metal_means_dielectric() {
        let images = vec![ImportImage {
            name: "g.png".into(),
            bytes: png(2, 2, [200, 200, 200]),
            slot: PbrSlot::Gloss,
        }];
        let item = build_material(
            &images,
            &ImportOptions {
                name: "G".into(),
                max_dim: 0,
                texture_scale_mm: 100.0,
            },
        )
        .unwrap();
        assert_eq!(item.material.metallic, 0.0);
        let t = &item.textures[0];
        let img = image::load_from_memory(&crate::b64::decode(&t.data).unwrap())
            .unwrap()
            .to_rgb8();
        assert_eq!(img.get_pixel(0, 0).0, [255, 55, 255]);
    }

    #[test]
    fn rejects_set_without_usable_maps() {
        let images = vec![ImportImage {
            name: "h.png".into(),
            bytes: png(2, 2, [0, 0, 0]),
            slot: PbrSlot::Height,
        }];
        assert!(
            build_material(
                &images,
                &ImportOptions {
                    name: "H".into(),
                    max_dim: 0,
                    texture_scale_mm: 100.0
                }
            )
            .is_err()
        );
    }

    #[test]
    fn library_json_roundtrip_and_merge() {
        let mut lib = MaterialLibrary::default();
        let item = build_material(
            &[ImportImage {
                name: "p.png".into(),
                bytes: png(4, 4, [1, 2, 3]),
                slot: PbrSlot::BaseColor,
            }],
            &ImportOptions {
                name: "P".into(),
                max_dim: 0,
                texture_scale_mm: 100.0,
            },
        )
        .unwrap();
        assert!(lib.upsert(item.clone()));
        assert!(!lib.upsert(item.clone()));
        let text = lib.to_json().unwrap();
        let back = MaterialLibrary::from_json(&text).unwrap();
        assert_eq!(back, lib);
        let mut other = MaterialLibrary::default();
        assert_eq!(other.merge(back), 1);
        assert!(other.contains(&item.material.id));
        assert!(MaterialLibrary::from_json("{\"format\":\"x\",\"version\":1}").is_err());
        assert!(other.remove(&item.material.id));
        // 從文件貼圖池組項目只帶引用到的貼圖
        let pool = vec![
            item.textures[0].clone(),
            StoredTexture {
                id: "other".into(),
                mime: "image/png".into(),
                data: String::new(),
                name: None,
            },
        ];
        let li = library_item_from(&item.material, &pool);
        assert_eq!(li.textures.len(), 1);
    }

    #[test]
    fn expands_zip_and_skips_non_images() {
        let zip = crate::mesh3mf::zip_stored(&[
            ("set/a_color.png", &png(2, 2, [1, 1, 1])),
            ("set/readme.txt", b"hi"),
            ("__MACOSX/set/._a_color.png", b"junk"),
        ])
        .unwrap();
        let got = expand_import_files(vec![
            ("set.zip".into(), zip),
            ("b.txt".into(), b"no".to_vec()),
            ("chair.glb".into(), b"glTF\x02\0\0\0rest".to_vec()),
        ])
        .unwrap();
        assert_eq!(got.images.len(), 1);
        assert_eq!(got.images[0].0, "a_color.png");
        assert_eq!(got.glbs.len(), 1);
        assert_eq!(got.skipped, 2);
    }

    fn glb_with_texture(size: u32) -> Vec<u8> {
        use crate::glb::{GlbItem, write_glb};
        // 一個三角形＋UV
        let tris = [0.0f32, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0, 0.0];
        let uv = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0];
        let tex = stored("wood", "image/png", &png(size, size, [120, 80, 40]));
        let custom = CustomMaterial {
            id: "cm_x".into(),
            name: "Oak".into(),
            metallic: 0.0,
            roughness: 0.6,
            textures: crate::MaterialTextures {
                base_color: tref(&tex),
                normal: tref(&tex),
                ..Default::default()
            },
            ..Default::default()
        };
        let textures = [tex];
        let item = GlbItem {
            parts: Vec::new(),
            tris: &tris,
            name: "board",
            color: "#ffffff",
            mat: None,
            custom: Some(&custom),
            double_sided: false,
            uv: Some(&uv),
            textures: &textures,
        };
        write_glb(&[item]).unwrap()
    }

    #[test]
    fn auto_assign_prefers_albedo_roughness_and_gl_normal() {
        let names = [
            "Metal_4k_Albedo.jpg",
            "Metal_4k_Diffuse.jpg",
            "Metal_4k_Glossiness.jpg",
            "Metal_4k_Metallic.jpg",
            "Metal_4k_Normal.jpg",
            "Metal_4k_Roughness.jpg",
            "Metal_4k_Specular.jpg",
        ];
        use PbrSlot::*;
        assert_eq!(
            auto_assign(&names),
            vec![
                BaseColor, Ignore, Ignore, Metallic, Normal, Roughness, Ignore
            ]
        );
        assert_eq!(suggest_material_name(&names), "Metal");
        assert_eq!(
            auto_assign(&["x_normal_dx.png", "x_normal_gl.png", "x_diffuse.png"]),
            vec![Ignore, Normal, BaseColor]
        );
    }

    #[test]
    fn glb_materials_become_library_items() {
        let bytes = glb_with_texture(64);
        let found = materials_from_glb(&bytes, "chair.glb").unwrap();
        assert_eq!(found.len(), 1);
        let g = &found[0];
        assert_eq!(g.item.material.name, "Oak");
        assert!(g.item.material.id.starts_with("cm_lib_"));
        assert_eq!(g.largest, Some((64, 64)));
        assert_eq!(g.item.textures.len(), 1, "同一張貼圖只存一份");
        let id = &g.item.textures[0].id;
        assert_eq!(
            g.item
                .material
                .textures
                .base_color
                .as_ref()
                .unwrap()
                .texture,
            *id
        );
        assert_eq!(
            g.item.material.textures.normal.as_ref().unwrap().texture,
            *id
        );
        // 重匯同一檔 id 不變（不會重複加入材質庫）
        let again = materials_from_glb(&bytes, "chair.glb").unwrap();
        assert_eq!(again[0].item.material.id, g.item.material.id);
        assert!(materials_from_glb(b"nope", "x.glb").is_err());
    }

    #[test]
    fn fit_library_material_shrinks_and_remaps() {
        let mut item = materials_from_glb(&glb_with_texture(2048), "big.glb")
            .unwrap()
            .remove(0)
            .item;
        let old = item.textures[0].id.clone();
        fit_library_material(&mut item, 512).unwrap();
        let t = &item.textures[0];
        assert_ne!(t.id, old);
        let b = crate::b64::decode(&t.data).unwrap();
        assert_eq!(image_size(&b).unwrap(), (512, 512));
        assert_eq!(
            item.material.textures.base_color.as_ref().unwrap().texture,
            t.id
        );
        assert_eq!(
            item.material.textures.normal.as_ref().unwrap().texture,
            t.id
        );
        // 0＝保留原圖
        let before = item.clone();
        fit_library_material(&mut item, 0).unwrap();
        assert_eq!(item, before);
    }
}
