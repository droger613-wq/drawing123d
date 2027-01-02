//! 圖紙 DXF 輸出：手寫 ASCII DXF（R2013／AC1027，UTF-8）。
//! 座標即紙上 mm（`$INSUNITS=4`），在 CAD 裡量到的是紙上尺寸 1:1；
//! 圖層對應 prim 的 `layer`，尺寸是真正的 DIMENSION 物件（附匿名
//! 區塊幾何，不重算尺寸的檢視器也看得到），填色是 HATCH。

use super::{dim_geometry, fmt, SheetContent, SheetPrimKind, TextAlign};
use std::collections::HashMap;

/// DXF 寫入器：群組碼／值成對輸出，handle 依序配號（十六進位）。
struct Dxf {
    out: String,
    next_handle: u64,
}

impl Dxf {
    fn new() -> Self {
        Self { out: String::new(), next_handle: 0x100 }
    }

    fn handle(&mut self) -> String {
        let h = format!("{:X}", self.next_handle);
        self.next_handle += 1;
        h
    }

    fn pair(&mut self, code: i32, value: &str) {
        self.out.push_str(&format!("{code}\n{value}\n"));
    }

    fn num(&mut self, code: i32, value: f64) {
        self.pair(code, &fmt(value));
    }

    fn int(&mut self, code: i32, value: i64) {
        self.pair(code, &value.to_string());
    }

    fn point(&mut self, code: i32, pt: [f64; 2]) {
        self.num(code, pt[0]);
        self.num(code + 10, pt[1]);
        self.num(code + 20, 0.0);
    }

    /// 物件共同表頭：型別、handle、擁有者、AcDbEntity、圖層。
    fn entity(&mut self, kind: &str, owner: &str, layer: &str) {
        self.pair(0, kind);
        let h = self.handle();
        self.pair(5, &h);
        self.pair(330, owner);
        self.pair(100, "AcDbEntity");
        self.pair(8, layer);
    }
}

/// 圖層名清理：DXF 圖層名不能含 `<>/\":;?*|,='` 與控制字元，
/// 換成 `_`；同名撞號補 `_2`、`_3`…。回傳原名→DXF 名對照與順序清單。
fn layer_names(content: &SheetContent) -> (HashMap<String, String>, Vec<String>) {
    let mut map: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for prim in &content.prims {
        if map.contains_key(&prim.layer) {
            continue;
        }
        let mut name: String = prim
            .layer
            .chars()
            .map(|c| {
                if c.is_control() || "<>/\\\":;?*|,='".contains(c) { '_' } else { c }
            })
            .collect();
        if name.trim().is_empty() {
            name = "layer".into();
        }
        let base = name.clone();
        let mut n = 2;
        while order.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        order.push(name.clone());
        map.insert(prim.layer.clone(), name);
    }
    (map, order)
}

/// 一個尺寸的匿名區塊（`*D1`、`*D2`…）：區塊名與要畫進區塊的 prim 索引。
struct DimBlock {
    name: String,
    prim: usize,
}

