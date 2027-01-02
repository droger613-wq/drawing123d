//! 圖紙 PDF 輸出：手寫最小 PDF 1.7，不加相依。
//!
//! 評估結論（第 5 批 b PR B）：`pdf-writer`＋`subsetter` 能嵌入子集
//! CID 字型，但要加兩個相依；手寫一樣達成「中文可選取、可搜尋」——
//! 文字可見部分用既有 `ttf-parser` 把呼叫端提供的內建字型字形畫成
//! 向量輪廓（任何檢視器都顯示得出、不靠檢視器字型包），再疊一層
//! 不可見（render mode 3）的 Type0 文字，附 ToUnicode 對照表，
//! 選取／搜尋／複製拿到的是原始 Unicode。內容串流用既有
//! `miniz_oxide` 壓縮。WASM 純 Rust 無礙，字型 OFL 授權允許嵌入
//! 輪廓，PDF 大小只多標題／標籤／尺寸文字的輪廓（壓縮後數 KB 級）。

use super::{dim_geometry, fmt, SheetContent, SheetPrimKind, TextAlign};
use std::collections::HashMap;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// mm → PDF pt（1 inch = 25.4 mm = 72 pt）。
const PT_PER_MM: f64 = 72.0 / 25.4;
/// 尺寸文字字高（mm），與 SVG 一致。
const DIM_TEXT_MM: f64 = 3.0;

/// 一段要畫的文字：基線位置、字高、對齊與內容（⌀ 已換 Ø）。
struct TextRun {
    pos: [f64; 2],
    height: f64,
    align: TextAlign,
    text: String,
    /// 尺寸文字垂直置中於尺寸線（基線下移約 0.35 字高）。
    middle_y: bool,
}

/// 字型沒有 `⌀`（U+2300），直徑符號用 `Ø` 代替（交接文件定案）；
/// 可見輪廓與不可見文字層一起換，搜尋到的與看到的一致。
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '⌀' { 'Ø' } else { c })
        .collect()
}

pub(super) fn to_pdf(content: &SheetContent, font: &[u8]) -> Result<Vec<u8>, String> {
    let face = Face::parse(font, 0).map_err(|_| "圖紙 PDF 用的字型無法解析".to_owned())?;
    let upem = f64::from(face.units_per_em()).max(1.0);

    // 收集全部文字段與用到的字元（不可見文字層的 CID 編號照出現順序）。
    let mut runs: Vec<TextRun> = Vec::new();
    let mut cids: HashMap<char, u16> = HashMap::new();
    let mut cid_chars: Vec<char> = Vec::new();
    for prim in &content.prims {
        let run = match &prim.kind {
            SheetPrimKind::Text { pos, height, text, align } => Some(TextRun {
                pos: *pos,
                height: *height,
                align: *align,
                text: normalize(text),
                middle_y: false,
            }),
            SheetPrimKind::Dim { a, b, offset, text } => Some(TextRun {
                pos: dim_geometry(*a, *b, *offset).mid,
                height: DIM_TEXT_MM,
                align: TextAlign::Middle,
                text: normalize(text),
                middle_y: true,
            }),
            _ => None,
        };
        if let Some(run) = run {
            if run.text.trim().is_empty() || !run.height.is_finite() || run.height <= 0.0 {
                continue;
            }
            for c in run.text.chars() {
                if !cids.contains_key(&c) && cid_chars.len() < u16::MAX as usize - 1 {
                    cid_chars.push(c);
                    cids.insert(c, cid_chars.len() as u16);
                }
            }
            runs.push(run);
        }
    }

    let stream = content_stream(content, &face, upem, &runs, &cids);
    Ok(assemble(content.paper, &stream, &face, upem, &cid_chars))
}

