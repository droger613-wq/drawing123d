//! 指令執行：execute 守門後依領域分派到各子模組的 exec_* 方法，
//! arm 內容與原單一 match 逐字相同（Undo/Redo 留在 execute）。

pub(crate) mod assembly;
pub(crate) mod feature;
pub(crate) mod helpers;
pub(crate) mod holes;
pub(crate) mod io;
pub(crate) mod library;
pub(crate) mod modeling;
pub(crate) mod sketch;
