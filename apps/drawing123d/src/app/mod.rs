//! App 模組：狀態（state）與依領域分檔的 impl App。
//! main.rs 只留進入點與組裝；外部路徑 crate::App 等由 main.rs 重新匯出保持不變。

mod feature;
mod files;
mod floating_panels;
mod material_window;
mod overlays;
mod render;
mod settings;
mod sketch_toolbar;
mod state;
mod update;
mod viewport_panel;
mod worker;
#[cfg(test)]
mod tests;

pub(crate) use settings::{
    bool_op_label, load_saved_bg, load_saved_env, load_saved_exposure, load_saved_lang,
    load_saved_ssao, load_saved_unit, load_setting, save_bg, save_env, save_exposure,
    save_lang, save_setting, save_ssao, save_unit,
};
pub(crate) use state::{App, ExportKind, HoverSub, PickFilter, SubSelection};
