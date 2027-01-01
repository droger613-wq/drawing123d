//! 存檔剖面的指令。
use crate::{Command, Session};
use doc::Doc;

#[derive(Clone, Debug)]
pub enum SectionEdit {
    /// 儲存一個剖面；沒給名稱就自動編號。
    Add { name: Option<String>, axis: usize, offset: f64 },
    Rename { id: String, name: String },
    /// 改軸向或位置；沒給的維持原值。
    Update { id: String, axis: Option<usize>, offset: Option<f64> },
    Delete { id: String },
}

fn apply(doc: &mut Doc, edit: SectionEdit) -> Result<&'static str, String> {
    use SectionEdit as E;
    Ok(match edit {
        E::Add { name, axis, offset } => doc.add_section(name.as_deref(), axis, offset).map(|_| "已儲存剖面")?,
        E::Rename { id, name } => doc.rename_section(&id, &name).map(|()| "已更新剖面")?,
        E::Update { id, axis, offset } => doc.update_section(&id, axis, offset).map(|()| "已更新剖面")?,
        E::Delete { id } => doc.delete_section(&id).map(|()| "已刪除剖面")?,
    })
}

impl Session {
    pub(crate) fn exec_sections(&mut self, edit: SectionEdit) -> Result<String, String> {
        if self.editing_part() {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        let mut next = self.doc.clone();
        let msg = apply(&mut next, edit)?;
        self.history.push(&self.doc.to_data());
        self.doc = next;
        self.dirty = true;
        Ok(msg.into())
    }
}

/// 改的是整個場景的剖面清單，不是群組裡的物件。
pub(crate) fn is_section_command(cmd: &Command) -> bool {
    matches!(cmd, Command::Section(_))
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