pub(super) fn to_dxf(content: &SheetContent) -> String {
    let (layers, layer_order) = layer_names(content);
    let dims: Vec<DimBlock> = content
        .prims
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p.kind, SheetPrimKind::Dim { .. }))
        .enumerate()
        .map(|(i, (prim, _))| DimBlock { name: format!("*D{}", i + 1), prim })
        .collect();

    let mut dxf = Dxf::new();
    // 先寫 TABLES／BLOCKS／ENTITIES，HEADER 的 $HANDSEED 要等 handle 配完，
    // 所以 HEADER 最後組、排在最前面。
    let tables = tables(&mut dxf, &layer_order, &dims);
    let blocks = blocks(&mut dxf, content, &layers, &dims, &tables);
    let entities = entities(&mut dxf, content, &layers, &dims, &tables.model_space);

    let mut out = String::new();
    out.push_str("0\nSECTION\n2\nHEADER\n");
    out.push_str("9\n$ACADVER\n1\nAC1027\n");
    out.push_str("9\n$DWGCODEPAGE\n1\nANSI_1252\n");
    out.push_str("9\n$INSUNITS\n70\n4\n");
    out.push_str("9\n$MEASUREMENT\n70\n1\n");
    out.push_str(&format!(
        "9\n$EXTMIN\n10\n0\n20\n0\n30\n0\n9\n$EXTMAX\n10\n{}\n20\n{}\n30\n0\n",
        fmt(content.paper[0]),
        fmt(content.paper[1])
    ));
    out.push_str(&format!("9\n$HANDSEED\n5\n{:X}\n", dxf.next_handle));
    out.push_str("0\nENDSEC\n");
    out.push_str(&tables.text);
    out.push_str(&blocks);
    out.push_str(&entities);
    out.push_str("0\nEOF\n");
    out
}

/// TABLES 段落產物：文字＋後面段落要引用的 handle。
struct Tables {
    text: String,
    model_space: String,
    /// 區塊名→BLOCK_RECORD handle（BLOCKS 段落的擁有者）。
    block_records: HashMap<String, String>,
}

fn table_head(dxf: &mut Dxf, name: &str, count: usize) -> String {
    dxf.pair(0, "TABLE");
    dxf.pair(2, name);
    let h = dxf.handle();
    dxf.pair(5, &h);
    dxf.pair(330, "0");
    dxf.pair(100, "AcDbSymbolTable");
    dxf.int(70, count as i64);
    h
}

fn record_head(dxf: &mut Dxf, kind: &str, table: &str, subclass: &str, name: &str) -> String {
    dxf.pair(0, kind);
    let h = dxf.handle();
    dxf.pair(5, &h);
    dxf.pair(330, table);
    dxf.pair(100, "AcDbSymbolTableRecord");
    dxf.pair(100, subclass);
    dxf.pair(2, name);
    h
}

