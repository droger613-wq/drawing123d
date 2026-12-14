//! 長度顯示單位（0.26.0）：內部幾何永遠是 mm，這裡只負責顯示換算與輸入解讀。
//! 切換單位不縮放幾何、不改 .d123 內的座標值。

use serde::{Deserialize, Serialize};

/// 文件的顯示單位。序列化為小寫代號（`mm`、`cm`、`m`、`km`、`in`、`ft`、`mi`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LengthUnit {
    #[default]
    Mm,
    Cm,
    M,
    Km,
    In,
    Ft,
    Mi,
}

impl LengthUnit {
    /// 全部單位，依選單顯示順序（公制在前、英制在後）。
    pub const ALL: [LengthUnit; 7] = [
        LengthUnit::Mm,
        LengthUnit::Cm,
        LengthUnit::M,
        LengthUnit::Km,
        LengthUnit::In,
        LengthUnit::Ft,
        LengthUnit::Mi,
    ];

    /// 單位代號，也是序列化與欄位標籤用的字串。
    pub fn code(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::Km => "km",
            Self::In => "in",
            Self::Ft => "ft",
            Self::Mi => "mi",
        }
    }

    /// 由代號或常見別名解讀單位（不分大小寫、前後空白忽略）。
    pub fn from_code(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(Self::Mm),
            "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => Some(Self::Cm),
            "m" | "meter" | "meters" | "metre" | "metres" => Some(Self::M),
            "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => Some(Self::Km),
            "in" | "inch" | "inches" | "\"" => Some(Self::In),
            "ft" | "foot" | "feet" | "'" => Some(Self::Ft),
            "mi" | "mile" | "miles" => Some(Self::Mi),
            _ => None,
        }
    }

    /// 1 單位等於多少 mm。
    pub fn mm_per_unit(self) -> f64 {
        match self {
            Self::Mm => 1.0,
            Self::Cm => 10.0,
            Self::M => 1_000.0,
            Self::Km => 1_000_000.0,
            Self::In => 25.4,
            Self::Ft => 304.8,
            Self::Mi => 1_609_344.0,
        }
    }

    /// 顯示時的小數位數（依單位調整，避免切到 km 全部變 0、切到 mm 小數爆長）。
    pub fn decimals(self) -> usize {
        match self {
            Self::Mm => 2,
            Self::Cm => 3,
            Self::M => 4,
            Self::Km => 6,
            Self::In => 4,
            Self::Ft => 4,
            Self::Mi => 6,
        }
    }

    pub fn is_mm(&self) -> bool {
        *self == Self::Mm
    }

    /// DXF `$INSUNITS` 代碼（1=in、2=ft、3=mi、4=mm、5=cm、6=m、7=km）。
    pub fn dxf_insunits(self) -> i32 {
        match self {
            Self::In => 1,
            Self::Ft => 2,
            Self::Mi => 3,
            Self::Mm => 4,
            Self::Cm => 5,
            Self::M => 6,
            Self::Km => 7,
        }
    }

    /// 由 DXF `$INSUNITS` 代碼解讀單位；未知代碼回傳 `None`。
    pub fn from_dxf_insunits(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|u| u.dxf_insunits() == code)
    }

    /// SVG width/height 後綴只支援 CSS 長度 mm/cm/in；其餘單位匯出 SVG 時退回 mm。
    pub fn svg_supported(self) -> bool {
        matches!(self, Self::Mm | Self::Cm | Self::In)
    }

    /// 內部 mm 值換成此單位的顯示值。
    pub fn from_mm(self, mm: f64) -> f64 {
        mm / self.mm_per_unit()
    }

    /// 此單位的輸入值換回內部 mm。
    pub fn to_mm(self, value: f64) -> f64 {
        value * self.mm_per_unit()
    }

    /// 把內部 mm 值格式化為此單位的顯示文字（不含單位代號，去尾零）。
    pub fn format_mm(self, mm: f64) -> String {
        let s = format!("{:.*}", self.decimals(), self.from_mm(mm));
        let s = if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.')
        } else {
            &s
        };
        if s == "-0" { "0".into() } else { s.to_owned() }
    }
}

