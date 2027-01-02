//! 自由曲面功能的底層訊息仍是中文（`session`、`engine`、`geom`、`nurbs` 回傳的字串），這裡在顯示前換成目前語系。
//! 只收 P4 自由曲面的訊息；其他功能的中文訊息原樣保留（屬於 T1.11）。
use i18n::I18n;

/// (中文原文, 翻譯 key)。zh-TW 的值必須和原文逐字相同（測試守門）。
const TABLE: &[(&str, &str)] = &[
    ("已建立自由曲面", "msg.nurbs_core.created"),
    ("已更新控制點", "msg.nurbs_core.points_updated"),
    ("這個曲面無法封口成實體", "err.nurbs_core.cannot_cap"),
    ("只有自由曲面可以編輯控制點", "err.nurbs_core.not_nurbs"),
    ("找不到要修改的自由曲面", "err.nurbs_core.not_found"),
    ("修改後無法封口：端面必須保持封閉且在同一平面", "err.nurbs_core.cap_broken"),
    ("開放曲面不是實體，無法做布林、特徵或匯出 STEP", "err.nurbs_core.open_surface"),
    ("只有沿斷面封閉、且兩端為平面的曲面可以轉成實體", "err.nurbs_core.not_solidable"),
    ("放樣需要至少兩個斷面", "err.nurbs_core.loft_need_two"),
    ("斷面必須全部封閉或全部開放", "err.nurbs_core.loft_mixed"),
    ("放樣失敗：", "err.nurbs_core.loft_failed"),
    ("旋轉曲面失敗：", "err.nurbs_core.revolve_failed"),
    ("旋轉角度必須大於 0 且不超過 360 度", "err.nurbs_core.revolve_angle"),
    ("旋轉軸長度必須大於零", "err.nurbs_core.revolve_axis"),
    ("曲面網格化失敗", "err.nurbs_core.tessellate_failed"),
    ("曲線資料不正確：", "err.nurbs_core.bad_curve"),
    ("曲面資料不正確：", "err.nurbs_core.bad_surface"),
    ("掃掠失敗：", "err.nurbs_core.sweep_failed"),
    ("掃掠路徑長度必須大於零", "err.nurbs_core.sweep_zero_length"),
    ("無法計算路徑起點的框架", "err.nurbs_core.sweep_no_frame"),
    ("樣條線至少需要兩個點", "err.nurbs_core.spline_too_short"),
    ("路徑要是一條首尾相接、沒有分岔的線", "err.nurbs_core.path_branch"),
    ("斷面要是一條首尾相接、沒有分岔的線", "err.nurbs_core.profile_branch"),
    ("有轉角的路徑只能用直線和圓弧", "err.nurbs_core.path_kind"),
    ("路徑沒有接觸到斷面所在的面", "err.nurbs_core.path_touch"),
    ("圓弧和相鄰的線要相切；尖角只能是直線接直線", "err.nurbs_core.path_tangent"),
    ("路徑折返得太尖，斜接不起來", "err.nurbs_core.path_sharp"),
    ("轉角太急或路徑太短，斷面會疊到自己", "err.nurbs_core.path_tight"),
    ("斷面和路徑在同一或平行的平面上，無法繞轉角；請改在垂直於路徑的平面上畫斷面", "err.nurbs_core.profile_coplanar"),
    ("斷面平面沿著路徑方向平行，無法掃出厚度；請改在垂直於路徑的平面上畫斷面", "err.nurbs_core.profile_parallel"),
    ("斷面要和路徑垂直", "err.nurbs_core.profile_square"),
    ("草圖沒有圖元", "err.nurbs_core.no_entities"),
    ("多個圖元必須首尾相接成一個封閉輪廓", "err.nurbs_core.not_loop"),
    ("直線長度太短，無法轉成曲線", "err.nurbs_core.line_short"),
    ("圓的半徑必須大於零", "err.nurbs_core.circle_radius"),
    ("圓弧的半徑必須大於零", "err.nurbs_core.arc_radius"),
    ("圓弧的掃角必須大於零", "err.nurbs_core.arc_sweep"),
    ("圓弧的掃角不可超過一圈", "err.nurbs_core.arc_sweep_max"),
    ("橢圓的半徑必須大於零", "err.nurbs_core.ellipse_radius"),
    ("升次失敗：無法插入節點", "err.nurbs_core.elevate_failed"),
    ("不能把次數降低", "err.nurbs_core.cannot_lower"),
    ("升次時段數與控制點數不符", "err.nurbs_core.elevate_count"),
    ("次數至少為 1", "err.nurbs_core.degree_min"),
    ("控制點數必須大於次數", "err.nurbs_core.count_le_degree"),
    ("節點數量與控制點數、次數不符", "err.nurbs_core.knot_count"),
    ("節點含有非有限數值", "err.nurbs_core.knot_nonfinite"),
    ("節點必須不遞減", "err.nurbs_core.knot_order"),
    ("節點首尾未夾緊", "err.nurbs_core.knot_clamp"),
    ("權重數量與控制點數量不符", "err.nurbs_core.weight_count"),
    ("控制點含有非有限數值", "err.nurbs_core.point_nonfinite"),
    ("權重必須為正的有限數值", "err.nurbs_core.weight_positive"),
    ("控制點數量與 count_u × count_v 不符", "err.nurbs_core.grid_count"),
];

