//! 圖紙的指令。
use crate::{Command, Session};
use doc::{Doc, Paper, SheetView};

#[derive(Clone, Debug)]
pub enum SheetEdit {
    /// 新增一張圖紙；沒給名稱就自動編號，`views` 是先放好的視圖。
    Add {
        name: Option<String>,
        paper: Paper,
        landscape: bool,
        scale_den: f64,
        title: String,
        subtitle: String,
        views: Vec<SheetView>,
    },
    /// 改圖紙的設定；沒給的維持原值。
    Update {
        id: String,
        name: Option<String>,
        paper: Option<Paper>,
        landscape: Option<bool>,
        scale_den: Option<f64>,
        title: Option<String>,
        subtitle: Option<String>,
    },
    AddView { id: String, view: SheetView },
    RemoveView { id: String, view_id: String },
    Delete { id: String },
}

fn apply(doc: &mut Doc, edit: SheetEdit) -> Result<&'static str, String> {
    use SheetEdit as E;
    Ok(match edit {
        E::Add { name, paper, landscape, scale_den, title, subtitle, views } => {
            doc.add_sheet(name.as_deref(), paper, landscape, scale_den, &title, &subtitle, views)
                .map(|_| "已新增圖紙")?
        }
        E::Update { id, name, paper, landscape, scale_den, title, subtitle } => doc
            .update_sheet(&id, name.as_deref(), paper, landscape, scale_den, title.as_deref(), subtitle.as_deref())
            .map(|()| "已更新圖紙")?,
        E::AddView { id, view } => doc.add_sheet_view(&id, view).map(|_| "已更新圖紙")?,
        E::RemoveView { id, view_id } => doc.remove_sheet_view(&id, &view_id).map(|()| "已更新圖紙")?,
        E::Delete { id } => doc.delete_sheet(&id).map(|()| "已刪除圖紙")?,
    })
}

impl Session {
    pub(crate) fn exec_sheets(&mut self, edit: SheetEdit) -> Result<String, String> {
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

/// 改的是整個場景的圖紙清單，不是群組裡的物件。
pub(crate) fn is_sheet_command(cmd: &Command) -> bool {
    matches!(cmd, Command::Sheet(_))
}

#[cfg(test)]
#[path = "sheets_tests.rs"]
mod tests;
