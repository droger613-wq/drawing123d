//! 互動積木：讀寫 Blockly 的 JSON（舊的 XML 只讀）、檢查內容、轉成 JavaScript。
//!
//! 積木的種類定義在 `assets/blocks.json`，也是真 Blockly 用的同一份定義。

mod catalog;
mod check;
mod definitions;
mod edit;
mod exchange;
mod foreign;
mod functions;
mod js;
mod json;
mod model;
mod xml;

pub use catalog::{BlockDef, Category, FieldDef, FieldKind, InputDef, InputKind, REFS, Shape, catalog, def, inputs_of};
pub use check::{Issue, IssueKind, References, check};
pub use definitions::{definitions, option_key};
pub use edit::{Place, fits, position};
pub use exchange::Names;
pub use foreign::{restore_unknown, wrap_unknown};
pub use functions::{Function, is_call};
pub use js::generate;
pub use model::{Block, Input, LoadError, Stack, Variable, Workspace};
