//! 貼圖解碼與內建程序貼圖（0.3 階段 C）。
//!
//! 自訂貼圖（GLB 匯入保留／使用者上傳 png・jpeg）以 `image` 解碼為
//! RGBA8 供 GPU 上傳；文件裡仍保存原始位元組（base64），不重新編碼。
//! 內建貼圖庫程序生成（木紋／拉絲／皮革／石材），不打包圖檔、
//! WASM 友善；每組含 base_color／metallic_roughness／normal 三槽位，
//! triplanar 取樣（CAD 面無 UV），比例以 mm 計（`texture_scale_mm`）。

/// 解碼後的 RGBA8 貼圖（列優先、左上原點）。
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 一組材質貼圖槽位（渲染用；None 表示該槽位無貼圖）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureSlots {
    pub base_color: Option<DecodedTexture>,
    pub metallic_roughness: Option<DecodedTexture>,
    pub normal: Option<DecodedTexture>,
    pub emissive: Option<DecodedTexture>,
    pub occlusion: Option<DecodedTexture>,
}

impl TextureSlots {
    pub fn is_empty(&self) -> bool {
        self.base_color.is_none()
            && self.metallic_roughness.is_none()
            && self.normal.is_none()
            && self.emissive.is_none()
            && self.occlusion.is_none()
    }
}

/// 貼圖邊長上限：超過縮小（保比例），避免大圖吃爆 GPU／WASM 記憶體。
pub const MAX_TEXTURE_DIM: u32 = 1024;

/// 解碼 png／jpeg 位元組為 RGBA8；格式不支援或損壞回 Err。
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedTexture, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("貼圖解碼失敗：{e}"))?;
    let img = if img.width() > MAX_TEXTURE_DIM || img.height() > MAX_TEXTURE_DIM {
        img.resize(
            MAX_TEXTURE_DIM,
            MAX_TEXTURE_DIM,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(DecodedTexture {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

/// 由 mime 猜副檔名（上傳驗證用）；只收 png／jpeg（D-R6）。
pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => Some("image/png"),
        image::ImageFormat::Jpeg => Some("image/jpeg"),
        _ => None,
    }
}

/// 內建貼圖庫一項（程序生成，id 存進 `CustomMaterial::builtin_texture`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuiltinTexture {
    pub id: &'static str,
    pub name: &'static str,
    /// 建議底色（linear RGBA，套用時寫入自訂材質）。
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// 建議 triplanar 比例（mm／一張貼圖）。
    pub scale_mm: f32,
}

pub const BUILTIN_TEXTURES: &[BuiltinTexture] = &[
    BuiltinTexture {
        id: "wood",
        name: "木紋",
        base_color: [0.45, 0.26, 0.12, 1.0],
        metallic: 0.0,
        roughness: 0.68,
        scale_mm: 240.0,
    },
    BuiltinTexture {
        id: "brushed",
        name: "拉絲金屬",
        base_color: [0.55, 0.57, 0.60, 1.0],
        metallic: 1.0,
        roughness: 0.38,
        scale_mm: 120.0,
    },
    BuiltinTexture {
        id: "leather",
        name: "皮革",
        base_color: [0.16, 0.09, 0.05, 1.0],
        metallic: 0.0,
        roughness: 0.82,
        scale_mm: 90.0,
    },
    BuiltinTexture {
        id: "stone",
        name: "石材",
        base_color: [0.42, 0.42, 0.44, 1.0],
        metallic: 0.0,
        roughness: 0.9,
        scale_mm: 300.0,
    },
];

pub fn builtin_texture(id: &str) -> Option<&'static BuiltinTexture> {
    BUILTIN_TEXTURES.iter().find(|b| b.id == id)
}

const SIZE: u32 = 256;

/// 確定性雜湊（0..1），程序貼圖無亂數種子、每次生成一致。
fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    h ^= h >> 13;
    h = h.wrapping_mul(0xcb2c_9c35);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

/// 可平鋪 value noise（格點取模，平鋪無接縫）。
fn noise(u: f32, v: f32, cells: i32) -> f32 {
    let x = u * cells as f32;
    let y = v * cells as f32;
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let at = |dx: i32, dy: i32| hash2((x0 + dx).rem_euclid(cells), (y0 + dy).rem_euclid(cells));
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * sx;
    let bot = at(0, 1) + (at(1, 1) - at(0, 1)) * sx;
    top + (bot - top) * sy
}

/// 矩形格點可平鋪 noise（拉絲：u 低頻、v 高頻）。
fn noise_rect(u: f32, v: f32, cx: i32, cy: i32) -> f32 {
    let (x, y) = (u * cx as f32, v * cy as f32);
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let at = |dx: i32, dy: i32| hash2((x0 + dx).rem_euclid(cx), (y0 + dy).rem_euclid(cy));
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * sx;
    let bot = at(0, 1) + (at(1, 1) - at(0, 1)) * sx;
    top + (bot - top) * sy
}

fn fbm(u: f32, v: f32) -> f32 {
    noise(u, v, 4) * 0.5 + noise(u, v, 8) * 0.3 + noise(u, v, 16) * 0.2
}