/// 內容串流：線／填色依 prim 順序畫，文字輪廓與不可見文字層最後
/// （壓在線上面，與 SVG 尺寸文字白描邊同目的；PDF 用白色描邊輪廓）。
fn content_stream(
    content: &SheetContent,
    face: &Face,
    upem: f64,
    runs: &[TextRun],
    cids: &HashMap<char, u16>,
) -> Vec<u8> {
    let pt = |v: f64| fmt(v * PT_PER_MM);
    let mut s = String::new();
    // 線寬與虛線比照 SVG（mm 換 pt）；線端／接合圓角避免尖角爆出。
    s.push_str("1 J 1 j\n");
    for prim in &content.prims {
        match &prim.kind {
            SheetPrimKind::Line { points, closed, hidden } => {
                if points.len() < 2 {
                    continue;
                }
                if *hidden {
                    s.push_str(&format!(
                        "0.4 g {} w [{} {}] 0 d\n",
                        pt(0.18),
                        pt(3.0),
                        pt(2.0)
                    ));
                } else {
                    s.push_str(&format!("0 g {} w [] 0 d\n", pt(0.25)));
                }
                path(&mut s, points, *closed, &pt);
                s.push_str("S\n");
            }
            SheetPrimKind::Fill { loops } => {
                let loops: Vec<&Vec<[f64; 2]>> =
                    loops.iter().filter(|lp| lp.len() >= 3).collect();
                if loops.is_empty() {
                    continue;
                }
                s.push_str(&format!("0.8 g 0 G {} w [] 0 d\n", pt(0.25)));
                for lp in loops {
                    path(&mut s, lp, true, &pt);
                }
                s.push_str("B*\n"); // even-odd 填色＋描邊，內 loop 是洞
            }
            SheetPrimKind::Dim { a, b, offset, .. } => {
                let geo = dim_geometry(*a, *b, *offset);
                s.push_str(&format!("0 g {} w [] 0 d\n", pt(0.18)));
                for (p, q) in geo.segs {
                    s.push_str(&format!(
                        "{} {} m {} {} l\n",
                        pt(p[0]),
                        pt(p[1]),
                        pt(q[0]),
                        pt(q[1])
                    ));
                }
                s.push_str("S\n");
            }
            SheetPrimKind::Text { .. } => {}
        }
    }

    // 文字：先不可見文字層（選取／搜尋），再可見輪廓。
    for run in runs {
        invisible_text(&mut s, face, upem, run, cids, &pt);
    }
    for run in runs {
        glyph_outlines(&mut s, face, upem, run);
    }
    s.into_bytes()
}

fn path(s: &mut String, points: &[[f64; 2]], closed: bool, pt: &dyn Fn(f64) -> String) {
    for (i, p) in points.iter().enumerate() {
        s.push_str(&format!(
            "{} {} {}\n",
            pt(p[0]),
            pt(p[1]),
            if i == 0 { "m" } else { "l" }
        ));
    }
    if closed {
        s.push_str("h\n");
    }
}

/// 字元前進寬（字型單位）；缺字用 .notdef（gid 0）的寬度，仍無則半 em。
fn advance(face: &Face, upem: f64, c: char) -> f64 {
    let gid = face.glyph_index(c).unwrap_or(GlyphId(0));
    face.glyph_hor_advance(gid).map_or(upem * 0.5, f64::from)
}

/// 一段文字的總寬（mm）與起始 x（依對齊）。
fn run_start(face: &Face, upem: f64, run: &TextRun) -> f64 {
    let width_mm: f64 =
        run.text.chars().map(|c| advance(face, upem, c)).sum::<f64>() / upem * run.height;
    match run.align {
        TextAlign::Start => run.pos[0],
        TextAlign::Middle => run.pos[0] - width_mm / 2.0,
        TextAlign::End => run.pos[0] - width_mm,
    }
}

fn baseline(run: &TextRun) -> f64 {
    if run.middle_y { run.pos[1] - run.height * 0.35 } else { run.pos[1] }
}

/// 不可見文字層：Type0 字型 F1、render mode 3，CID 串以 hex 寫入。
fn invisible_text(
    s: &mut String,
    face: &Face,
    upem: f64,
    run: &TextRun,
    cids: &HashMap<char, u16>,
    pt: &dyn Fn(f64) -> String,
) {
    let hex: String = run
        .text
        .chars()
        .filter_map(|c| cids.get(&c))
        .map(|cid| format!("{cid:04X}"))
        .collect();
    if hex.is_empty() {
        return;
    }
    s.push_str(&format!(
        "BT /F1 {} Tf 3 Tr 1 0 0 1 {} {} Tm <{hex}> Tj ET\n",
        pt(run.height),
        pt(run_start(face, upem, run)),
        pt(baseline(run))
    ));
}

/// 可見文字：逐字把字形外框畫成填色路徑（二次貝茲換三次）。
/// 白色描邊先畫一遍遮住底下的線（尺寸文字壓尺寸線時可讀）。
fn glyph_outlines(s: &mut String, face: &Face, upem: f64, run: &TextRun) {
    let scale = run.height * PT_PER_MM / upem; // 字型單位 → pt
    let mut pen_mm = run_start(face, upem, run);
    let base_pt = baseline(run) * PT_PER_MM;
    let mut paths = String::new();
    for c in run.text.chars() {
        let gid = face.glyph_index(c).unwrap_or(GlyphId(0));
        let mut builder = PathBuilder {
            out: String::new(),
            scale,
            origin: [pen_mm * PT_PER_MM, base_pt],
            cur: [0.0, 0.0],
            start: [0.0, 0.0],
        };
        // 空白字元沒有外框，只前進。
        let _ = face.outline_glyph(gid, &mut builder);
        paths.push_str(&builder.out);
        pen_mm += advance(face, upem, c) / upem * run.height;
    }
    if paths.is_empty() {
        return;
    }
    // 白描邊（線寬約 0.8mm）＋黑填色，對應 SVG 的 paint-order stroke。
    s.push_str(&format!("1 G {} w 1 J 1 j\n{paths}S\n", fmt(0.8 * PT_PER_MM)));
    s.push_str(&format!("0 g\n{paths}f*\n"));
}

