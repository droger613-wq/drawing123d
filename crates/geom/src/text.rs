//! TrueType／OpenType 字型 → 文字 2D 封閉輪廓（對齊 V16 `ttf.ts`；字型位元組由呼叫端讀入）。

use crate::Vec2;
use ttf_parser::{Face, OutlineBuilder};

/// Windows 已知字型清單（檔名、繁中顯示名稱）：系統字型全掃
/// 之後排在最前面並用此名稱，不再是掃描白名單（見 app platform）。
pub const FONT_LIST: [(&str, &str); 7] = [
    ("msjh.ttc", "微軟正黑體"),
    ("msjhbd.ttc", "微軟正黑體 粗體"),
    ("kaiu.ttf", "標楷體"),
    ("arial.ttf", "Arial"),
    ("arialbd.ttf", "Arial Bold"),
    ("times.ttf", "Times New Roman"),
    ("consola.ttf", "Consolas"),
];

const QUAD_STEPS: u32 = 6;
const CUBIC_STEPS: u32 = 8;

/// 將字形外框的線段與貝茲曲線攤平成折線（座標已換算為 mm）。
struct Flattener {
    scale: f64,
    origin: Vec2,
    cur: Vec<Vec2>,
    out: Vec<Vec<Vec2>>,
}

impl Flattener {
    fn map(&self, x: f32, y: f32) -> Vec2 {
        [self.origin[0] + x as f64 * self.scale, self.origin[1] + y as f64 * self.scale]
    }

    fn push(&mut self, p: Vec2) {
        if self.cur.last().is_none_or(|&q| !same_point(p, q)) {
            self.cur.push(p);
        }
    }

    fn flush(&mut self) {
        let mut c = std::mem::take(&mut self.cur);
        if c.len() > 2 && same_point(c[0], c[c.len() - 1]) {
            c.pop();
        }
        if c.len() >= 3 {
            self.out.push(c);
        }
    }
}

fn same_point(a: Vec2, b: Vec2) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-4
}

