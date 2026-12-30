//! 多個場景、出入口與換場景的訊息；用法和 `core_msg.rs` 的兩張表相同。

/// 整句固定的訊息：(中文原文, 翻譯 key)。
pub(crate) const EXACT: &[(&str, &str)] = &[
    ("解說步驟沒有變更", "msg.core_session.guide_unchanged"),
    ("已更新解說步驟", "msg.core_session.guide_updated"),
    ("解說步驟的編號不正確", "err.core_session.guide_id"),
    ("解說步驟的停留時間要在 0.5～600 秒", "err.core_session.guide_secs"),
    ("解說步驟的說明最多 160 字", "err.core_session.guide_text"),
    ("找不到解說步驟的動畫", "err.core_session.guide_clip"),
    ("找不到要標示的物件", "err.core_session.guide_mark"),
    ("入口與觸發區沒有變更", "msg.core_session.places_unchanged"),
    ("已更新入口與觸發區", "msg.core_session.places_updated"),
    ("入口或觸發區的編號不正確", "err.core_session.places_id"),
    ("入口或觸發區的位置必須是有限數值", "err.core_session.places_finite"),
    ("觸發區的寬、深、高要大於 0", "err.core_session.zone_size"),
    ("找不到從入口出現的物件", "err.core_session.entry_object"),
    ("正在試玩別的場景，請先停止試玩", "err.core_session.visiting"),
    ("沒有換場景的積木", "err.core_session.route_block"),
    ("換場景的積木接不上去", "err.core_session.route_place"),
    ("已改成這個場景獨立的物件", "msg.core_session.scene_unshared"),
    ("物件沒有和其他場景共用", "msg.core_session.scene_not_shared"),
    ("只能選目前以外的場景", "err.core_session.scene_not_other"),
    ("請先選取要放進場景的物件", "err.core_session.scene_place_empty"),
    ("場景名稱沒有變更", "msg.core_session.scene_name_unchanged"),
    ("已調整場景順序", "msg.core_session.scene_moved"),
    ("場景順序沒有變更", "msg.core_session.scene_order_unchanged"),
    ("開場場景沒有變更", "msg.core_session.scene_start_unchanged"),
    ("找不到這個場景", "err.core_session.scene_missing"),
    ("場景名稱不可空白", "err.core_session.scene_name_blank"),
    ("已經有同名的場景", "err.core_session.scene_name_taken"),
    ("至少要留一個場景", "err.core_session.scene_keep_one"),
    ("檔案裡的場景清單不正確", "err.core_session.scene_list_bad"),
];

/// 帶變數的訊息：(固定片段, 翻譯 key)。
pub(crate) const PATTERNS: &[(&[&str], &str)] = &[
    (&["已放進場景「", "」"], "msg.core_session.scene_placed"),
    (&["物件已經在場景「", "」裡"], "msg.core_session.scene_already_in"),
    (&["已從場景「", "」移出"], "msg.core_session.scene_removed_from"),
    (&["場景「", "」裡沒有這個物件"], "msg.core_session.scene_not_in"),
    (&["已新增場景「", "」"], "msg.core_session.scene_added"),
    (&["已複製場景「", "」"], "msg.core_session.scene_copied"),
    (&["已刪除場景「", "」"], "msg.core_session.scene_deleted"),
    (&["場景已改名為「", "」"], "msg.core_session.scene_renamed"),
    (&["開場場景改為「", "」"], "msg.core_session.scene_start_set"),
    (&["已切換到場景「", "」"], "msg.core_session.scene_switched"),
];
