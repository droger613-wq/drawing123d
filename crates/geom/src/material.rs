//! L0 材質預設目錄與色彩換算工具（零外部貼圖、相容 V16 materials.ts）。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MaterialTextureKind {
    None = 0,
    Brushed = 1,
    Wood = 2,
    Frosted = 3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub color: &'static str,
    pub metalness: f32,
    pub roughness: f32,
    pub opacity: f32,
    pub clearcoat: f32,
    pub texture: MaterialTextureKind,
}

#[derive(Clone, Copy, Debug)]
pub struct MaterialCategory {
    pub id: &'static str,
    pub name: &'static str,
    pub items: &'static [MaterialPreset],
}

pub const PALETTE: &[&str] = &[
    "#8aa4c2", "#d9534f", "#f0ad4e", "#f7e463", "#5cb85c",
    "#3fb6b2", "#428bca", "#8e6bc4", "#e57fb1", "#7f8c8d",
    "#ffffff", "#4a4a4a", "#b5835a", "#c0d860", "#2c3e50",
];

const DEFAULT_ITEMS: &[MaterialPreset] = &[MaterialPreset {
    id: "default",
    name: "預設",
    color: "#8aa4c2",
    metalness: 0.05,
    roughness: 0.55,
    opacity: 1.0,
    clearcoat: 0.0,
    texture: MaterialTextureKind::None,
}];

const BRUSHED_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "brushed-aluminum",
        name: "拉絲鋁",
        color: "#c9cdd2",
        metalness: 1.0,
        roughness: 0.38,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Brushed,
    },
    MaterialPreset {
        id: "brushed-steel",
        name: "拉絲不鏽鋼",
        color: "#a7acb2",
        metalness: 1.0,
        roughness: 0.42,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Brushed,
    },
    MaterialPreset {
        id: "brushed-brass",
        name: "拉絲黃銅",
        color: "#c9a65a",
        metalness: 1.0,
        roughness: 0.40,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Brushed,
    },
];

const POLISHED_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "polished-chrome",
        name: "鏡面鉻",
        color: "#eceef1",
        metalness: 1.0,
        roughness: 0.06,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "polished-gold",
        name: "亮面金",
        color: "#e8c25c",
        metalness: 1.0,
        roughness: 0.12,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "polished-copper",
        name: "亮面銅",
        color: "#d98c5f",
        metalness: 1.0,
        roughness: 0.14,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
];

const WOOD_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "wood-oak",
        name: "橡木",
        color: "#c99a62",
        metalness: 0.0,
        roughness: 0.70,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Wood,
    },
    MaterialPreset {
        id: "wood-walnut",
        name: "胡桃木",
        color: "#71492f",
        metalness: 0.0,
        roughness: 0.65,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Wood,
    },
    MaterialPreset {
        id: "wood-maple",
        name: "楓木",
        color: "#e4c495",
        metalness: 0.0,
        roughness: 0.60,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Wood,
    },
];

const PAINTED_WOOD_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "painted-white",
        name: "白色烤漆",
        color: "#f2f1ec",
        metalness: 0.0,
        roughness: 0.30,
        opacity: 1.0,
        clearcoat: 0.60,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "painted-red",
        name: "紅色烤漆",
        color: "#b7332b",
        metalness: 0.0,
        roughness: 0.30,
        opacity: 1.0,
        clearcoat: 0.60,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "painted-blue",
        name: "藍色烤漆",
        color: "#2e5e9f",
        metalness: 0.0,
        roughness: 0.30,
        opacity: 1.0,
        clearcoat: 0.60,
        texture: MaterialTextureKind::None,
    },
];

const MATTE_PLASTIC_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "matte-white",
        name: "霧面白",
        color: "#e9e9e6",
        metalness: 0.0,
        roughness: 0.90,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "matte-gray",
        name: "霧面灰",
        color: "#8a8f96",
        metalness: 0.0,
        roughness: 0.90,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "matte-black",
        name: "霧面黑",
        color: "#2b2d31",
        metalness: 0.0,
        roughness: 0.92,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
];

const GLOSS_PLASTIC_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "gloss-red",
        name: "亮面紅",
        color: "#d93a2f",
        metalness: 0.0,
        roughness: 0.18,
        opacity: 1.0,
        clearcoat: 1.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "gloss-yellow",
        name: "亮面黃",
        color: "#f2c230",
        metalness: 0.0,
        roughness: 0.18,
        opacity: 1.0,
        clearcoat: 1.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "gloss-blue",
        name: "亮面藍",
        color: "#2f74d0",
        metalness: 0.0,
        roughness: 0.18,
        opacity: 1.0,
        clearcoat: 1.0,
        texture: MaterialTextureKind::None,
    },
];

const CLEAR_GLASS_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "glass-clear",
        name: "透明",
        color: "#e8f3f8",
        metalness: 0.0,
        roughness: 0.03,
        opacity: 0.28,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "glass-blue",
        name: "淺藍",
        color: "#9fd0ef",
        metalness: 0.0,
        roughness: 0.03,
        opacity: 0.35,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "glass-green",
        name: "淺綠",
        color: "#a9e0bf",
        metalness: 0.0,
        roughness: 0.03,
        opacity: 0.35,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
];

