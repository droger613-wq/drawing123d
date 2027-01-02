//! 指令執行：execute 守門後依領域分派到各子模組的 exec_* 方法，
//! arm 內容與原單一 match 逐字相同（Undo/Redo 留在 execute）。

//! 各 exec_* 方法內的 match arm 與原 execute 單一 match 逐字相同：
//! arm 內的 return 直接回傳該指令結果，history.push 與 dirty 由
//! 各 arm 自行負責，單筆 Undo 交易邊界就在 arm 內，不要抽共用前置。
pub(crate) mod assembly;
pub(crate) mod build;
pub(crate) mod extrude_lines;
pub(crate) mod face_sketch;
pub(crate) mod feature;
pub(crate) mod figure;
pub(crate) mod helpers;
pub(crate) mod holes;
pub(crate) mod interact;
pub(crate) mod io;
pub(crate) mod library;
pub(crate) mod marks;
pub(crate) mod sections;
pub(crate) mod sheets;
pub(crate) mod storeys;
pub(crate) mod open;
pub(crate) mod modeling;
pub(crate) mod scenes;
pub(crate) mod sketch;
