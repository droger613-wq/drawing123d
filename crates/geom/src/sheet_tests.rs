use super::*;

#[test]
fn svg_paper_size_attributes() {
    let svg = SheetContent::new([297.0, 210.0]).to_svg();
    assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), "{svg}");
    assert!(svg.contains("width=\"297mm\""), "{svg}");
    assert!(svg.contains("height=\"210mm\""), "{svg}");
    assert!(svg.contains("viewBox=\"0 0 297 210\""), "{svg}");
    assert!(svg.trim_end().ends_with("</svg>"), "{svg}");
}

#[test]
fn line_coordinates_are_paper_mm_with_y_flipped() {
    // 已知線長 100mm：紙上 (10,20)→(110,20)，SVG y = 210-20 = 190，長度不變。
    let mut sheet = SheetContent::new([297.0, 210.0]);
    sheet.line("visible", vec![[10.0, 20.0], [110.0, 20.0]], false, false);
    let svg = sheet.to_svg();
    assert!(svg.contains("d=\"M10,190 L110,190\""), "{svg}");
    assert!(svg.contains("stroke=\"#000000\""), "{svg}");
    assert!(!svg.contains("stroke-dasharray"), "{svg}");
}

#[test]
fn layer_attribute_and_hidden_dash() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.line("hidden", vec![[0.0, 0.0], [50.0, 0.0]], false, true);
    sheet.line(
        "frame",
        vec![[5.0, 5.0], [95.0, 5.0], [95.0, 75.0], [5.0, 75.0]],
        true,
        false,
    );
    let svg = sheet.to_svg();
    assert!(svg.contains("data-layer=\"hidden\""), "{svg}");
    assert!(svg.contains("data-layer=\"frame\""), "{svg}");
    // hidden 灰虛線；closed 補 Z。
    assert!(svg.contains("stroke=\"#666666\""), "{svg}");
    assert!(svg.contains("stroke-dasharray=\"3,2\""), "{svg}");
    assert!(svg.contains("L5,5 Z\""), "{svg}");
}

#[test]
fn text_escaping_and_anchor() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.text(
        "title\"<&",
        [50.0, 10.0],
        5.0,
        "A<B> & \"C\" 'D'",
        TextAlign::Middle,
    );
    sheet.text("note", [95.0, 10.0], 3.5, "end", TextAlign::End);
    let svg = sheet.to_svg();
    assert!(
        svg.contains("data-layer=\"title&quot;&lt;&amp;\""),
        "{svg}"
    );
    assert!(
        svg.contains(">A&lt;B&gt; &amp; &quot;C&quot; &apos;D&apos;</text>"),
        "{svg}"
    );
    assert!(svg.contains("font-size=\"5\""), "{svg}");
    assert!(svg.contains("text-anchor=\"middle\""), "{svg}");
    assert!(svg.contains("font-size=\"3.5\""), "{svg}");
    assert!(svg.contains("text-anchor=\"end\""), "{svg}");
    // y 翻轉：紙上 y=10 → SVG y=70。
    assert!(svg.contains("x=\"50\" y=\"70\""), "{svg}");
}

#[test]
fn fill_evenodd_with_hole() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.fill(
        "section",
        vec![
            vec![[10.0, 10.0], [90.0, 10.0], [90.0, 70.0], [10.0, 70.0]],
            vec![[40.0, 30.0], [60.0, 30.0], [60.0, 50.0], [40.0, 50.0]],
        ],
    );
    let svg = sheet.to_svg();
    assert!(svg.contains("data-layer=\"section\""), "{svg}");
    assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
    // 兩 loop 各自 M…Z（外框 y 翻轉 10→70、70→10）。
    assert!(svg.contains("d=\"M10,70 L90,70 L90,10 L10,10 Z M40,50"), "{svg}");
    assert_eq!(svg.matches(" Z").count(), 2, "{svg}");
}

