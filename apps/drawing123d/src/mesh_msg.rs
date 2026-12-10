//! 網格轉實體的底層訊息仍是中文（`session`、`engine`、`geom`、`cadrum` 回傳的字串），這裡在顯示前換成目前語系。
//! 只收網格轉實體相關訊息；其他功能的中文訊息原樣保留（屬於 T1.11）。
use i18n::I18n;

/// 辨識類型前綴：出現在「種類：原因」開頭。
const PREFIXES: &[(&str, &str)] = &[
    ("旋轉體：", "msg.mesh_core.prefix_revolve"),
    ("螺旋扣件：", "msg.mesh_core.prefix_helical"),
    ("平面輪廓擠出件：", "msg.mesh_core.prefix_extrude"),
];

/// 帶數值的句子：固定文字片段依序對應 `{a}`、`{b}`。
const PATTERNS: &[(&[&str], &str)] = &[
    (&["重建結果有 ", " 個面無法網格化"], "msg.mesh_core.bad_faces"),
    (&["體積誤差 ", "% 超過門檻"], "msg.mesh_core.volume_over"),
    (&["外框誤差 ", "% 超過門檻"], "msg.mesh_core.bbox_over"),
    (&["表面 95% 距離誤差 ", " mm 超過 ", " mm"], "msg.mesh_core.distance_over"),
    (&["已將 ", " 個網格轉成實體"], "msg.mesh_core.converted"),
];

/// 固定句（或附帶尾端細節的錯誤前綴）：zh-TW 的翻譯值必須與此逐字相同。
const FIXED: &[(&str, &str)] = &[
    ("重建結果不是單一有效實體", "msg.mesh_core.not_single_solid"),
    ("原網格體積無效", "msg.mesh_core.bad_volume"),
    ("重建結果沒有可檢查的網格", "msg.mesh_core.no_check_mesh"),
    ("辨識程序發生內部錯誤", "msg.mesh_core.internal"),
    ("僅支援網格物件", "msg.mesh_core.mesh_only"),
    ("轉換結果沒有任何面", "msg.mesh_core.no_faces"),
    ("沒有可套用的轉換結果", "msg.mesh_core.nothing_to_apply"),
    ("只有網格物件可以轉成實體", "msg.mesh_core.only_mesh_to_solid"),
    ("轉換結果必須是實體", "msg.mesh_core.must_be_solid"),
    ("網格不封閉，無法轉成實體（請先在其他軟體修補破洞）", "msg.mesh_core.not_closed"),
    ("網格資料不正確", "msg.mesh_core.bad_data"),
    ("網格資料長度不足", "msg.mesh_core.data_short"),
    ("網格資料截斷", "msg.mesh_core.data_truncated"),
    ("重建資料長度不足", "msg.mesh_core.rebuild_short"),
    ("輪廓封閉線建立失敗", "msg.mesh_core.wire_failed"),
    ("圓形邊建立失敗", "msg.mesh_core.circle_failed"),
    ("重建斷面建立失敗", "msg.mesh_core.face_failed"),
    ("螺旋路徑資料不正確", "msg.mesh_core.helix_data"),
    ("螺旋路徑 B-Spline 建立失敗", "msg.mesh_core.helix_spline"),
    ("螺旋牙紋掃掠失敗", "msg.mesh_core.helix_sweep"),
    ("螺旋牙紋布林合併失敗", "msg.mesh_core.helix_fuse"),
    ("未知的重建類型", "msg.mesh_core.unknown_kind"),
    ("Base64 長度不正確", "msg.mesh_core.b64_len"),
    ("Base64 字元無效", "msg.mesh_core.b64_char"),
    ("STEP 文字編碼無效", "msg.mesh_core.step_utf8"),
    ("無法讀取這個 STEP 檔（格式不正確或已損壞）：", "msg.mesh_core.step_read_failed"),
];

fn captures<'a>(line: &'a str, parts: &[&str]) -> Option<Vec<&'a str>> {
    let mut rest = line.strip_prefix(parts[0])?;
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate().skip(1) {
        let at = if i + 1 == parts.len() { rest.strip_suffix(part)?.len() } else { rest.find(part)? };
        out.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    Some(out)
}

fn localize_line(i18n: &I18n, line: &str) -> String {
    for (zh, key) in PREFIXES {
        if let Some(rest) = line.strip_prefix(zh) {
            return format!("{}{}", i18n.t(key), localize_line(i18n, rest));
        }
    }
    for (parts, key) in PATTERNS {
        if let Some(v) = captures(line, parts) {
            let args: Vec<(&str, &str)> = ["a", "b"].into_iter().zip(v).collect();
            return i18n.t_args(key, &args);
        }
    }
    // 長的片段先換，避免短片段先取代長句的一部分
    let mut hits: Vec<(&str, &str)> = FIXED.iter().copied().filter(|(zh, _)| line.contains(*zh)).collect();
    hits.sort_by_key(|(zh, _)| std::cmp::Reverse(zh.len()));
    hits.into_iter().fold(line.to_owned(), |acc, (zh, key)| acc.replace(zh, i18n.t(key)))
}

/// 把網格轉實體相關的中文片段換成目前語系文字；其餘文字原樣保留。
pub(crate) fn localize(i18n: &I18n, text: &str) -> String {
    text.split('\n').map(|l| localize_line(i18n, l)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_line(parts: &[&str]) -> String {
        let vals = ["1.23", "4.5"];
        let mut s = parts[0].to_owned();
        for (i, part) in parts.iter().enumerate().skip(1) {
            s.push_str(vals[i - 1]);
            s.push_str(part);
        }
        s
    }

    #[test]
    fn zh_tw_is_unchanged() {
        let zh = I18n::new("zh-TW");
        for (text, key) in PREFIXES {
            assert_eq!(zh.t(key), *text);
            let sample = format!("{text}no solid");
            assert_eq!(localize(&zh, &sample), sample);
        }
        for (parts, _) in PATTERNS {
            let sample = sample_line(parts);
            assert_eq!(localize(&zh, &sample), sample);
        }
        for (text, key) in FIXED {
            assert_eq!(zh.t(key), *text);
            assert_eq!(localize(&zh, text), *text);
        }
    }

    #[test]
    fn english_has_no_cjk() {
        let en = I18n::new("en");
        let has_cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        for (text, _) in PREFIXES {
            let sample = format!("{text}no solid");
            let out = localize(&en, &sample);
            assert!(!has_cjk(&out), "{sample} -> {out}");
        }
        for (parts, _) in PATTERNS {
            let sample = sample_line(parts);
            let out = localize(&en, &sample);
            assert!(!has_cjk(&out), "{sample} -> {out}");
        }
        for (text, _) in FIXED {
            let out = localize(&en, text);
            assert!(!has_cjk(&out), "{text} -> {out}");
        }
        let combo = "旋轉體：體積誤差 3.10% 超過門檻\n螺旋扣件：重建結果不是單一有效實體";
        let out = localize(&en, combo);
        assert!(!has_cjk(&out), "{combo} -> {out}");
    }

    #[test]
    fn other_messages_are_untouched() {
        assert_eq!(localize(&I18n::new("en"), "沒有可復原的操作"), "沒有可復原的操作");
    }
}