fn tables(dxf: &mut Dxf, layer_order: &[String], dims: &[DimBlock]) -> Tables {
    let start = dxf.out.len();
    dxf.pair(0, "SECTION");
    dxf.pair(2, "TABLES");

    // 線型：Continuous 與隱藏線用的 HIDDEN（虛線 3mm／空 2mm，紙上尺寸）。
    let t = table_head(dxf, "LTYPE", 2);
    record_head(dxf, "LTYPE", &t, "AcDbLinetypeTableRecord", "Continuous");
    dxf.pair(3, "Solid line");
    dxf.int(70, 0);
    dxf.int(72, 65);
    dxf.int(73, 0);
    dxf.num(40, 0.0);
    record_head(dxf, "LTYPE", &t, "AcDbLinetypeTableRecord", "HIDDEN");
    dxf.pair(3, "Hidden __ __ __");
    dxf.int(70, 0);
    dxf.int(72, 65);
    dxf.int(73, 2);
    dxf.num(40, 5.0);
    dxf.num(49, 3.0);
    dxf.int(74, 0);
    dxf.num(49, -2.0);
    dxf.int(74, 0);
    dxf.pair(0, "ENDTAB");

    // 圖層：prim 用到的每個圖層一列；hidden 圖層灰色＋虛線，其餘黑色實線。
    let t = table_head(dxf, "LAYER", layer_order.len());
    for name in layer_order {
        record_head(dxf, "LAYER", &t, "AcDbLayerTableRecord", name);
        dxf.int(70, 0);
        if name == "hidden" {
            dxf.int(62, 8);
            dxf.pair(6, "HIDDEN");
        } else {
            dxf.int(62, 7);
            dxf.pair(6, "Continuous");
        }
    }
    dxf.pair(0, "ENDTAB");

    // 文字型式：中文要 TrueType 字型，指定新細明體（Windows 內建繁中）。
    let t = table_head(dxf, "STYLE", 1);
    let style = record_head(dxf, "STYLE", &t, "AcDbTextStyleTableRecord", "Standard");
    dxf.int(70, 0);
    dxf.num(40, 0.0);
    dxf.num(41, 1.0);
    dxf.num(50, 0.0);
    dxf.int(71, 0);
    dxf.num(42, 2.5);
    dxf.pair(3, "mingliu.ttc");
    dxf.pair(4, "");
    dxf.pair(0, "ENDTAB");

    // 尺寸型式：箭頭 2.5mm、字高 3mm（與 SVG 尺寸文字一致），其餘用常見值。
    let t = table_head(dxf, "DIMSTYLE", 1);
    dxf.pair(0, "DIMSTYLE");
    let h = dxf.handle();
    dxf.pair(5, &h);
    dxf.pair(330, &t);
    dxf.pair(100, "AcDbSymbolTableRecord");
    dxf.pair(100, "AcDbDimStyleTableRecord");
    dxf.pair(2, "Standard");
    dxf.int(70, 0);
    for (code, value) in [
        (40, 1.0),   // DIMSCALE
        (41, 2.5),   // DIMASZ 箭頭
        (42, 0.625), // DIMEXO 延伸線起點偏移
        (43, 3.75),  // DIMDLI
        (44, 1.25),  // DIMEXE 延伸線超出
        (140, 3.0),  // DIMTXT 字高
        (141, 2.5),  // DIMCEN
        (144, 1.0),  // DIMLFAC
        (147, 0.625), // DIMGAP
    ] {
        dxf.num(code, value);
    }
    for (code, value) in [
        (71, 0), (72, 0), (73, 1), (74, 1), (75, 0), (76, 0), (77, 1), (78, 0),
        (170, 0), (171, 2), (172, 1), (173, 0), (174, 0), (175, 0), (176, 0),
        (177, 0), (178, 0), (179, 0), (271, 2), (272, 2), (273, 2), (274, 2),
        (275, 0), (276, 0), (277, 2), (279, 0), (280, 0), (281, 0), (282, 0),
        (283, 1), (284, 0), (285, 0), (286, 0), (288, 0), (289, 3),
    ] {
        dxf.int(code, value);
    }
    dxf.int(278, 44); // DIMDSEP 小數點字元
    dxf.pair(340, &style); // DIMTXSTY
    dxf.pair(0, "ENDTAB");

    // 區塊記錄：模型／圖紙空間＋每個尺寸的匿名區塊。
    let names: Vec<&str> = std::iter::once("*Model_Space")
        .chain(std::iter::once("*Paper_Space"))
        .chain(dims.iter().map(|d| d.name.as_str()))
        .collect();
    let t = table_head(dxf, "BLOCK_RECORD", names.len());
    let mut block_records = HashMap::new();
    for name in names {
        let h = record_head(dxf, "BLOCK_RECORD", &t, "AcDbBlockTableRecord", name);
        dxf.pair(340, "0");
        dxf.int(70, 0);
        dxf.int(280, 1);
        dxf.int(281, 0);
        block_records.insert(name.to_owned(), h);
    }
    dxf.pair(0, "ENDSEC");
    let text = dxf.out.split_off(start);
    let model_space = block_records["*Model_Space"].clone();
    Tables { text, model_space, block_records }
}

