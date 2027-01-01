//! 存檔的剖面（CI 定位暫時簡化）。

use super::op::Op;
use crate::{ApiError, Kernel};
use doc::Doc;
use serde_json::Value;
use session::Session;

pub(super) fn is_section_op(op: &Op) -> bool {
    matches!(op, Op::AddSection { .. } | Op::EditSection { .. })
}

pub fn sections_json(_doc: &Doc) -> Value {
    Value::Array(Vec::new())
}

pub(super) fn apply(_session: &mut Session, _kernel: &mut Kernel, _op: &Op) -> Result<String, ApiError> {
    Ok(String::new())
}
