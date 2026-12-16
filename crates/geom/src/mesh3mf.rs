//! 3MF 匯出：把三角形寫成 3MF 容器（0.29.0 起多物件＋名稱＋顏色）。
//!
//! 3MF 本質是 ZIP 包著 XML。這裡用「只儲存、不壓縮」的 ZIP，不需要 deflate：
//! 網格本身已經很大，壓縮的收益有限，而手寫 stored ZIP 比引入新依賴簡單得多。
//! 純函式，方便單元測試；GUI 選單與 CLI 共用。

use std::collections::HashMap;

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

const MODEL_PATH: &str = "3D/3dmodel.model";
const NO_TRIANGLES: &str = "沒有可匯出的三角形";
const BAD_COORD: &str = "網格含有無效座標（NaN 或無限大）";
const BAD_LENGTH: &str = "三角形資料長度不是 9 的倍數";
const TOO_LARGE: &str = "3MF 內容超過 4 GB，無法寫成標準 ZIP";

/// 一個 3MF 物件：三角形（每個三角形 9 個 f32，單位 mm，世界座標已烘入）、
/// 名稱與顏色 hex（`#rrggbb`；無效顏色視為不指定）。
pub struct ThreeMfItem<'a> {
    pub tris: &'a [f32],
    pub name: &'a str,
    pub color: Option<&'a str>,
}

/// 把三角形（每個三角形 9 個 f32，單位 mm）寫成單物件 3MF 位元組。
/// 相同座標的頂點會合併，檔案比逐三角形寫三個頂點小很多。
pub fn write_3mf(tris: &[f32]) -> Result<Vec<u8>, String> {
    write_3mf_items(&[ThreeMfItem { tris, name: "", color: None }])
}

