//! 存檔的剖面。用名稱或 id 指定；軸向寫 x、y、z（同 `section` 查詢）。

use super::check::run_checked;
use super::op::Op;
use crate::{ApiError, Code, Kernel};
use doc::Doc;
use serde_json::{Value, json};
use session::{Command, SectionEdit as Edit, Session};

pub(super) fn is_section_op(op: &Op) -> bool {
    matches!(op, Op::AddSection { .. } | Op::EditSection { .. })
}

/// `info` 的 `sections`，依建立順序。
pub fn sections_json(doc: &Doc) -> Value {
    doc.sections()
        .iter()
        .map(|s| json!({ "id": s.id, "name": s.name, "axis": ["x", "y", "z"][s.axis], "offset": s.offset }))
        .collect()
}

fn find(doc: &Doc, key: &str) -> Result<String, ApiError> {
    let key = key.trim();
    let hit = doc.sections().iter().find(|s| s.id == key || s.name == key);
    hit.map(|s| s.id.clone())
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到剖面：{key}")).with_hint("先用 info 查 sections"))
}

fn axis(name: &str) -> Result<usize, ApiError> {
    match name.trim().to_ascii_lowercase().as_str() {
        "x" => Ok(0),
        "y" => Ok(1),
        "z" => Ok(2),
        _ => Err(ApiError::new(Code::Schema, "axis 只能是 x、y、z").with_field("axis")),
    }
}

fn edit(_doc: &Doc, _op: &Op) -> Result<Vec<Edit>, ApiError> {
    Ok(Vec::new())
}

pub(super) fn apply(session: &mut Session, _kernel: &mut Kernel, op: &Op) -> Result<String, ApiError> {
    let _ = edit(&session.doc, op)?;
    Ok(String::new())
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