#[test]
fn dim_output() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.prims.push(SheetPrim {
        layer: "dim".into(),
        kind: SheetPrimKind::Dim {
            a: [10.0, 10.0],
            b: [60.0, 10.0],
            offset: 10.0,
            text: "50".into(),
        },
    });
    let svg = sheet.to_svg();
    assert!(svg.contains("<g data-layer=\"dim\">"), "{svg}");
    // 尺寸線在紙上 y=10+10=20 → SVG y=60，x 10→60。
    assert!(svg.contains("M10,60 L60,60"), "{svg}");
    // 延伸線：a 紙上 (10,10)→超出尺寸線 1.5 至 y=21.5 → SVG (10,70)→(10,58.5)。
    assert!(svg.contains("M10,70 L10,58.5"), "{svg}");
    assert!(svg.contains("M60,70 L60,58.5"), "{svg}");
    // 箭頭小線：尖端 a 端 (10,60) 往內張翼。
    assert!(svg.contains("M10,60 L13,59.1"), "{svg}");
    assert!(svg.contains("M60,60 L57,59.1"), "{svg}");
    // 置中文字在尺寸線中點 (35,60)。
    assert!(svg.contains("x=\"35\" y=\"60\""), "{svg}");
    assert!(svg.contains("text-anchor=\"middle\""), "{svg}");
    assert!(svg.contains(">50</text>"), "{svg}");
}

#[test]
fn dim_negative_offset_and_number_format() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.prims.push(SheetPrim {
        layer: "dim".into(),
        kind: SheetPrimKind::Dim {
            a: [10.0, 40.0],
            b: [60.0, 40.0],
            offset: -10.0,
            text: "50".into(),
        },
    });
    // -0 與尾零：座標 -0.0／10.5000 不得輸出 -0／科學記號。
    sheet.line(
        "visible",
        vec![[-0.0, 0.0], [10.5, 0.00001]],
        false,
        false,
    );
    let svg = sheet.to_svg();
    // offset 負值往另一側：尺寸線紙上 y=30 → SVG y=50。
    assert!(svg.contains("M10,50 L60,50"), "{svg}");
    assert!(svg.contains("d=\"M0,80 L10.5,80\""), "{svg}");
    assert!(!svg.contains("-0"), "{svg}");
}

fn sample_sheet() -> SheetContent {
    let mut sheet = SheetContent::new([420.0, 297.0]);
    sheet.line("frame", vec![[10.0, 10.0], [410.0, 10.0], [410.0, 287.0], [10.0, 287.0]], true, false);
    sheet.line("visible", vec![[15.0, 160.0], [135.0, 160.0]], false, false);
    sheet.line("hidden", vec![[15.0, 150.0], [135.0, 150.0]], false, true);
    sheet.fill(
        "section",
        vec![
            vec![[220.0, 160.0], [300.0, 160.0], [300.0, 220.0], [220.0, 220.0]],
            vec![[240.0, 180.0], [260.0, 180.0], [260.0, 200.0], [240.0, 200.0]],
        ],
    );
    sheet.text("title", [303.0, 19.5], 5.0, "一樓圖", TextAlign::Start);
    sheet.text("label", [15.0, 156.0], 3.5, "平面", TextAlign::Start);
    sheet.prims.push(SheetPrim {
        layer: "dim".into(),
        kind: SheetPrimKind::Dim { a: [15.0, 160.0], b: [135.0, 160.0], offset: 10.0, text: "6000".into() },
    });
    sheet
}