/// ttf-parser 外框 → PDF 路徑指令（座標直接是 pt）。
struct PathBuilder {
    out: String,
    scale: f64,
    origin: [f64; 2],
    cur: [f64; 2],
    start: [f64; 2],
}

impl PathBuilder {
    fn map(&self, x: f32, y: f32) -> [f64; 2] {
        [
            self.origin[0] + f64::from(x) * self.scale,
            self.origin[1] + f64::from(y) * self.scale,
        ]
    }

    fn push(&mut self, pts: &[[f64; 2]], op: &str) {
        for p in pts {
            self.out.push_str(&format!("{} {} ", fmt(p[0]), fmt(p[1])));
        }
        self.out.push_str(op);
        self.out.push('\n');
    }
}

impl OutlineBuilder for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.cur = self.map(x, y);
        self.start = self.cur;
        self.push(&[self.cur], "m");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.cur = self.map(x, y);
        self.push(&[self.cur], "l");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        // 二次 → 三次：控制點各往端點拉 2/3。
        let c = self.map(x1, y1);
        let end = self.map(x, y);
        let k = 2.0 / 3.0;
        let c1 = [
            self.cur[0] + (c[0] - self.cur[0]) * k,
            self.cur[1] + (c[1] - self.cur[1]) * k,
        ];
        let c2 = [end[0] + (c[0] - end[0]) * k, end[1] + (c[1] - end[1]) * k];
        self.push(&[c1, c2, end], "c");
        self.cur = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, end) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.push(&[c1, c2, end], "c");
        self.cur = end;
    }

    fn close(&mut self) {
        self.out.push_str("h\n");
        self.cur = self.start;
    }
}

/// ToUnicode CMap：CID → 原始 Unicode（bfchar 每段至多 100 筆）。
fn to_unicode(cid_chars: &[char]) -> Vec<u8> {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    for (base, chunk) in cid_chars.chunks(100).enumerate() {
        s.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (i, c) in chunk.iter().enumerate() {
            let cid = base * 100 + i + 1;
            let mut utf16 = [0u16; 2];
            let units: String =
                c.encode_utf16(&mut utf16).iter().map(|u| format!("{u:04X}")).collect();
            s.push_str(&format!("<{cid:04X}> <{units}>\n"));
        }
        s.push_str("endbfchar\n");
    }
    s.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    s.into_bytes()
}

/// 組裝 PDF 物件與 xref。物件：1 Catalog、2 Pages、3 Page、4 內容、
/// 5 Type0 字型、6 CID 字型、7 ToUnicode、8 Info。
fn assemble(
    paper: [f64; 2],
    stream: &[u8],
    face: &Face,
    upem: f64,
    cid_chars: &[char],
) -> Vec<u8> {
    let compressed = zlib(stream);
    let cmap = zlib(&to_unicode(cid_chars));
    let widths: String = cid_chars
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let w = (advance(face, upem, *c) / upem * 1000.0).round() as i64;
            format!("{} [{}]", i + 1, w)
        })
        .collect::<Vec<_>>()
        .join(" ");
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
             /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            fmt(paper[0] * PT_PER_MM),
            fmt(paper[1] * PT_PER_MM)
        )
        .into_bytes(),
        stream_object(&compressed),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /Drawing123D-Sheet \
          /Encoding /Identity-H /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Drawing123D-Sheet \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor << /Type /FontDescriptor /FontName /Drawing123D-Sheet \
             /Flags 4 /FontBBox [0 -200 1000 900] /Ascent 880 /Descent -120 \
             /CapHeight 700 /StemV 80 >> /DW 1000 /W [{widths}] >>"
        )
        .into_bytes(),
        stream_object(&cmap),
        b"<< /Producer (Drawing123D) >>".to_vec(),
    ];

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 8 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// zlib 包裝（PDF FlateDecode 要 RFC 1950）：miniz 只給 raw deflate，
/// 補 2 byte header 與 Adler-32 尾巴。
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 8));
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

/// 已壓縮（zlib）的串流物件。
fn stream_object(data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", data.len())
        .into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}
