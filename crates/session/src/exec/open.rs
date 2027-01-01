//! 打開群組編輯：進出群組，以及哪些指令要先合起群組。
use crate::exec::marks::is_mark_command;
use crate::exec::sections::is_section_command;
use crate::exec::storeys::is_storey_command;
use crate::{Command, Session, is_interact_command, is_scene_command};
use doc::DocData;

pub(crate) fn is_open_command(cmd: &Command) -> bool {
    matches!(cmd, Command::OpenGroup { .. } | Command::CloseGroup { .. })
}

/// 會用到整個場景、或要指到群組本身的指令：先合起群組再做。
pub(crate) fn needs_closed(cmd: &Command) -> bool {
    let whole = matches!(
        cmd,
        Command::NewDoc |
        Command::BeginPartEdit { .. } |
        Command::BeginSharedHoleEdit { .. } |
        Command::SetExplode { .. } |
        Command::SetExplodeObjects { .. } |
        Command::SetExplodeOverride { .. } |
        Command::UpsertAnimClip { .. } |
        Command::DeleteAnimClip { .. } |
        Command::MoveAnimClip { .. } |
        Command::ApplyAnimPose { .. } |
        Command::SetPhysics { .. }
    );
    // 選取物件的標記與鎖定在群組裡也能改；整類的開關與刪除會影響群組本身
    let marks_only = matches!(cmd, Command::AddTag { .. } | Command::AssignTag { .. } | Command::SetLocked { .. });
    whole || is_storey_command(cmd) || is_section_command(cmd) || is_scene_command(cmd) || is_interact_command(cmd) || (is_mark_command(cmd) && !marks_only)
}

impl Session {
    pub(crate) fn exec_open(&mut self, cmd: Command) -> Result<String, String> {
        if self.editing_part() {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        match cmd {
            Command::OpenGroup { id } => {
                self.doc.open_group(&id)?;
                self.selection.clear();
                Ok("已打開群組，可以直接編輯裡面的物件".into())
            }
            Command::CloseGroup { all } => {
                if !self.doc.group_open() {
                    return Err("沒有打開中的群組".into());
                }
                let mut id = self.doc.close_group();
                while all && self.doc.group_open() {
                    id = self.doc.close_group();
                }
                self.selection = id.into_iter().collect();
                Ok("已完成群組編輯".into())
            }
            _ => unreachable!("exec_open 只接受分派給它的指令"),
        }
    }

    /// 復原與重做之後留在原來打開的群組裡；那個群組不在了就停在外層。
    pub(crate) fn load_keeping_open(&mut self, data: DocData) {
        let path = self.doc.open_path();
        self.doc.load_data(data);
        for (id, _) in path {
            if self.doc.open_group(&id).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