#[test]
fn dxf_units_layers_and_real_dimension() {
    let dxf = sample_sheet().to_dxf();
    // 單位 mm、R2013；座標即紙上 mm（120mm 線段量得 120，不縮放）。
    assert!(dxf.contains("$INSUNITS\n70\n4\n"), "{dxf}");
    assert!(dxf.contains("AC1027"));
    assert!(dxf.contains("LWPOLYLINE"));
    assert!(dxf.contains("\n15\n20\n160\n") && dxf.contains("\n135\n20\n160\n"), "紙上座標原樣");
    // 圖層表含全部 prim 圖層，隱藏線有 HIDDEN 線型。
    for layer in ["frame", "visible", "hidden", "section", "title", "label", "dim"] {
        assert!(dxf.contains(&format!("AcDbLayerTableRecord\n2\n{layer}\n")), "缺圖層 {layer}");
    }
    assert!(dxf.contains("6\nHIDDEN\n"));
    // 填色是 HATCH（兩 loop），文字是 TEXT 帶中文與字高。
    assert!(dxf.contains("HATCH") && dxf.contains("SOLID"));
    assert!(dxf.contains("TEXT") && dxf.contains("一樓圖") && dxf.contains("40\n5\n"));
    // 尺寸是真正的 DIMENSION：對齊型、定義點在尺寸線、原點 a/b、文字覆寫。
    assert!(dxf.contains("DIMENSION") && dxf.contains("AcDbAlignedDimension"));
    assert!(dxf.contains("70\n33\n"), "對齊尺寸型別");
    assert!(dxf.contains("13\n15\n23\n160\n"), "延伸線原點 a");
    assert!(dxf.contains("14\n135\n24\n160\n"), "延伸線原點 b");
    assert!(dxf.contains("1\n6000\n"), "尺寸文字覆寫");
    assert!(dxf.contains("*D1"), "尺寸匿名區塊");
    assert!(dxf.trim_end().ends_with("EOF"));
}

#[test]
fn dxf_layer_name_sanitized() {
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.line("a/b:c", vec![[0.0, 0.0], [10.0, 0.0]], false, false);
    sheet.line("a_b_c", vec![[0.0, 5.0], [10.0, 5.0]], false, false);
    let dxf = sheet.to_dxf();
    assert!(dxf.contains("AcDbLayerTableRecord\n2\na_b_c\n"));
    assert!(dxf.contains("AcDbLayerTableRecord\n2\na_b_c_2\n"), "撞名補號：{dxf}");
}

const FONT: &[u8] =
    include_bytes!("../../ui-kit/assets/fonts/SourceHanSansTC-Regular-subset.otf");

#[test]
fn pdf_paper_size_and_searchable_chinese() {
    let pdf = sample_sheet().to_pdf(FONT).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7"));
    assert!(pdf.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&pdf);
    // A3 橫式 420x297mm → 1190.551x841.89pt（1:1 列印）。
    assert!(text.contains("/MediaBox [0 0 1190.5512 841.8898]"), "{text}");
    assert!(text.contains("/Subtype /Type0") && text.contains("/ToUnicode"));
    // 內容串流解壓後：不可見文字層（3 Tr）＋字形輪廓填色（f*）。
    let start = pdf.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
    let end = pdf.windows(10).position(|w| w == b"\nendstream").unwrap();
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&pdf[start + 2..end - 4], 1 << 24)
        .unwrap();
    let stream = String::from_utf8_lossy(&raw);
    assert!(stream.contains("3 Tr"), "不可見文字層");
    assert!(stream.contains("f*"), "字形輪廓");
    // 120mm 線段：15mm=42.5197pt、135mm=382.6772pt，長度 340.1575pt=120mm。
    assert!(stream.contains("42.5197 453.5433 m\n382.6772 453.5433 l"), "{stream}");
}

#[test]
fn pdf_rejects_bad_font_and_substitutes_diameter() {
    assert!(sample_sheet().to_pdf(b"not a font").is_err());
    let mut sheet = SheetContent::new([100.0, 80.0]);
    sheet.text("title", [10.0, 10.0], 5.0, "⌀50", TextAlign::Start);
    let pdf = sheet.to_pdf(FONT).unwrap();
    // ToUnicode 把 ⌀ 換成 Ø（U+00D8），與可見輪廓一致。
    let text = String::from_utf8_lossy(&pdf);
    assert!(!text.contains("2300"));
}

/// 手動外部檢查用：寫出範例 DXF／PDF 到 /tmp，用 ezdxf／pdftotext 驗。
/// `cargo test -p geom dump_sample -- --ignored`
#[test]
#[ignore]
fn dump_sample_for_external_check() {
    std::fs::write("/tmp/drawing123d-sheet.dxf", sample_sheet().to_dxf()).unwrap();
    std::fs::write("/tmp/drawing123d-sheet.pdf", sample_sheet().to_pdf(FONT).unwrap()).unwrap();
}
