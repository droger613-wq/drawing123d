//! 樓層。用名稱或 id 指定。

use super::check::{require_node, run_checked};
use super::op::Op;
use crate::{ApiError, Code, Kernel};
use doc::Doc;
use serde_json::{Value, json};
use session::{Command, Session, StoreyEdit as Edit};

const HEIGHT: f64 = 3000.0;

pub(super) fn is_storey_op(op: &Op) -> bool {
    matches!(op, Op::AddStorey { .. } | Op::EditStorey { .. } | Op::SetStorey { .. })
}

/// `info` 的 `storeys`，由下往上。
pub fn storeys_json(doc: &Doc) -> Value {
    let all = doc.storeys();
    let active = all.active().map(|s| &s.id);
    let one = |(i, s): (usize, &doc::Storey)| {
        json!({
            "id": s.id, "name": s.name, "z": all.floor(i), "height": s.h, "hidden": s.hidden, "active": Some(&s.id) == active,
        })
    };
    all.list().iter().enumerate().map(one).collect()
}

fn find(doc: &Doc, key: &str) -> Result<String, ApiError> {
    let key = key.trim();
    let hit = doc.storeys().list().iter().find(|s| s.id == key || s.name == key);
    hit.map(|s| s.id.clone())
        .ok_or_else(|| ApiError::new(Code::NotFound, format!("找不到樓層：{key}")).with_hint("先用 info 查 storeys"))
}

fn add(doc: &Doc, op: &Op) -> Result<Edit, ApiError> {
    let Op::AddStorey { name, height, below, copy_of } = op else { unreachable!("分派已確認") };
    match copy_of {
        Some(_) if name.is_some() || height.is_some() || *below => {
            Err(ApiError::new(Code::Schema, "copy_of 要單獨用"))
        }
        Some(from) => Ok(Edit::Copy { id: find(doc, from)? }),
        None => Ok(Edit::Add { name: name.clone(), h: height.unwrap_or(HEIGHT), below: *below }),
    }
}

fn edits(doc: &Doc, op: &Op) -> Result<Vec<Edit>, ApiError> {
    let Op::EditStorey { storey, name, height, hidden, delete } = op else { unreachable!("分派已確認") };
    let id = find(doc, storey)?;
    if *delete == (name.is_some() || height.is_some() || hidden.is_some()) {
        let what = "name、height、hidden 至少給一個；delete 要單獨用";
        return Err(ApiError::new(Code::Schema, what));
    }
    if *delete {
        return Ok(vec![Edit::Delete { id }]);
    }
    let name = name.clone().map(|name| Edit::Rename { id: id.clone(), name });
    let height = height.map(|h| Edit::Height { id: id.clone(), h });
    let hidden = hidden.map(|hidden| Edit::Hide { id: id.clone(), hidden });
    Ok([name, height, hidden].into_iter().flatten().collect())
}

pub(super) fn apply(session: &mut Session, kernel: &mut Kernel, op: &Op) -> Result<String, ApiError> {
    let doc = &session.doc;
    let todo = match op {
        Op::AddStorey { .. } => vec![add(doc, op)?],
        Op::EditStorey { .. } => edits(doc, op)?,
        Op::SetStorey { storey, ids } => {
            let id = storey.as_deref().map(|s| find(doc, s)).transpose()?;
            ids.iter().try_for_each(|id| require_node(doc, id).map(|_| ()))?;
            vec![if ids.is_empty() { Edit::Activate { id } } else { Edit::Assign { ids: ids.clone(), id } }]
        }
        _ => unreachable!("分派已確認"),
    };
    let mut msg = String::new();
    for edit in todo {
        msg = run_checked(session, kernel, Command::Storey(edit))?;
    }
    Ok(msg)
}

#[cfg(test)]
#[path = "storeys_tests.rs"]
mod tests;