/// BLOCKS 段落：空間區塊（空）＋尺寸匿名區塊（尺寸線／延伸線／箭頭／文字）。
fn blocks(
    dxf: &mut Dxf,
    content: &SheetContent,
    layers: &HashMap<String, String>,
    dims: &[DimBlock],
    tables: &Tables,
) -> String {
    let start = dxf.out.len();
    dxf.pair(0, "SECTION");
    dxf.pair(2, "BLOCKS");
    for name in ["*Model_Space", "*Paper_Space"] {
        block_shell(dxf, name, &tables.block_records[name], 0, |_| {});
    }
    for dim in dims {
        let prim = &content.prims[dim.prim];
        let SheetPrimKind::Dim { a, b, offset, text } = &prim.kind else { continue };
        let geo = dim_geometry(*a, *b, *offset);
        let layer = layers[&prim.layer].clone();
        let owner = tables.block_records[&dim.name].clone();
        block_shell(dxf, &dim.name, &owner, 1, |dxf| {
            for (s, e) in geo.segs {
                line_entity(dxf, &owner, &layer, s, e);
            }
            text_entity(dxf, &owner, &layer, geo.mid, 3.0, text, TextAlign::Middle, true);
        });
    }
    dxf.pair(0, "ENDSEC");
    dxf.out.split_off(start)
}

fn block_shell(
    dxf: &mut Dxf,
    name: &str,
    owner: &str,
    flags: i64,
    body: impl FnOnce(&mut Dxf),
) {
    dxf.entity("BLOCK", owner, "0");
    dxf.pair(100, "AcDbBlockBegin");
    dxf.pair(2, name);
    dxf.int(70, flags);
    dxf.point(10, [0.0, 0.0]);
    dxf.pair(3, name);
    dxf.pair(1, "");
    body(dxf);
    dxf.entity("ENDBLK", owner, "0");
    dxf.pair(100, "AcDbBlockEnd");
}

fn line_entity(dxf: &mut Dxf, owner: &str, layer: &str, s: [f64; 2], e: [f64; 2]) {
    dxf.entity("LINE", owner, layer);
    dxf.pair(100, "AcDbLine");
    dxf.point(10, s);
    dxf.point(11, e);
}

/// 文字實體；`middle_y` 時垂直置中（尺寸文字壓在尺寸線上），
/// 一般文字以基線為準（與 SVG 的 pos 語意一致）。
#[allow(clippy::too_many_arguments)]
fn text_entity(
    dxf: &mut Dxf,
    owner: &str,
    layer: &str,
    pos: [f64; 2],
    height: f64,
    text: &str,
    align: TextAlign,
    middle_y: bool,
) {
    // DXF 文字不能含換行；多行以空格接（圖紙文字本來就單行）。
    let text: String = text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    dxf.entity("TEXT", owner, layer);
    dxf.pair(100, "AcDbText");
    dxf.point(10, pos);
    dxf.num(40, height);
    dxf.pair(1, &text);
    dxf.num(50, 0.0);
    dxf.num(41, 1.0);
    dxf.pair(7, "Standard");
    let halign = match align {
        TextAlign::Start => 0,
        TextAlign::Middle => 1,
        TextAlign::End => 2,
    };
    dxf.int(72, halign);
    if halign != 0 || middle_y {
        dxf.point(11, pos);
    }
    dxf.pair(100, "AcDbText");
    dxf.int(73, if middle_y { 2 } else { 0 });
}

/// ENTITIES 段落：全部 prim 依序輸出（後畫的在上，與 SVG 同序）。
fn entities(
    dxf: &mut Dxf,
    content: &SheetContent,
    layers: &HashMap<String, String>,
    dims: &[DimBlock],
    owner: &str,
) -> String {
    let start = dxf.out.len();
    dxf.pair(0, "SECTION");
    dxf.pair(2, "ENTITIES");
    let mut dim_iter = dims.iter();
    for prim in &content.prims {
        let layer = &layers[&prim.layer];
        match &prim.kind {
            SheetPrimKind::Line { points, closed, hidden } => {
                if points.len() >= 2 {
                    polyline(dxf, owner, layer, points, *closed, *hidden);
                }
            }
            SheetPrimKind::Fill { loops } => {
                let loops: Vec<&Vec<[f64; 2]>> =
                    loops.iter().filter(|lp| lp.len() >= 3).collect();
                if !loops.is_empty() {
                    hatch(dxf, owner, layer, &loops);
                    // 輪廓線另外畫：忽略 HATCH 的檢視器也看得到邊界。
                    for lp in loops {
                        polyline(dxf, owner, layer, lp, true, false);
                    }
                }
            }
            SheetPrimKind::Text { pos, height, text, align } => {
                if !text.trim().is_empty() {
                    text_entity(dxf, owner, layer, *pos, *height, text, *align, false);
                }
            }
            SheetPrimKind::Dim { a, b, offset, text } => {
                if let Some(dim) = dim_iter.next() {
                    dimension(dxf, owner, layer, &dim.name, *a, *b, *offset, text);
                }
            }
        }
    }
    dxf.pair(0, "ENDSEC");
    dxf.out.split_off(start)
}

