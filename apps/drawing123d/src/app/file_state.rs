//! 目前檔案與未存提示流程的狀態：路徑、各對話框、存檔後續動作與關閉確認。

use crate::project_files::{DocumentAction, SaveNameDialog, UnsavedPrompt};
use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct FileState {
    pub(crate) current_file: Option<PathBuf>,
    pub(crate) unsaved_prompt: Option<UnsavedPrompt>,
    /// WASM 命名對話框（不支援 showSaveFilePicker 時先命名再下載）
    pub(crate) save_name_dialog: Option<SaveNameDialog>,
    /// WASM 未存提示存檔完成後要接著做的動作（存檔是非同步的）
    #[allow(dead_code)]
    pub(crate) pending_after_save: Option<DocumentAction>,
    pub(crate) close_confirmed: bool,
}
