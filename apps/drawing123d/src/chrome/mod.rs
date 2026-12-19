//! V16 樣式的介面外框：上方分類工具列（停留展開子工具）、右側視角控制列、右下角吸附欄位、彈出選單與截圖。
//! 版面、名稱與圖示對齊 V16 `chrome.ts`；尚未移植的工具以停用狀態保留位置。

// 邊界：catalog 定義工具清單、toolbar/menus 畫入口、actions 執行、screenshot 管擷取；
// Act 是入口與執行之間的唯一介面，新增工具先加 Act 再接兩邊。
// 型別歸位（解耦第一批）：Act 在 actions、Tool/Category 在 catalog、
// Menu/PALETTE 在 menus、截圖型別在 screenshot、ChromeState 在 state；
// 本檔只留宣告、重新匯出與版面常數，對外路徑不變。
mod actions;
mod catalog;
mod menus;
mod screenshot;
mod state;
mod toolbar;

pub(crate) use actions::Act;
pub(crate) use catalog::{face_key, prim_key};
pub(crate) use menus::Menu;
pub(crate) use screenshot::{encode_png_bytes, shot_size_valid};
pub use state::ChromeState;
pub(crate) use state::{floating_frame, group_separator};
pub(super) use screenshot::{ShotDialog, SHOT_MAX, SHOT_MIN};

pub const TOOLBAR_HEIGHT: f32 = 62.0;

/// 右側視角列距離畫面頂端的距離（與視角方塊區隔）。
pub(crate) const NAVBAR_TOP_OFFSET: f32 = 132.0;
/// 右下吸附欄位預留的高度（含外框與邊距），視角列不得延伸進此區。
const SNAP_FIELDS_RESERVE: f32 = 60.0;
/// 視窗極矮時視角列的最小可視高度（仍可捲動取得全部按鈕）。
const NAVBAR_MIN_HEIGHT: f32 = 60.0;
