//! 匯入／匯出流程的狀態：單位、分流與格式對話框，以及 STEP 解析中旗標。

use super::state::{ExportKind, StepImportDialog, UnitDialog};
use geom::LengthUnit;

pub(crate) struct ImportExportState {
    /// 匯入/匯出單位對話框（選檔前先選單位，桌面與 WASM 共用）。
    pub(crate) unit_dialog: Option<UnitDialog>,
    /// STEP 匯入分流對話框（一般／組裝）。
    pub(crate) step_import_dialog: Option<StepImportDialog>,
    /// WASM 統一匯出的格式選擇對話框（桌面版在存檔對話框下拉選）；
    /// 值為目前選的格式，同時記住上次選擇。
    pub(crate) export_format_dialog: Option<ExportKind>,
    pub(crate) last_export_kind: ExportKind,
    /// 上次選的 STL 匯入假設單位／匯出單位（預設 mm；拖放匯入也用假設單位）。
    pub(crate) stl_import_unit: LengthUnit,
    pub(crate) stl_export_unit: LengthUnit,
    /// 一般 STEP 匯入解析中（與組裝 pending 互斥，避免結果分流錯置）
    pub(crate) step_parsing: bool,
}

impl Default for ImportExportState {
    fn default() -> Self {
        Self {
            unit_dialog: None,
            step_import_dialog: None,
            export_format_dialog: None,
            last_export_kind: ExportKind::Stl,
            stl_import_unit: LengthUnit::Mm,
            stl_export_unit: LengthUnit::Mm,
            step_parsing: false,
        }
    }
}
