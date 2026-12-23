//! 材質狀態：選擇器、個人材質庫、即時預覽、貼圖快取與本地化材質名稱。

use crate::material_library::MaterialLibraryState;
use geom::MaterialSpec;
use std::collections::HashMap;
use ui_kit::material_ui::{MaterialNames, MaterialPickerState};

#[derive(Default)]
pub(crate) struct MaterialState {
    pub(crate) picker: MaterialPickerState,
    /// 個人材質庫（0.31.0）。
    pub(crate) library: MaterialLibraryState,
    /// 顏料桶沾的材質；`None` 用選擇器目前的材質與顏色。
    pub(crate) brush: Option<super::brush_tools::BrushSource>,
    pub(crate) live_preview: Option<(Vec<String>, MaterialSpec, String)>,
    /// 已解碼材質貼圖快取（0.3 階段 C）：key → 槽位組，build 時查表。
    pub(crate) tex_cache:
        std::cell::RefCell<HashMap<String, std::sync::Arc<(String, geom::texture::TextureSlots)>>>,
    pub(crate) names: MaterialNames,
    pub(crate) names_lang: String,
}
