//! 牆、樓板與門窗的訊息；用法和 `core_msg.rs` 的整句表相同。

/// 整句固定的訊息：(中文原文, 翻譯 key)。
pub(crate) const EXACT: &[(&str, &str)] = &[
    ("已建立建築元件", "msg.core_session.build_added"),
    ("已更新建築元件", "msg.core_session.build_updated"),
    ("已在牆上放好門窗", "msg.core_session.opening_added"),
    ("已更新門窗", "msg.core_session.opening_updated"),
    ("已把線變成牆", "msg.core_session.walls_built"),
    ("已把封閉的範圍變成樓板", "msg.core_session.slabs_built"),
    ("建築元件的尺寸至少要 1 mm", "err.core_session.build_size"),
    ("樓板要有封閉的範圍", "err.core_session.slab_area"),
    ("沒有可以做成牆的線", "err.core_session.wall_lines"),
    ("牆和樓板不能互換", "err.core_session.build_kind"),
    ("牆太厚或路徑太短，轉角接不起來", "err.core_session.wall_corner"),
    ("牆的路徑不能原路折返", "err.core_session.wall_back"),
    ("牆的路徑不能和自己交叉", "err.core_session.wall_cross"),
    ("牆的路徑有重複的點", "err.core_session.wall_same"),
    ("牆的路徑至少要有兩個點，封閉的要三個", "err.core_session.wall_points"),
    ("門窗的位置不是有效的數值", "err.core_session.opening_finite"),
    ("門窗的寬和高至少要 200 mm", "err.core_session.opening_size"),
    ("找不到這一段牆", "err.core_session.wall_segment"),
    ("這個物件不是門窗", "err.core_session.not_opening"),
    ("這個物件的形狀已經不是由牆或樓板的參數決定", "err.core_session.build_reshaped"),
    ("這段牆放不下這個尺寸的門窗", "err.core_session.opening_room"),
    ("門窗要放在牆上；這個物件不是牆，或形狀已經改過", "err.core_session.opening_wall"),
];