/// 解讀長度輸入，回傳內部 mm 值。
///
/// 不帶單位後綴時以 `current`（目前顯示單位）解讀；帶後綴
/// （`2in`、`5 cm`、`1ft`、`25.4mm`、`3"`、`2'`）則以該單位解讀，
/// 不受目前顯示單位影響。格式不正確或非有限值回傳 `None`。
pub fn parse_length(input: &str, current: LengthUnit) -> Option<f64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    // 先試整串是純數字（目前單位）
    if let Ok(v) = s.parse::<f64>() {
        return v.is_finite().then(|| current.to_mm(v));
    }
    // 後綴是結尾的字母串或 " / '（數字部分可含科學記號，如 1e3mm）
    let suffix_len = s
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic() || *c == '"' || *c == '\'')
        .map(|c| c.len_utf8())
        .sum::<usize>();
    if suffix_len == 0 || suffix_len == s.len() {
        return None;
    }
    let (num, suffix) = s.split_at(s.len() - suffix_len);
    let unit = LengthUnit::from_code(suffix)?;
    let v: f64 = num.trim().parse().ok()?;
    v.is_finite().then(|| unit.to_mm(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn conversion_table() {
        close(LengthUnit::Mm.to_mm(1.0), 1.0);
        close(LengthUnit::Cm.to_mm(1.0), 10.0);
        close(LengthUnit::M.to_mm(1.0), 1_000.0);
        close(LengthUnit::Km.to_mm(1.0), 1_000_000.0);
        close(LengthUnit::In.to_mm(1.0), 25.4);
        close(LengthUnit::Ft.to_mm(1.0), 304.8);
        close(LengthUnit::Mi.to_mm(1.0), 1_609_344.0);
        close(LengthUnit::In.from_mm(25.4), 1.0);
        close(LengthUnit::Ft.from_mm(304.8), 1.0);
        // 往返不變
        for unit in LengthUnit::ALL {
            close(unit.to_mm(unit.from_mm(123.456)), 123.456);
        }
    }

    #[test]
    fn codes_and_aliases() {
        for unit in LengthUnit::ALL {
            assert_eq!(LengthUnit::from_code(unit.code()), Some(unit));
        }
        assert_eq!(LengthUnit::from_code("inch"), Some(LengthUnit::In));
        assert_eq!(LengthUnit::from_code("Feet"), Some(LengthUnit::Ft));
        assert_eq!(LengthUnit::from_code(" miles "), Some(LengthUnit::Mi));
        assert_eq!(LengthUnit::from_code("meter"), Some(LengthUnit::M));
        assert_eq!(LengthUnit::from_code("yd"), None);
        assert!(LengthUnit::Mm.is_mm());
        assert!(!LengthUnit::Cm.is_mm());
        assert_eq!(LengthUnit::default(), LengthUnit::Mm);
    }

    #[test]
    fn serde_lowercase_codes() {
        for unit in LengthUnit::ALL {
            let json = serde_json::to_string(&unit).unwrap();
            assert_eq!(json, format!("\"{}\"", unit.code()));
            assert_eq!(serde_json::from_str::<LengthUnit>(&json).unwrap(), unit);
        }
    }

    #[test]
    fn format_trims_zeros() {
        assert_eq!(LengthUnit::Mm.format_mm(20.0), "20");
        assert_eq!(LengthUnit::Mm.format_mm(2.5), "2.5");
        assert_eq!(LengthUnit::Mm.format_mm(-0.0001), "0");
        assert_eq!(LengthUnit::Cm.format_mm(25.4), "2.54");
        assert_eq!(LengthUnit::In.format_mm(25.4), "1");
        assert_eq!(LengthUnit::In.format_mm(12.7), "0.5");
        assert_eq!(LengthUnit::M.format_mm(1_500.0), "1.5");
        assert_eq!(LengthUnit::Km.format_mm(1_500_000.0), "1.5");
        assert_eq!(LengthUnit::Ft.format_mm(304.8), "1");
        assert_eq!(LengthUnit::Mi.format_mm(1_609_344.0), "1");
    }

    #[test]
    fn parse_suffix_overrides_current_unit() {
        // 同一輸入在任何目前單位下結果一致
        for current in LengthUnit::ALL {
            close(parse_length("2in", current).unwrap(), 50.8);
            close(parse_length("5 cm", current).unwrap(), 50.0);
            close(parse_length("1ft", current).unwrap(), 304.8);
            close(parse_length("25.4mm", current).unwrap(), 25.4);
            close(parse_length("3\"", current).unwrap(), 76.2);
            close(parse_length("2'", current).unwrap(), 609.6);
            close(parse_length("1.5m", current).unwrap(), 1_500.0);
        }
        // 不帶後綴用目前單位
        close(parse_length("10", LengthUnit::Mm).unwrap(), 10.0);
        close(parse_length("10", LengthUnit::Cm).unwrap(), 100.0);
        close(parse_length(" 2.5 ", LengthUnit::In).unwrap(), 63.5);
        close(parse_length("-5mm", LengthUnit::Cm).unwrap(), -5.0);
        // 格式不正確
        assert_eq!(parse_length("", LengthUnit::Mm), None);
        assert_eq!(parse_length("abc", LengthUnit::Mm), None);
        assert_eq!(parse_length("10yd", LengthUnit::Mm), None);
        assert_eq!(parse_length("10mmx", LengthUnit::Mm), None);
        assert_eq!(parse_length("inf", LengthUnit::Mm), None);
        assert_eq!(parse_length("NaN", LengthUnit::Mm), None);
    }

    #[test]
    fn dxf_insunits_round_trip() {
        for u in LengthUnit::ALL {
            assert_eq!(LengthUnit::from_dxf_insunits(u.dxf_insunits()), Some(u));
        }
        assert_eq!(LengthUnit::from_dxf_insunits(0), None);
        assert!(LengthUnit::Mm.svg_supported() && LengthUnit::Cm.svg_supported() && LengthUnit::In.svg_supported());
        assert!(!LengthUnit::M.svg_supported() && !LengthUnit::Ft.svg_supported());
    }
}