/// 含一個 `{a}` 變數的句型：(固定片段, 翻譯 key)。
const PATTERNS: &[(&[&str], &str)] = &[
    (&["封閉路徑繞轉角時，斷面要和路徑垂直（90°），目前夾角約 ", "°；請改在垂直於路徑的平面上畫斷面"], "err.nurbs_core.profile_square_closed"),
    (&["從圓弧開始的路徑，斷面要和起點切線垂直（90°），目前夾角約 ", "°；請改在垂直於起點切線的平面上畫斷面"], "err.nurbs_core.profile_square_arc"),
];

fn replace_pattern(i18n: &I18n, text: &str) -> String {
    for &(parts, key) in PATTERNS {
        if let [pre, post] = parts
            && let Some(rest) = text.strip_prefix(pre)
            && let Some(val) = rest.strip_suffix(post)
        {
            return i18n.t(key).replace("{a}", val);
        }
    }
    text.to_owned()
}

/// 把訊息裡的 P4 中文片段換成目前語系的文字；沒有命中的部分原樣保留。
pub(crate) fn localize(i18n: &I18n, text: &str) -> String {
    let mut out = replace_pattern(i18n, text);
    if out != text {
        return out;
    }
    // 長的片段先換，避免短片段切掉長句的一部分
    let mut hits: Vec<(&str, &str)> = TABLE.iter().copied().filter(|(zh, _)| out.contains(*zh)).collect();
    hits.sort_by_key(|(zh, _)| std::cmp::Reverse(zh.len()));
    for (zh, key) in hits {
        out = out.replace(zh, i18n.t(key));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zh_tw_is_unchanged() {
        let zh = I18n::new("zh-TW");
        for (text, key) in TABLE {
            assert_eq!(zh.t(key), *text);
            assert_eq!(localize(&zh, text), *text);
        }
        for &(parts, key) in PATTERNS {
            assert_eq!(zh.t(key), format!("{}{{a}}{}", parts[0], parts[1]));
            let sample = format!("{}45{}", parts[0], parts[1]);
            assert_eq!(localize(&zh, &sample), sample);
        }
    }

    #[test]
    fn english_has_no_cjk() {
        let en = I18n::new("en");
        for (text, _) in TABLE {
            let out = localize(&en, text);
            assert!(out.chars().all(|c| !('\u{4e00}'..='\u{9fff}').contains(&c)), "{text} -> {out}");
        }
        for &(parts, _) in PATTERNS {
            let sample = format!("{}45{}", parts[0], parts[1]);
            let out = localize(&en, &sample);
            assert!(out.chars().all(|c| !('\u{4e00}'..='\u{9fff}').contains(&c)), "{sample} -> {out}");
            assert!(out.contains("45"), "{out}");
        }
    }

    #[test]
    fn other_messages_are_untouched() {
        assert_eq!(localize(&I18n::new("en"), "沒有可復原的操作"), "沒有可復原的操作");
    }
}