fn polyline(
    dxf: &mut Dxf,
    owner: &str,
    layer: &str,
    points: &[[f64; 2]],
    closed: bool,
    hidden: bool,
) {
    dxf.entity("LWPOLYLINE", owner, layer);
    if hidden {
        dxf.pair(6, "HIDDEN");
    }
    dxf.pair(100, "AcDbPolyline");
    dxf.int(90, points.len() as i64);
    dxf.int(70, if closed { 1 } else { 0 });
    for pt in points {
        dxf.num(10, pt[0]);
        dxf.num(20, pt[1]);
    }
}

/// 實心 HATCH：多個邊界 loop 以 normal 樣式（even-odd）挖洞，與 SVG 一致。
fn hatch(dxf: &mut Dxf, owner: &str, layer: &str, loops: &[&Vec<[f64; 2]>]) {
    dxf.entity("HATCH", owner, layer);
    dxf.int(62, 8); // 灰色填色（對應 SVG 的 #cccccc 觀感）
    dxf.pair(100, "AcDbHatch");
    dxf.point(10, [0.0, 0.0]);
    dxf.num(210, 0.0);
    dxf.num(220, 0.0);
    dxf.num(230, 1.0);
    dxf.pair(2, "SOLID");
    dxf.int(70, 1); // 實心
    dxf.int(71, 0); // 非關聯
    dxf.int(91, loops.len() as i64);
    for lp in loops {
        dxf.int(92, 3); // 外邊界＋折線邊界
        dxf.int(72, 0); // 無 bulge
        dxf.int(73, 1); // 閉合
        dxf.int(93, lp.len() as i64);
        for pt in lp.iter() {
            dxf.num(10, pt[0]);
            dxf.num(20, pt[1]);
        }
        dxf.int(97, 0); // 無來源邊界物件
    }
    dxf.int(75, 0); // normal：內 loop 是洞
    dxf.int(76, 1); // 預定義樣式
    dxf.int(98, 0); // 無種子點
}

/// 對齊尺寸 DIMENSION：定義點在尺寸線上、延伸線原點 a／b、文字覆寫，
/// 幾何在匿名區塊裡（CAD 可依定義點重算，檢視器直接畫區塊）。
#[allow(clippy::too_many_arguments)]
fn dimension(
    dxf: &mut Dxf,
    owner: &str,
    layer: &str,
    block: &str,
    a: [f64; 2],
    b: [f64; 2],
    offset: f64,
    text: &str,
) {
    let geo = dim_geometry(a, b, offset);
    let angle = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
    dxf.entity("DIMENSION", owner, layer);
    dxf.pair(100, "AcDbDimension");
    dxf.int(280, 0);
    dxf.pair(2, block);
    dxf.pair(3, "Standard");
    dxf.point(10, geo.a2);
    dxf.point(11, geo.mid);
    dxf.int(70, 33); // 對齊尺寸（1）＋匿名區塊已參照（32）
    dxf.int(71, 5); // 文字對齊方式：置中
    dxf.pair(1, text);
    dxf.pair(100, "AcDbAlignedDimension");
    dxf.point(13, a);
    dxf.point(14, b);
    dxf.num(50, angle);
    dxf.pair(100, "AcDbRotatedDimension");
}
