//! `.123dx` 讀取入口：解 ZIP、逐個 ASM 區塊轉 STEP、套用 BulkStream 顏色。
//! 為什麼轉 STEP 文字而不是直接建幾何：核心已有 STEP 匯入（OCCT），
//! 沿用它可保留精確 B-rep，也不用為舊格式再維護一條建模路徑。
//! 顏色只在 BulkStream 外觀記錄數與全檔 body 數一致時才依序套用，
//! 對不齊就整批不套，避免把顏色貼到錯誤零件；面層級顏色尚未解析。
//! 零件命名與排序依檔名自然序（BREP2 在 BREP10 前），與舊版顯示順序一致。
//! 錯誤處理：單一區塊轉換失敗只記進第一個零件的 `skipped`，
//! 其餘零件照常回傳；全部失敗才整體 Err，讓使用者至少拿到能開的零件。
use super::{asm_res_abs, asm_to_step, asm_unit_scale, parse_asm, read_zip, ZipEntry};

/// 一個零件轉出的 STEP。
#[derive(Clone, Debug, PartialEq)]
pub struct Dx123Part {
    pub name: String,
    pub step: String,
    pub faces: usize,
    /// 無法轉換內容的原因。
    pub skipped: Vec<String>,
    /// 檔內材質顏色（`#rrggbb`）。
    pub color: Option<String>,
}

/// `Design1/BulkStream.dat` 裡的零件顏色，依出現順序（與 ASM 的 body 順序一致）。
// 掃描方式：找「int32=1、位元組 0、長度、UTF-16LE 代號」的簽名，
// 再回頭讀簽名前 21 位元組的 RGBA；格式無目錄，只能這樣對齊。
/// 每筆格式：float32×4（RGBA）、int32 = 1、位元組 0、int32 長度 N、UTF-16LE 外觀代號。
fn bulk_colors(b: &[u8]) -> Vec<String> {
    let f32_at = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let mut out = Vec::new();
    let mut i = 21;
    while i + 8 <= b.len() {
        let at = i;
        i += 1;
        if b[at - 5..at] != [1, 0, 0, 0, 0] {
            continue;
        }
        let n = u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        if !(3..=48).contains(&n) || at + 4 + 2 * n > b.len() {
            continue;
        }
        let name = &b[at + 4..at + 4 + 2 * n];
        let valid = name.chunks_exact(2).enumerate().all(|(k, c)| {
            c[1] == 0 && (c[0].is_ascii_alphabetic() || (k > 0 && (c[0].is_ascii_digit() || matches!(c[0], b'_' | b'-'))))
        });
        if !valid {
            continue;
        }
        let rgba = [0, 1, 2, 3].map(|c| f32_at(at - 21 + 4 * c));
        if !rgba.iter().all(|&x| x.is_finite() && (0.0..=1.0001).contains(&x)) {
            continue;
        }
        let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.push(format!("#{:02x}{:02x}{:02x}", byte(rgba[0]), byte(rgba[1]), byte(rgba[2])));
        i = at + 4 + 2 * n;
    }
    out
}

/// 檔名中的數字依數值排序（`BREP2` 在 `BREP10` 前）。
fn natural_key(s: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut number: Option<u64> = None;
    for c in s.chars() {
        match c.to_digit(10) {
            Some(d) => number = Some(number.unwrap_or(0).saturating_mul(10).saturating_add(d as u64)),
            None => {
                if let Some(n) = number.take() {
                    out.push((n, std::mem::take(&mut text)));
                }
                text.push(c.to_ascii_lowercase());
            }
        }
    }
    out.push((number.unwrap_or(0), text));
    out
}