const FROSTED_GLASS_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "frosted-white",
        name: "磨砂白",
        color: "#eef3f5",
        metalness: 0.0,
        roughness: 0.65,
        opacity: 0.60,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Frosted,
    },
    MaterialPreset {
        id: "frosted-blue",
        name: "磨砂藍",
        color: "#b9d6ea",
        metalness: 0.0,
        roughness: 0.65,
        opacity: 0.60,
        clearcoat: 0.0,
        texture: MaterialTextureKind::Frosted,
    },
];

const OTHER_METAL_ITEMS: &[MaterialPreset] = &[
    MaterialPreset {
        id: "cast-iron",
        name: "鑄鐵",
        color: "#5b5e62",
        metalness: 0.90,
        roughness: 0.70,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "titanium",
        name: "鈦",
        color: "#8f8e8a",
        metalness: 1.0,
        roughness: 0.30,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
    MaterialPreset {
        id: "bronze",
        name: "青銅",
        color: "#9c6b3b",
        metalness: 1.0,
        roughness: 0.35,
        opacity: 1.0,
        clearcoat: 0.0,
        texture: MaterialTextureKind::None,
    },
];

pub const MATERIAL_CATEGORIES: &[MaterialCategory] = &[
    MaterialCategory { id: "default", name: "預設", items: DEFAULT_ITEMS },
    MaterialCategory { id: "brushed", name: "拉絲金屬", items: BRUSHED_ITEMS },
    MaterialCategory { id: "polished", name: "光澤金屬", items: POLISHED_ITEMS },
    MaterialCategory { id: "wood", name: "天然木材", items: WOOD_ITEMS },
    MaterialCategory { id: "painted-wood", name: "塗漆木材", items: PAINTED_WOOD_ITEMS },
    MaterialCategory { id: "matte-plastic", name: "無光塑膠", items: MATTE_PLASTIC_ITEMS },
    MaterialCategory { id: "gloss-plastic", name: "光澤塑膠", items: GLOSS_PLASTIC_ITEMS },
    MaterialCategory { id: "clear-glass", name: "透明玻璃", items: CLEAR_GLASS_ITEMS },
    MaterialCategory { id: "frosted-glass", name: "磨砂玻璃", items: FROSTED_GLASS_ITEMS },
    MaterialCategory { id: "other-metal", name: "其他金屬", items: OTHER_METAL_ITEMS },
];

pub fn material_preset(id: &str) -> &'static MaterialPreset {
    for cat in MATERIAL_CATEGORIES {
        for item in cat.items {
            if item.id == id {
                return item;
            }
        }
    }
    &DEFAULT_ITEMS[0]
}

/// 物體實際顯示的底色：預設材質或勾選疊加時使用物體顏色，否則採用材質預設顏色。
pub fn effective_color(preset_id: Option<&str>, overlay: bool, color: &str) -> String {
    match preset_id {
        None | Some("default") => color.to_owned(),
        Some(_) if overlay => color.to_owned(),
        Some(id) => material_preset(id).color.to_owned(),
    }
}

pub fn is_hex_color(s: &str) -> bool {
    let h = s.trim().trim_start_matches('#');
    (h.len() == 6 || h.len() == 3) && h.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn normalize_hex(s: &str) -> Option<String> {
    let h = s.trim().trim_start_matches('#').to_ascii_lowercase();
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    if h.len() == 3 {
        let mut out = String::with_capacity(7);
        out.push('#');
        for ch in h.chars() {
            out.push(ch);
            out.push(ch);
        }
        Some(out)
    } else if h.len() == 6 {
        Some(format!("#{h}"))
    } else {
        None
    }
}

pub fn parse_hex_color(hex: &str) -> [f32; 3] {
    if let Some(norm) = normalize_hex(hex) {
        let h = &norm[1..];
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
        }
    }
    [0.54, 0.64, 0.76]
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r1 + m, g1 + m, b1 + m]
}

pub fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let rgb = hsv_to_rgb(h, s, v);
    crate::rgb_to_hex(rgb)
}

pub fn hex_to_hsv(hex: &str) -> (f32, f32, f32) {
    let [r, g, b] = parse_hex_color(hex);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d) % 6.0)
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_lookup_and_color_roundtrip() {
        let p = material_preset("brushed-aluminum");
        assert_eq!(p.name, "拉絲鋁");
        assert_eq!(p.texture, MaterialTextureKind::Brushed);
        assert_eq!(effective_color(Some("brushed-aluminum"), false, "#ff0000"), "#c9cdd2");
        assert_eq!(effective_color(Some("brushed-aluminum"), true, "#ff0000"), "#ff0000");
        assert_eq!(effective_color(Some("default"), false, "#ff0000"), "#ff0000");

        let norm = normalize_hex("abc").unwrap();
        assert_eq!(norm, "#aabbcc");
        let (h, s, v) = hex_to_hsv("#3fa34d");
        let back = hsv_to_hex(h, s, v);
        assert_eq!(back, "#3fa34d");
    }
}
