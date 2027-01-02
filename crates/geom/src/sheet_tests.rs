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
    assert!(!svg.contains('e') || !svg.contains("e-"), "{svg}");
}