/// 讀取 `.123dx` 位元組，回傳每個零件的 STEP（一個區塊含多個 body 時各自成為一個零件）。
pub fn read_123dx(bytes: &[u8], base_name: &str) -> Result<Vec<Dx123Part>, String> {
    let entries = read_zip(bytes)?;
    let mut breps: Vec<&ZipEntry> = entries
        .iter()
        .filter(|e| {
            let n = e.name.to_ascii_lowercase();
            n.split_once("breps.blobparts/").is_some_and(|(_, rest)| rest.len() > 4) && (n.ends_with(".smt") || n.ends_with(".sat"))
        })
        .collect();
    breps.sort_by_key(|e| natural_key(&e.name));
    if breps.is_empty() {
        return Err("這個 .123dx 裡沒有找到實體幾何（可能是只含網格或草圖的舊版檔案）".into());
    }

    let mut parts: Vec<Dx123Part> = Vec::new();
    let mut ordinals = Vec::new(); // 每個零件對應的全檔 body 序號
    let mut errors = Vec::new();
    let mut ord = 0usize;
    for (i, entry) in breps.iter().enumerate() {
        let short = entry.name.rsplit('/').next().unwrap_or(&entry.name);
        // ASM 是單位元組文字
        let text: String = entry.data.iter().map(|&b| b as char).collect();
        let model = match parse_asm(&text) {
            Ok(m) => m,
            Err(e) => {
                errors.push(format!("{short}：{e}"));
                continue;
            }
        };
        let scale = asm_unit_scale(&text);
        // 邊接點間隙（B 樣條逼近）常超過 1e-6 mm，容差太小 OCCT 會建不出面
        let uncertainty = (asm_res_abs(&text) * scale * 10.0).max(1e-6);
        let blob = if breps.len() > 1 { format!("{base_name}-{}", i + 1) } else { base_name.to_owned() };
        let bodies = model.body_count();
        let targets: Vec<(Option<usize>, String)> = if bodies <= 1 {
            vec![(None, blob)]
        } else {
            (0..bodies).map(|b| (Some(b), format!("{blob}-{}", b + 1))).collect()
        };
        for (body, name) in targets {
            let this = ord;
            match asm_to_step(&model, &name, scale, body, uncertainty) {
                Ok(c) => {
                    parts.push(Dx123Part { name, step: c.step, faces: c.faces, skipped: c.skipped, color: None });
                    ordinals.push(this);
                    ord += 1;
                }
                Err(e) => match body {
                    Some(b) => {
                        errors.push(format!("{short} 第 {} 個零件：{e}", b + 1));
                        ord += 1;
                    }
                    None => errors.push(format!("{short}：{e}")),
                },
            }
        }
    }
    let Some(first) = parts.first_mut() else {
        return Err(format!("無法轉換：{}", errors.join("；")));
    };
    first.skipped.extend(errors);

    // 外觀記錄數量與 body 數量一致時依序套用（面層級顏色尚未解析）
    let bulk = entries.iter().find(|e| {
        let n = e.name.to_ascii_lowercase();
        n.strip_suffix("/bulkstream.dat").is_some_and(|d| d.trim_end_matches(|c: char| c.is_ascii_digit()).ends_with("design"))
    });
    let colors = bulk.map(|e| bulk_colors(&e.data)).unwrap_or_default();
    if colors.len() == ord {
        for (part, &o) in parts.iter_mut().zip(&ordinals) {
            part.color = colors.get(o).cloned();
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: &[u8] = include_bytes!("testdata/box.123dx");

    #[test]
    fn reads_the_fixture_box() {
        let entries = read_zip(BOX).unwrap();
        let smt = entries.iter().find(|e| e.name.ends_with("BREP0.smt")).expect("BREP0.smt");
        let text: String = smt.data.iter().map(|&b| b as char).collect();
        let m = parse_asm(&text).unwrap();
        assert_eq!((m.body_count(), m.count("face"), m.count("vertex")), (1, 6, 8));
        assert_eq!(asm_unit_scale(&text), 10.0);
        assert_eq!(asm_unit_scale("1 2 3\n4\n"), 1.0);
        let parts = read_123dx(BOX, "box").unwrap();
        assert_eq!((parts.len(), parts[0].faces, parts[0].name.as_str()), (1, 6, "box"));
        assert!(parts[0].skipped.is_empty());
        assert!(parts[0].step.starts_with("ISO-10303-21;") && parts[0].step.contains("MANIFOLD_SOLID_BREP"));
    }

    #[test]
    fn rejects_bad_files() {
        assert_eq!(read_123dx(b"not a zip at all, just text......", "x").unwrap_err(), "不是有效的 .123dx（找不到 ZIP 目錄）");
        // 空的 ZIP
        let mut empty = vec![0x50, 0x4b, 0x05, 0x06];
        empty.resize(22, 0);
        assert!(read_123dx(&empty, "x").unwrap_err().contains("沒有找到實體幾何"));
        // 任意截斷都不可 panic
        for n in (22..BOX.len()).step_by(997) {
            let _ = read_123dx(&BOX[..n], "x");
            let _ = read_123dx(&BOX[BOX.len() - n..], "x");
        }
    }

    #[test]
    fn bulk_appearance_colors_and_natural_order() {
        let mut b = vec![9u8; 3];
        for (rgb, name) in [([1.0f32, 0.5, 0.0], "InvGen-063"), ([0.0, 0.0, 1.0], "Prism_1")] {
            for c in rgb.into_iter().chain([1.0]) {
                b.extend(c.to_le_bytes());
            }
            b.extend([1, 0, 0, 0, 0]);
            b.extend((name.len() as u32).to_le_bytes());
            b.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        }
        assert_eq!(bulk_colors(&b), ["#ff8000", "#0000ff"]);
        let mut names = vec!["a/BREP10.smt", "a/BREP2.smt", "a/BREP.smt"];
        names.sort_by_key(|n| natural_key(n));
        assert_eq!(names, ["a/BREP.smt", "a/BREP2.smt", "a/BREP10.smt"]);
    }
}
