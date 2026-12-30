//! 編輯場景狀態：零件編輯與共用孔草圖編輯期間，原文件與其歷程／
//! 選取／剪貼簿收在這裡，完成或取消時原樣還原。
use doc::{Doc, History, SceneNode};
use crate::Session;

/// 零件編輯進行中的狀態：編輯場景是 `Session::doc` 本身（只有一顆
/// 一般實體），原文件與其歷程／選取／剪貼簿收在這裡，完成或取消時
/// 原樣還原。所以編輯期間原文件的 Instance、孔、零件庫都不會被動到，
/// 取消不留殘留；存回時才對原文件做一筆可 Undo 的幾何更新。
// saved_* 欄位為 pub(crate)：exec/ 的 Begin/Save arm 要建構與讀取，
// 但不屬於公開 API，crate 外不應直接碰編輯場景的保存狀態。
pub struct PartEditState {
    pub part_id: String,
    pub part_name: String,
    pub(crate) saved_doc: Doc,
    pub(crate) saved_history: History,
    pub(crate) saved_selection: Vec<String>,
    pub(crate) saved_dirty: bool,
    pub(crate) saved_clipboard: Vec<SceneNode>,
    pub(crate) saved_paste_count: u32,
}

/// 共用孔草圖編輯進行中的狀態：編輯場景是 `Session::doc` 本身（只有
/// 一張草圖，圖元＋約束是定義外型的複本），原文件與其歷程／選取／
/// 剪貼簿收在這裡，完成或取消時原樣還原（比照 `PartEditState`）。
pub struct SharedHoleEditState {
    pub shared_id: String,
    pub shared_name: String,
    pub sketch_id: String,
    pub(crate) saved_doc: Doc,
    pub(crate) saved_history: History,
    pub(crate) saved_selection: Vec<String>,
    pub(crate) saved_dirty: bool,
    pub(crate) saved_clipboard: Vec<SceneNode>,
    pub(crate) saved_paste_count: u32,
}


impl Session {
    /// 檔案的場景清單。編輯零件或共用孔時 `doc` 是暫時的編輯場景，仍回傳原文件的。
    pub fn scenes(&self) -> &doc::SceneSet {
        let part = self.part_edit.as_ref().map(|e| &e.saved_doc);
        let shared = self.shared_hole_edit.as_ref().map(|e| &e.saved_doc);
        part.or(shared).unwrap_or(&self.doc).scenes()
    }

    /// 零件編輯進行中時回傳 `(part_id, 零件名稱)`，否則 `None`。UI 橫幅用。
    pub fn part_editing(&self) -> Option<(&str, &str)> {
        self.part_edit
            .as_ref()
            .map(|e| (e.part_id.as_str(), e.part_name.as_str()))
    }

    /// 結束零件編輯並還原原文件狀態，回傳收起來的編輯狀態。
    /// 呼叫端負責在還原後決定要不要對原文件做更新（存回）或直接丟棄（取消）。
    pub(crate) fn end_part_edit(&mut self) -> Option<PartEditState> {
        let mut state = self.part_edit.take()?;
        self.doc = std::mem::replace(&mut state.saved_doc, Doc::default());
        self.history = std::mem::replace(&mut state.saved_history, History::default());
        self.selection = std::mem::take(&mut state.saved_selection);
        self.dirty = state.saved_dirty;
        self.clipboard = std::mem::take(&mut state.saved_clipboard);
        self.paste_count = state.saved_paste_count;
        Some(state)
    }

    /// 共用孔草圖編輯進行中時回傳 `(shared_id, 共用孔名稱)`，否則 `None`。UI 橫幅用。
    pub fn shared_hole_editing(&self) -> Option<(&str, &str)> {
        self.shared_hole_edit
            .as_ref()
            .map(|e| (e.shared_id.as_str(), e.shared_name.as_str()))
    }

    /// 結束共用孔草圖編輯並還原原文件狀態，回傳收起來的編輯狀態。
    pub(crate) fn end_shared_hole_edit(&mut self) -> Option<SharedHoleEditState> {
        let mut state = self.shared_hole_edit.take()?;
        self.doc = std::mem::replace(&mut state.saved_doc, Doc::default());
        self.history = std::mem::replace(&mut state.saved_history, History::default());
        self.selection = std::mem::take(&mut state.saved_selection);
        self.dirty = state.saved_dirty;
        self.clipboard = std::mem::take(&mut state.saved_clipboard);
        self.paste_count = state.saved_paste_count;
        Some(state)
    }
}
