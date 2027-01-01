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
        .map(|s| {
            let axis = ["x", "y", "z"][s.axis];
            json!({ "id": s.id, "name": s.name, "axis": axis, "offset": s.offset })
        })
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

fn edit(doc: &Doc, op: &Op) -> Result<Vec<Edit>, ApiError> {
    match op {
        Op::AddSection { name, axis: ax, offset } => {
            let ax = match ax {
                Some(a) => axis(a)?,
                None => 2,
            };
            Ok(vec![Edit::Add { name: name.clone(), axis: ax, offset: offset.as_ref().copied().unwrap_or(0.0) }])
        }
        Op::EditSection { section, name, axis: ax, offset, delete } => {
            let id = find(doc, section)?;
            if *delete == (name.is_some() || ax.is_some() || offset.is_some()) {
                let what = "name、axis、offset 至少給一個；delete 要單獨用";
                return Err(ApiError::new(Code::Schema, what));
            }
            if *delete {
                return Ok(vec![Edit::Delete { id }]);
            }
            let mut todo = Vec::new();
            if let Some(name) = name {
                todo.push(Edit::Rename { id: id.clone(), name: name.clone() });
            }
            if ax.is_some() || offset.is_some() {
                let ax = match ax {
                    Some(a) => Some(axis(a)?),
                    None => None,
                };
                todo.push(Edit::Update { id, axis: ax, offset: offset.as_ref().copied() });
            }
            Ok(todo)
        }
        _ => unreachable!("分派已確認"),
    }
}

pub(super) fn apply(session: &mut Session, kernel: &mut Kernel, op: &Op) -> Result<String, ApiError> {
    let mut msg = String::new();
    for e in edit(&session.doc, op)? {
        msg = run_checked(session, kernel, Command::Section(e))?;
    }
    Ok(msg)
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
