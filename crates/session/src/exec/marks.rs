//! 標記與鎖定的指令，以及「鎖住的物件不能改」的檢查。
use crate::{Command, Session};
use doc::Doc;

pub(crate) fn is_mark_command(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::AddTag { .. } |
        Command::RenameTag { .. } |
        Command::DeleteTag { .. } |
        Command::SetTagHidden { .. } |
        Command::AssignTag { .. } |
        Command::SetLocked { .. }
    )
}

/// 換掉整份文件的指令；鎖住的物件收起來而不是被改。
fn replaces_doc(cmd: &Command) -> bool {
    crate::is_scene_command(cmd)
        || matches!(
            cmd,
            Command::Undo | Command::Redo | Command::NewDoc | Command::BeginPartEdit { .. } | Command::BeginSharedHoleEdit { .. }
        )
}

fn locked_error(name: &str) -> String {
    format!("「{name}」已鎖定，請先解除鎖定")
}

impl Session {
    /// 先在複本上做一次：鎖住的物件被移動、修改或刪除就不執行。
    pub(crate) fn guard_locked(&self, cmd: &Command) -> Result<(), String> {
        if is_mark_command(cmd) || replaces_doc(cmd) || super::open::is_open_command(cmd) || self.editing_part() {
            return Ok(());
        }
        let locked = self.doc.locked_nodes();
        if locked.is_empty() {
            return Ok(());
        }
        let mut staging = self.rehearsal();
        // 本來就會失敗的指令，留給正式執行回報原因
        if staging.run(cmd.clone()).is_err() {
            return Ok(());
        }
        match locked.iter().find(|n| !n.same_in(&staging.doc)) {
            Some(n) => Err(locked_error(n.name())),
            None => Ok(()),
        }
    }

    /// 要先算很久的工作（布林）在開始前就檢查。
    pub fn refuse_locked(&self, ids: &[String]) -> Result<(), String> {
        match ids.iter().find(|id| self.doc.is_locked(id)) {
            Some(id) => Err(locked_error(self.doc.find(id).map_or("", |n| n.name()))),
            None => Ok(()),
        }
    }

    pub(crate) fn exec_marks(&mut self, cmd: Command) -> Result<String, String> {
        if self.editing_part() {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        match cmd {
            Command::AddTag { name, ids } => self.mark_edit("已新增標記", |doc| {
                let tag = doc.add_tag(&name)?;
                doc.assign_tag(&ids, Some(&tag))
            }),
            Command::RenameTag { id, name } => self.mark_edit("已更新標記", |doc| doc.rename_tag(&id, &name)),
            Command::DeleteTag { id } => self.mark_edit("已刪除標記，物件都還在", |doc| doc.delete_tag(&id)),
            Command::SetTagHidden { id, hidden } => {
                let msg = if hidden { "已關閉標記的顯示" } else { "已打開標記的顯示" };
                self.mark_edit(msg, |doc| doc.set_tag_hidden(&id, hidden))
            }
            Command::AssignTag { ids, tag } => {
                let msg = if tag.is_some() { "已更新物件的標記" } else { "已拿掉物件的標記" };
                self.mark_edit(msg, |doc| doc.assign_tag(&ids, tag.as_deref()))
            }
            Command::SetLocked { ids, locked } => {
                let msg = if locked { "已鎖定選取物體" } else { "已解除鎖定" };
                self.mark_edit(msg, |doc| doc.set_locked(&ids, locked))
            }
            _ => unreachable!("exec_marks 只接受分派給它的指令"),
        }
    }

    fn mark_edit(&mut self, msg: &str, edit: impl FnOnce(&mut Doc) -> Result<(), String>) -> Result<String, String> {
        let mut next = self.doc.clone();
        edit(&mut next)?;
        self.history.push(&self.doc.to_data());
        self.doc = next;
        // 關掉的標記上的物件看不到，不留在選取裡
        let doc = &self.doc;
        self.selection.retain(|id| doc.get(id).is_some_and(|n| !n.hidden()));
        self.dirty = true;
        Ok(msg.into())
    }
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
