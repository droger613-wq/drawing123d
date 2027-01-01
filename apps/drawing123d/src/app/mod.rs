//! App 模組：狀態（state）與依領域分檔的 impl App。
//! main.rs 只留進入點與組裝；外部路徑 crate::App 等由 main.rs 重新匯出保持不變。
//! 各檔檔頭 import 只留該檔實際用到的名稱：import 清單就是相依邊界，
//! 不要再貼整包 root import，否則 warning 噪音會掩蓋真正的未用相依。
//! session 欄位只在 app 模組內可見：外部模組讀文件/選取走 App 介面、
//! 改文件走 exec() 送 Command，Undo 邊界才不會被繞過。
//! i18n/status/unit 欄位同理只在 app 模組內可見：外部取字走 tr/lang、
//! 狀態列走 set_ok/set_err、單位走 unit/unit_rev，中英文字與單位
//! 顯示只有一個入口，邊界由編譯器強制。
//! chrome_ui 是 chrome 的 adapter：組 ChromeCtx 並在段落接縫
//! 執行出口，chrome 模組本身不碰 App 其他欄位。
//! input_ui 同理是 input 的 adapter：拖拉接管順序（NURBS／縮放／
//! 草圖／場景）與面吸附分段在 adapter 編排，判斷在 input。
//! dock_ui 是 dock 雜項組（dock／face_snap／import2d／project_files）
//! 的 adapter；arrange_ui 是 arrange／pattern／resize 的 adapter；display 是
//! 顯示資料純函式（外框、拾取目標），App 與 context 共用。

mod anim_bar_ui;
mod anim_ui;
mod arrange_ui;
mod blocks_exchange;
mod blocks_pad_ui;
mod blocks_play;
mod blocks_spawn;
mod blocks_travel;
mod blocks_ui;
mod brush_tools;
#[cfg(test)]
mod arch_flow_tests;
mod chrome_ui;
mod copy_series;
mod cut_through;
mod deviation_ui;
mod dock_ui;
pub(crate) mod display;
pub(crate) mod extrude_lines;
mod face_paint;
mod face_sketch;
mod feature;
mod file_state;
mod files;
mod floating_panels;
mod import_export_state;
mod input_ui;
mod figure_motion_ui;
mod figure_rig_ui;
mod figure_show_ui;
mod figure_ui;
pub(crate) mod group_ui;
mod guide_act_ui;
mod guide_film_ui;
mod guide_sound_ui;
mod guide_ui;
mod guide_watch_ui;
mod interact_camera_ui;
mod interact_contact_ui;
mod interact_record_ui;
mod interact_track_ui;
mod interact_ui;
mod marks_ui;
mod storeys_ui;
pub(crate) mod build_stand_ui;
pub(crate) mod build_ui;
mod components_ui;
mod material_window;
mod overlays;
mod root_domains_ui;
mod render;
mod resize_commit;
mod places_ui;
mod scenes_ui;
mod schedule_ui;
mod settings;
mod skp_import;
mod sketch_toolbar;
mod anim_output_state;
mod snap_state;
mod material_state;
mod physics_export;
mod profile;
mod state;
mod tray_ui;
mod update;
pub(crate) mod view_settings;
mod viewport_panel;
mod worker;
#[cfg(test)]
mod tests;

pub(crate) use anim_bar_ui::anim_tile;
pub(crate) use profile::UiProfile;
pub(crate) use scenes_ui::{active_scene_name, export_scene_note};
pub(crate) use tray_ui::TraySection;
pub(crate) use settings::{
    bool_op_label, load_saved_bg, load_saved_env, load_saved_exposure, load_saved_lang,
    load_saved_ssao, load_setting, save_bg, save_env, save_exposure,
    save_setting, save_ssao,
};
pub(crate) use state::{App, ExportKind, HoverSub, PickFilter, SessionSnapshot, SubSelection};