impl OutlineBuilder for Flattener {
    fn move_to(&mut self, x: f32, y: f32) {
        self.flush();
        let p = self.map(x, y);
        self.push(p);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        self.push(p);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let Some(&p0) = self.cur.last() else { return };
        let (p1, p2) = (self.map(x1, y1), self.map(x, y));
        for s in 1..=QUAD_STEPS {
            let t = s as f64 / QUAD_STEPS as f64;
            let u = 1.0 - t;
            let at = |k: usize| u * u * p0[k] + 2.0 * u * t * p1[k] + t * t * p2[k];
            self.push([at(0), at(1)]);
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let Some(&p0) = self.cur.last() else { return };
        let (p1, p2, p3) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        for s in 1..=CUBIC_STEPS {
            let t = s as f64 / CUBIC_STEPS as f64;
            let u = 1.0 - t;
            let at = |k: usize| u * u * u * p0[k] + 3.0 * u * u * t * p1[k] + 3.0 * u * t * t * p2[k] + t * t * t * p3[k];
            self.push([at(0), at(1)]);
        }
    }

    fn close(&mut self) {
        self.flush();
    }
}

/// 字型位元組是否能被解析（TrueType／OpenType／TTC 第一面）。
/// 使用者上傳字型時先驗證，避免把壞檔放進字型清單。
pub fn font_parseable(bytes: &[u8]) -> bool {
    Face::parse(bytes, 0).is_ok()
}

/// 將字串轉為以 (0, 0) 為中心的 2D 封閉輪廓（mm）。
/// `fonts` 依優先序排列：每個字元取第一個含有該字的字型（例如英文字型缺中文時改用後備字型）。
/// `height_mm` 對應字型的上緣高度（ascender）。
pub fn text_contours(fonts: &[&[u8]], text: &str, height_mm: f64, angle_deg: f64) -> Result<Vec<Vec<Vec2>>, String> {
    if !height_mm.is_finite() || height_mm <= 0.0 {
        return Err("文字高度必須大於 0".into());
    }
    let faces: Vec<Face> = fonts.iter().filter_map(|b| Face::parse(b, 0).ok()).collect();
    if faces.is_empty() {
        return Err("無法解析字型檔".into());
    }
    let mut out: Vec<Vec<Vec2>> = Vec::new();
    let mut pen: Vec2 = [0.0, 0.0];
    for ch in text.chars() {
        if ch == '\n' {
            pen = [0.0, pen[1] - height_mm * 1.35];
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let Some((face, gid)) = faces.iter().find_map(|f| f.glyph_index(ch).map(|g| (f, g))) else {
            return Err(format!("目前的字型沒有「{ch}」這個字，請改選其他字型"));
        };
        let scale = height_mm / f64::from(face.ascender().max(1));
        let mut fl = Flattener { scale, origin: pen, cur: Vec::new(), out: Vec::new() };
        // 空白字元沒有外框，只需前進
        let _ = face.outline_glyph(gid, &mut fl);
        fl.flush();
        out.append(&mut fl.out);
        pen[0] += f64::from(face.glyph_hor_advance(gid).unwrap_or(0)) * scale;
    }
    if out.is_empty() {
        return Err("文字沒有可擠出的封閉輪廓".into());
    }
    center_and_rotate(&mut out, angle_deg);
    Ok(out)
}

fn center_and_rotate(contours: &mut [Vec<Vec2>], angle_deg: f64) {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in contours.iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let (sn, cs) = angle_deg.to_radians().sin_cos();
    for p in contours.iter_mut().flatten() {
        let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
        *p = [x * cs - y * sn, x * sn + y * cs];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::classify_contours;

    #[test]
    fn rejects_bad_input() {
        assert!(text_contours(&[b"not a font"], "A", 10.0, 0.0).is_err());
        assert!(text_contours(&[], "A", 0.0, 0.0).is_err());
        assert!(!font_parseable(b"not a font"));
        assert!(!font_parseable(&[]));
    }

    #[test]
    fn builtin_font_is_parseable() {
        let builtin: &[u8] = include_bytes!("../../ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf");
        assert!(font_parseable(builtin));
    }

    #[test]
    fn system_font_glyphs_have_holes_and_are_centered() {
        // 僅在有 Windows 系統字型的機器上檢查實際字形
        let Ok(arial) = std::fs::read(r"C:\Windows\Fonts\arial.ttf") else { return };
        let Ok(msjh) = std::fs::read(r"C:\Windows\Fonts\msjh.ttc") else { return };
        let o = text_contours(&[&arial], "O", 20.0, 0.0).unwrap();
        let groups = classify_contours(&o);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].holes.len(), 1);
        let max_x = o.iter().flatten().map(|p| p[0]).fold(f64::MIN, f64::max);
        let min_x = o.iter().flatten().map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!((max_x + min_x).abs() < 1e-6);
        // Arial 沒有中文：單獨使用要報錯，加上後備字型則可產生
        assert!(text_contours(&[&arial], "天", 20.0, 0.0).is_err());
        assert!(!text_contours(&[&arial, &msjh], "A 天", 20.0, 0.0).unwrap().is_empty());
    }

    /// 內建字型（與 Windows 無關，每台機器都有）：O 要有外框與內孔，中文要能產生輪廓。
    #[test]
    fn builtin_subset_font_glyphs_have_holes_and_cjk_outlines() {
        let builtin: &[u8] = include_bytes!("../../ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf");
        let o = text_contours(&[builtin], "O", 20.0, 0.0).unwrap();
        let groups = classify_contours(&o);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].holes.len(), 1);
        assert!(!text_contours(&[builtin], "測試文字", 20.0, 0.0).unwrap().is_empty());
        // 文字擠出測試用的字串：英數與符號也要有字形，否則內建字型無法代替微軟正黑體
        assert!(!text_contours(&[builtin], "Drawing123D", 20.0, 0.0).unwrap().is_empty());
        assert!(!text_contours(&[builtin], "ABOQ&8@%", 20.0, 0.0).unwrap().is_empty());
    }
}
