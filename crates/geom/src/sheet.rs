//! 圖紙內容（紙上 mm 座標、原點左下、y 向上）與 SVG／DXF／PDF 輸出。
//! 純 L0 資料：上層把視圖／圖框／標題欄排進 [`SheetContent`]，這裡只負責序列化，
//! 不知道視圖怎麼投影。三種輸出讀同一份 prims：SVG 在本檔，
//! DXF 在 `sheet_dxf.rs`、PDF 在 `sheet_pdf.rs`（皆手寫、不加相依）。

/// 一張圖紙：紙張尺寸（mm）＋依序繪製的圖元（後畫的蓋在先畫的上面）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetContent {
    pub paper: [f64; 2],
    pub prims: Vec<SheetPrim>,
}

/// 單一圖元，`layer` 是圖層名（SVG 以 `data-layer` 帶出，供後續 DXF／PDF 分層）。
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPrim {
    pub layer: String,
    pub kind: SheetPrimKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SheetPrimKind {
    /// 折線；`closed` 首尾相連，`hidden` 畫工程虛線。
    Line {
        points: Vec<[f64; 2]>,
        closed: bool,
        hidden: bool,
    },
    /// 填色區；多個 loop 以 even-odd 規則挖洞（外框＋內孔）。
    Fill { loops: Vec<Vec<[f64; 2]>> },
    /// 文字；`pos` 為基線位置，`height` 為字高（mm）。
    Text {
        pos: [f64; 2],
        height: f64,
        text: String,
        align: TextAlign,
    },
    /// 線性尺寸：量測 a→b，尺寸線沿線段法向偏移 `offset` mm（正負決定側邊），
    /// 文字置於尺寸線中點（呼叫端格式化好，如 "120"／"4.72in"）。
    Dim {
        a: [f64; 2],
        b: [f64; 2],
        offset: f64,
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Middle,
    End,
}

impl SheetContent {
    pub fn new(paper: [f64; 2]) -> Self {
        Self {
            paper,
            prims: Vec::new(),
        }
    }

    pub fn line(&mut self, layer: &str, points: Vec<[f64; 2]>, closed: bool, hidden: bool) {
        self.prims.push(SheetPrim {
            layer: layer.into(),
            kind: SheetPrimKind::Line {
                points,
                closed,
                hidden,
            },
        });
    }

    pub fn fill(&mut self, layer: &str, loops: Vec<Vec<[f64; 2]>>) {
        self.prims.push(SheetPrim {
            layer: layer.into(),
            kind: SheetPrimKind::Fill { loops },
        });
    }

    pub fn text(
        &mut self,
        layer: &str,
        pos: [f64; 2],
        height: f64,
        text: impl Into<String>,
        align: TextAlign,
    ) {
        self.prims.push(SheetPrim {
            layer: layer.into(),
            kind: SheetPrimKind::Text {
                pos,
                height,
                text: text.into(),
                align,
            },
        });
    }

    pub fn dim(&mut self, layer: &str, a: [f64; 2], b: [f64; 2], offset: f64, text: impl Into<String>) {
        self.prims.push(SheetPrim {
            layer: layer.into(),
            kind: SheetPrimKind::Dim { a, b, offset, text: text.into() },
        });
    }

    /// 序列化為 SVG：width/height 以 mm 宣告、viewBox 同紙張尺寸，
    /// 紙上 y 向上轉 SVG y 向下（`h - y`）。座標即紙上 mm，1:1 列印不縮放。
    pub fn to_svg(&self) -> String {
        let [w, h] = self.paper;
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}mm\" height=\"{}mm\" \
             viewBox=\"0 0 {} {}\">\n",
            fmt(w),
            fmt(h),
            fmt(w),
            fmt(h)
        );
        for prim in &self.prims {
            self.prim_svg(&mut out, prim);
        }
        out.push_str("</svg>\n");
        out
    }

    /// 序列化為 DXF（文字格式，單位 mm、座標即紙上 mm 1:1，
    /// 圖層對應 prim 的 `layer`，尺寸是真正的 DIMENSION 物件）。
    pub fn to_dxf(&self) -> String {
        dxf::to_dxf(self)
    }

    /// 序列化為 PDF（紙張尺寸換算 pt，1:1 列印不縮放）。
    /// 文字以字型輪廓繪製（任何檢視器都顯示得出中文），同時疊一層
    /// 不可見的 Unicode 文字供選取／搜尋／複製；`font` 是呼叫端
    /// 提供的字型位元組（內建思源黑體 TC），這裡不內嵌第二份。
    pub fn to_pdf(&self, font: &[u8]) -> Result<Vec<u8>, String> {
        pdf::to_pdf(self, font)
    }

    fn prim_svg(&self, out: &mut String, prim: &SheetPrim) {
        let h = self.paper[1];
        let layer = esc(&prim.layer);
        // 紙上座標 → SVG 座標（y 翻轉）。
        let p = |pt: [f64; 2]| format!("{},{}", fmt(pt[0]), fmt(h - pt[1]));
        match &prim.kind {
            SheetPrimKind::Line {
                points,
                closed,
                hidden,
            } => {
                if points.len() < 2 {
                    return;
                }
                let mut d = path_d(points, &p);
                if *closed {
                    d.push_str(" Z");
                }
                let (stroke, width, dash) = if *hidden {
                    ("#666666", "0.18", " stroke-dasharray=\"3,2\"")
                } else {
                    ("#000000", "0.25", "")
                };
                out.push_str(&format!(
                    "  <path data-layer=\"{layer}\" d=\"{d}\" fill=\"none\" \
                     stroke=\"{stroke}\" stroke-width=\"{width}\"{dash}/>\n"
                ));
            }
            SheetPrimKind::Fill { loops } => {
                let d = loops
                    .iter()
                    .filter(|lp| lp.len() >= 3)
                    .map(|lp| format!("{} Z", path_d(lp, &p)))
                    .collect::<Vec<_>>()
                    .join(" ");
                if d.is_empty() {
                    return;
                }
                out.push_str(&format!(
                    "  <path data-layer=\"{layer}\" d=\"{d}\" fill=\"#cccccc\" \
                     fill-rule=\"evenodd\" stroke=\"#000000\" stroke-width=\"0.25\"/>\n"
                ));
            }
            SheetPrimKind::Text {
                pos,
                height,
                text,
                align,
            } => {
                let anchor = match align {
                    TextAlign::Start => "start",
                    TextAlign::Middle => "middle",
                    TextAlign::End => "end",
                };
                out.push_str(&format!(
                    "  <text data-layer=\"{layer}\" x=\"{}\" y=\"{}\" font-size=\"{}\" \
                     text-anchor=\"{anchor}\" fill=\"#000000\" \
                     font-family=\"sans-serif\">{}</text>\n",
                    fmt(pos[0]),
                    fmt(h - pos[1]),
                    fmt(*height),
                    esc(text)
                ));
            }
            SheetPrimKind::Dim {
                a,
                b,
                offset,
                text,
            } => self.dim_svg(out, &layer, *a, *b, *offset, text),
        }
    }

    /// 尺寸標註：尺寸線＋兩端延伸線＋箭頭小線＋置中文字，包在一個帶圖層的 `<g>`。
    fn dim_svg(
        &self,
        out: &mut String,
        layer: &str,
        a: [f64; 2],
        b: [f64; 2],
        offset: f64,
        text: &str,
    ) {
        let h = self.paper[1];
        let geo = dim_geometry(a, b, offset);
        let d = geo
            .segs
            .iter()
            .map(|(s, e)| {
                format!(
                    "M{},{} L{},{}",
                    fmt(s[0]),
                    fmt(h - s[1]),
                    fmt(e[0]),
                    fmt(h - e[1])
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mid = geo.mid;
        // 文字置中壓在尺寸線上，白描邊（paint-order）遮住底下的線段保持可讀。
        out.push_str(&format!(
            "  <g data-layer=\"{layer}\">\n    \
             <path d=\"{d}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"0.18\"/>\n    \
             <text x=\"{}\" y=\"{}\" font-size=\"3\" text-anchor=\"middle\" \
             dominant-baseline=\"middle\" fill=\"#000000\" font-family=\"sans-serif\" \
             stroke=\"#ffffff\" stroke-width=\"0.8\" paint-order=\"stroke\">{}</text>\n  </g>\n",
            fmt(mid[0]),
            fmt(h - mid[1]),
            esc(text)
        ));
    }
}

/// 尺寸標註的紙上幾何（三種輸出共用）：尺寸線兩端、文字中點與全部線段
/// （尺寸線、兩條延伸線、箭頭四翼）。
pub(super) struct DimGeometry {
    pub a2: [f64; 2],
    pub mid: [f64; 2],
    pub segs: [([f64; 2], [f64; 2]); 7],
}

pub(super) fn dim_geometry(a: [f64; 2], b: [f64; 2], offset: f64) -> DimGeometry {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]);
    // 退化（a == b）時給定方向，避免 NaN 進輸出。
    let dir = if len > 1e-9 { [d[0] / len, d[1] / len] } else { [1.0, 0.0] };
    let n = [-dir[1], dir[0]]; // 法向：offset 正值往線段左側偏
    let at = |pt: [f64; 2], along: f64, side: f64| {
        [pt[0] + dir[0] * along + n[0] * side, pt[1] + dir[1] * along + n[1] * side]
    };
    let (a2, b2) = (at(a, 0.0, offset), at(b, 0.0, offset));
    let over = if offset < 0.0 { -1.5 } else { 1.5 }; // 延伸線超出尺寸線一點
    let arrow = (len * 0.25).min(3.0); // 短尺寸箭頭跟著縮，不互相重疊太多
    let wing = arrow * 0.3;
    // 箭頭：尖端在 a2／b2，兩翼往尺寸線內側張開。
    let segs = [
        (a2, b2),                       // 尺寸線
        (a, at(a, 0.0, offset + over)), // 延伸線 a
        (b, at(b, 0.0, offset + over)), // 延伸線 b
        (a2, at(a2, arrow, wing)),
        (a2, at(a2, arrow, -wing)),
        (b2, at(b2, -arrow, wing)),
        (b2, at(b2, -arrow, -wing)),
    ];
    DimGeometry { a2, mid: [(a2[0] + b2[0]) / 2.0, (a2[1] + b2[1]) / 2.0], segs }
}

/// 折線 path 指令；封閉的 Z 由呼叫端補（Fill 每個 loop 各補一個）。
fn path_d(points: &[[f64; 2]], p: &dyn Fn([f64; 2]) -> String) -> String {
    points
        .iter()
        .enumerate()
        .map(|(i, pt)| format!("{}{}", if i == 0 { "M" } else { "L" }, p(*pt)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 數字格式化：4 位小數去尾零，不輸出 `-0`、不用科學記號；非有限值退回 0。
pub(super) fn fmt(n: f64) -> String {
    if !n.is_finite() {
        return "0".into();
    }
    let s = format!("{n:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.into()
    }
}

/// XML 跳脫（文字內容與屬性值共用；引號一併跳脫，屬性裡才安全）。
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[path = "sheet_dxf.rs"]
mod dxf;
#[path = "sheet_pdf.rs"]
mod pdf;

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