/// 內建貼圖高度場（0..1）與底色倍率；base／normal／roughness 共用同一場。
fn builtin_field(id: &str, u: f32, v: f32) -> (f32, f32) {
    match id {
        "wood" => {
            // 年輪：沿 v 的條紋＋fbm 扭曲
            let ring = ((v * 9.0 + fbm(u, v) * 1.6) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let grain = noise(u, v, 64) * 0.12;
            (ring * 0.7 + grain, 0.72 + ring * 0.45)
        }
        "brushed" => {
            // 拉絲：沿 u 拉長的細條紋（v 高頻、u 低頻）
            let streak = noise_rect(u, v, 3, 96);
            (streak, 0.88 + streak * 0.2)
        }
        "leather" => {
            // 皮革毛孔：細胞狀凹凸
            let cell = noise(u, v, 28);
            let pore = noise(u, v, 72);
            ((cell * 0.6 + pore * 0.4), 0.82 + cell * 0.3)
        }
        _ => {
            // 石材：大塊斑駁＋細砂
            let blotch = fbm(u, v);
            let sand = noise(u, v, 96) * 0.15;
            (blotch * 0.8 + sand, 0.78 + blotch * 0.4)
        }
    }
}

/// 生成內建貼圖三槽位（256²，可平鋪）。未知 id 回空組。
pub fn builtin_texture_slots(id: &str) -> TextureSlots {
    let Some(def) = builtin_texture(id) else {
        return TextureSlots::default();
    };
    let n = SIZE as usize;
    let mut base = Vec::with_capacity(n * n * 4);
    let mut mr = Vec::with_capacity(n * n * 4);
    let mut height = vec![0.0f32; n * n];
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / SIZE as f32, y as f32 / SIZE as f32);
            let (h, mul) = builtin_field(id, u, v);
            height[y * n + x] = h;
            // base_color 槽位存 sRGB 顯示值（shader 以 sRGB 解碼，比照 glTF）
            for c in 0..3 {
                let lin = (def.base_color[c] * mul).clamp(0.0, 1.0);
                let s = if lin <= 0.003_130_8 {
                    lin * 12.92
                } else {
                    1.055 * lin.powf(1.0 / 2.4) - 0.055
                };
                base.push((s.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            base.push(255);
            // metallic_roughness：G=roughness 倍率、B=metallic 倍率
            // （glTF 慣例 factor×texture；倍率以 1 為中心，數值編輯才有效）
            let rough_mul = (1.0 + (h - 0.5) * 0.5).clamp(0.05, 1.0);
            mr.push(255);
            mr.push((rough_mul * 255.0).round() as u8);
            mr.push(255);
            mr.push(255);
        }
    }
    // normal：高度場梯度（wrap 取樣保平鋪）
    let mut normal = Vec::with_capacity(n * n * 4);
    let strength = 2.2f32;
    for y in 0..n {
        for x in 0..n {
            let xl = height[y * n + (x + n - 1) % n];
            let xr = height[y * n + (x + 1) % n];
            let yu = height[((y + n - 1) % n) * n + x];
            let yd = height[((y + 1) % n) * n + x];
            let dx = (xl - xr) * strength;
            let dy = (yd - yu) * strength;
            let len = (dx * dx + dy * dy + 1.0).sqrt();
            for c in [dx / len, dy / len, 1.0 / len] {
                normal.push(((c * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            normal.push(255);
        }
    }
    let tex = |rgba: Vec<u8>| {
        Some(DecodedTexture {
            width: SIZE,
            height: SIZE,
            rgba,
        })
    };
    TextureSlots {
        base_color: tex(base),
        metallic_roughness: tex(mr),
        normal: tex(normal),
        emissive: None,
        occlusion: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_slots_generated_and_tileable() {
        for def in BUILTIN_TEXTURES {
            let slots = builtin_texture_slots(def.id);
            let base = slots.base_color.as_ref().unwrap();
            assert_eq!((base.width, base.height), (SIZE, SIZE));
            assert_eq!(base.rgba.len(), (SIZE * SIZE * 4) as usize);
            assert!(slots.metallic_roughness.is_some() && slots.normal.is_some());
            // 平鋪：左右邊高度場連續（u=0 與 u=1 同值）
            let (h0, _) = builtin_field(def.id, 0.0, 0.37);
            let (h1, _) = builtin_field(def.id, 1.0, 0.37);
            assert!((h0 - h1).abs() < 0.05, "{} {h0} {h1}", def.id);
        }
        assert!(builtin_texture_slots("nope").is_empty());
    }

    #[test]
    fn decode_png_roundtrip_and_reject_garbage() {
        // 2x1 紅藍 png（image 編碼後解碼）
        let mut buf = std::io::Cursor::new(Vec::new());
        let img = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        let bytes = buf.into_inner();
        assert_eq!(image_mime(&bytes), Some("image/png"));
        let dec = decode_image_bytes(&bytes).unwrap();
        assert_eq!((dec.width, dec.height), (2, 1));
        assert_eq!(&dec.rgba[0..4], &[255, 0, 0, 255]);
        assert!(decode_image_bytes(b"not an image").is_err());
        assert_eq!(image_mime(b"not an image"), None);
    }
}