/// 多物件 3MF：每物件一個 `<object>`（帶 name 與 basematerials 顏色），
/// build 逐一參照；切片軟體（Bambu/Prusa）可分辨物件與顏色。
/// 沒有三角形的物件跳過；全部都沒有才報錯。
pub fn write_3mf_items(items: &[ThreeMfItem<'_>]) -> Result<Vec<u8>, String> {
    let model = model_xml(items)?;
    zip_stored(&[
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        (MODEL_PATH, model.as_bytes()),
    ])
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// 顏色正規化成 3MF displaycolor（`#RRGGBB` 大寫）；無效回 None。
fn display_color(color: Option<&str>) -> Option<String> {
    let norm = crate::material::normalize_hex(color?)?;
    Some(norm.to_ascii_uppercase())
}

fn model_xml(items: &[ThreeMfItem<'_>]) -> Result<String, String> {
    // 先驗證與合併頂點，順便收集顏色（去重，basematerials 每色一筆）
    struct Prepared {
        name: String,
        color_idx: Option<usize>,
        verts: Vec<[f32; 3]>,
        faces: Vec<[u32; 3]>,
    }
    let mut colors: Vec<String> = Vec::new();
    let mut prepared: Vec<Prepared> = Vec::new();
    for item in items {
        if item.tris.is_empty() {
            continue;
        }
        if item.tris.len() % 9 != 0 {
            return Err(BAD_LENGTH.into());
        }
        // 以位元組為鍵合併頂點；-0.0 與 0.0 位元不同，會各留一個頂點，不影響形狀
        let mut index: HashMap<[u32; 3], u32> = HashMap::new();
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let mut faces: Vec<[u32; 3]> = Vec::with_capacity(item.tris.len() / 9);
        for t in item.tris.chunks_exact(9) {
            let mut ids = [0u32; 3];
            for (c, id) in ids.iter_mut().enumerate() {
                let p = [t[c * 3], t[c * 3 + 1], t[c * 3 + 2]];
                if !p.iter().all(|v| v.is_finite()) {
                    return Err(BAD_COORD.into());
                }
                *id = *index.entry(p.map(f32::to_bits)).or_insert_with(|| {
                    verts.push(p);
                    (verts.len() - 1) as u32
                });
            }
            faces.push(ids);
        }
        let color_idx = display_color(item.color).map(|c| match colors.iter().position(|x| *x == c) {
            Some(i) => i,
            None => {
                colors.push(c);
                colors.len() - 1
            }
        });
        prepared.push(Prepared { name: item.name.to_owned(), color_idx, verts, faces });
    }
    if prepared.is_empty() {
        return Err(NO_TRIANGLES.into());
    }

    let cap: usize = prepared.iter().map(|p| p.verts.len() * 48 + p.faces.len() * 40 + 256).sum();
    let mut xml = String::with_capacity(cap + 512);
    xml.push_str(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"millimeter\" xml:lang=\"zh-TW\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n\
         <resources>\n",
    );
    // basematerials 佔 id 1（有顏色時）；物件 id 從其後開始
    let first_object_id = if colors.is_empty() { 1 } else { 2 };
    if !colors.is_empty() {
        xml.push_str("<basematerials id=\"1\">\n");
        for c in &colors {
            xml.push_str(&format!("<base name=\"{c}\" displaycolor=\"{c}\"/>\n"));
        }
        xml.push_str("</basematerials>\n");
    }
    for (i, p) in prepared.iter().enumerate() {
        let oid = first_object_id + i;
        xml.push_str(&format!("<object id=\"{oid}\" type=\"model\""));
        if !p.name.is_empty() {
            xml.push_str(&format!(" name=\"{}\"", xml_escape(&p.name)));
        }
        if let Some(ci) = p.color_idx {
            xml.push_str(&format!(" pid=\"1\" pindex=\"{ci}\""));
        }
        xml.push_str(">\n<mesh>\n<vertices>\n");
        for v in &p.verts {
            xml.push_str(&format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n", v[0], v[1], v[2]));
        }
        xml.push_str("</vertices>\n<triangles>\n");
        for f in &p.faces {
            xml.push_str(&format!("<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", f[0], f[1], f[2]));
        }
        xml.push_str("</triangles>\n</mesh>\n</object>\n");
    }
    xml.push_str("</resources>\n<build>\n");
    for i in 0..prepared.len() {
        xml.push_str(&format!("<item objectid=\"{}\"/>\n", first_object_id + i));
    }
    xml.push_str("</build>\n</model>\n");
    Ok(xml)
}

/// 只儲存（method 0）的 ZIP。日期固定為 1980-01-01，讓同樣的輸入永遠得到同樣的位元組。
pub(crate) fn zip_stored(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    const DOS_DATE_1980: u16 = 0x0021;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let size = u32::try_from(data.len()).map_err(|_| TOO_LARGE)?;
        let offset = u32::try_from(out.len()).map_err(|_| TOO_LARGE)?;
        let crc = crc32(data);
        let name_len = u16::try_from(name.len()).map_err(|_| TOO_LARGE)?;

        // 本機檔頭
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // 需要的版本
        out.extend_from_slice(&0u16.to_le_bytes()); // 旗標
        out.extend_from_slice(&0u16.to_le_bytes()); // 壓縮方式：只儲存
        out.extend_from_slice(&0u16.to_le_bytes()); // 時間
        out.extend_from_slice(&DOS_DATE_1980.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes()); // 壓縮後大小
        out.extend_from_slice(&size.to_le_bytes()); // 原始大小
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // 額外欄位長度
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        // 中央目錄
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // 製作版本
        central.extend_from_slice(&20u16.to_le_bytes()); // 需要的版本
        central.extend_from_slice(&0u16.to_le_bytes()); // 旗標
        central.extend_from_slice(&0u16.to_le_bytes()); // 壓縮方式
        central.extend_from_slice(&0u16.to_le_bytes()); // 時間
        central.extend_from_slice(&DOS_DATE_1980.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // 額外欄位長度
        central.extend_from_slice(&0u16.to_le_bytes()); // 註解長度
        central.extend_from_slice(&0u16.to_le_bytes()); // 磁碟編號
        central.extend_from_slice(&0u16.to_le_bytes()); // 內部屬性
        central.extend_from_slice(&0u32.to_le_bytes()); // 外部屬性
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let cd_offset = u32::try_from(out.len()).map_err(|_| TOO_LARGE)?;
    let cd_size = u32::try_from(central.len()).map_err(|_| TOO_LARGE)?;
    let count = u16::try_from(entries.len()).map_err(|_| TOO_LARGE)?;
    out.extend_from_slice(&central);
    // 目錄結尾
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // 本磁碟編號
    out.extend_from_slice(&0u16.to_le_bytes()); // 目錄起始磁碟
    out.extend_from_slice(&count.to_le_bytes()); // 本磁碟的項目數
    out.extend_from_slice(&count.to_le_bytes()); // 總項目數
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // 註解長度
    Ok(out)
}

/// ZIP 使用的 CRC-32（多項式 0xEDB88320）。網格檔不大，逐位元計算即可，不必查表。
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dx123::read_zip;

    /// 單位立方體的 12 個三角形（每個面兩個三角形）。
    fn cube_tris(s: f32) -> Vec<f32> {
        let v = |i: usize| -> [f32; 3] { std::array::from_fn(|c| if i >> c & 1 == 1 { s } else { 0.0 }) };
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|&[a, b, c, d]| [v(a), v(b), v(c), v(a), v(c), v(d)].concat()).collect()
    }

    fn attr<'a>(line: &'a str, name: &str) -> &'a str {
        let key = format!("{name}=\"");
        let start = line.find(&key).unwrap() + key.len();
        let end = start + line[start..].find('"').unwrap();
        &line[start..end]
    }

    fn entry<'a>(entries: &'a [crate::dx123::ZipEntry], name: &str) -> &'a [u8] {
        &entries.iter().find(|e| e.name == name).unwrap().data
    }

    #[test]
    fn crc32_matches_check_value() {
        // CRC-32 的標準檢查值
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn cube_roundtrip_through_zip_and_xml() {
        let tris = cube_tris(10.0);
        let bytes = write_3mf(&tris).unwrap();
        let entries = read_zip(&bytes).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]);
        assert_eq!(entry(&entries, "_rels/.rels"), RELS.as_bytes());

        let model = std::str::from_utf8(entry(&entries, MODEL_PATH)).unwrap();
        assert!(model.contains("unit=\"millimeter\""));
        let verts: Vec<[f32; 3]> = model
            .lines()
            .filter(|l| l.trim_start().starts_with("<vertex "))
            .map(|l| [attr(l, "x").parse().unwrap(), attr(l, "y").parse().unwrap(), attr(l, "z").parse().unwrap()])
            .collect();
        assert_eq!(verts.len(), 8, "立方體的 8 個角應合併成 8 個頂點");
        let faces: Vec<[usize; 3]> = model
            .lines()
            .filter(|l| l.trim_start().starts_with("<triangle "))
            .map(|l| [attr(l, "v1").parse().unwrap(), attr(l, "v2").parse().unwrap(), attr(l, "v3").parse().unwrap()])
            .collect();
        assert_eq!(faces.len(), 12);
        // 每個三角形讀回的座標應和輸入逐點相同（順序也相同）
        for (f, t) in faces.iter().zip(tris.chunks_exact(9)) {
            for c in 0..3 {
                assert_eq!(verts[f[c]], [t[c * 3], t[c * 3 + 1], t[c * 3 + 2]]);
            }
        }
    }

    #[test]
    fn multi_object_names_and_colors() {
        let a = cube_tris(10.0);
        let b = cube_tris(5.0);
        let bytes = write_3mf_items(&[
            ThreeMfItem { tris: &a, name: "底座 <A>", color: Some("#ff0000") },
            ThreeMfItem { tris: &b, name: "蓋子", color: Some("#00ff00") },
            ThreeMfItem { tris: &a, name: "同色件", color: Some("#FF0000") },
            ThreeMfItem { tris: &[], name: "空物件", color: None },
        ])
        .unwrap();
        let entries = read_zip(&bytes).unwrap();
        let model = std::str::from_utf8(entry(&entries, MODEL_PATH)).unwrap();
        assert!(model.contains("<basematerials id=\"1\">"));
        assert_eq!(model.matches("displaycolor=").count(), 2, "同色去重");
        assert!(model.contains("displaycolor=\"#FF0000\""));
        assert!(model.contains("name=\"底座 &lt;A&gt;\" pid=\"1\" pindex=\"0\""));
        assert!(model.contains("name=\"蓋子\" pid=\"1\" pindex=\"1\""));
        assert!(model.contains("name=\"同色件\" pid=\"1\" pindex=\"0\""));
        assert!(!model.contains("空物件"), "空物件跳過");
        assert_eq!(model.matches("<object ").count(), 3);
        assert_eq!(model.matches("<item objectid=").count(), 3);
        assert!(model.contains("<item objectid=\"2\"/>"));
        assert!(model.contains("<item objectid=\"4\"/>"));
    }

    #[test]
    fn empty_and_bad_inputs_are_rejected() {
        assert_eq!(write_3mf(&[]).unwrap_err(), NO_TRIANGLES);
        assert_eq!(write_3mf(&[0.0; 8]).unwrap_err(), BAD_LENGTH);
        let mut nan = cube_tris(1.0);
        nan[4] = f32::NAN;
        assert_eq!(write_3mf(&nan).unwrap_err(), BAD_COORD);
    }
}
