//! 樓層的指令。
use crate::{Command, Session};
use doc::Doc;

#[derive(Clone, Debug)]
pub enum StoreyEdit {
    /// 疊在最上面，或往下加一層；沒給名稱就自動編號。
    Add { name: Option<String>, h: f64, below: bool },
    /// 整層複製到正上方。
    Copy { id: String },
    Rename { id: String, name: String },
    Height { id: String, h: f64 },
    Hide { id: String, hidden: bool },
    /// 只顯示一層；`None` 是全部顯示。
    Only { id: Option<String> },
    /// 正在畫的樓層；`None` 是不分樓層。
    Activate { id: Option<String> },
    Delete { id: String },
    Assign { ids: Vec<String>, id: Option<String> },
}

fn apply(doc: &mut Doc, edit: StoreyEdit) -> Result<(&'static str, Option<Vec<String>>), String> {
    use StoreyEdit as E;
    let msg = match edit {
        E::Add { name, h, below } => doc.add_storey(name.as_deref(), h, below).map(|_| "已新增樓層")?,
        E::Copy { id } => {
            let (_, made) = doc.copy_storey(&id)?;
            return Ok(("已把整層複製到上面一層", Some(made)));
        }
        E::Rename { id, name } => doc.rename_storey(&id, &name).map(|()| "已更新樓層")?,
        E::Height { id, h } => doc.set_storey_height(&id, h).map(|()| "已更新樓層高度，上面的樓層跟著移動")?,
        E::Hide { id, hidden } => {
            doc.set_storey_hidden(&id, hidden)?;
            if hidden { "已關閉樓層的顯示" } else { "已打開樓層的顯示" }
        }
        E::Only { id } => {
            doc.show_storey(id.as_deref())?;
            if id.is_some() { "只顯示這一層" } else { "已顯示全部樓層" }
        }
        E::Activate { id } => {
            doc.set_active_storey(id.as_deref())?;
            if id.is_some() { "已切換樓層，新物件會放在這一層" } else { "已回到不分樓層，新物件放在地面" }
        }
        E::Delete { id } => doc.delete_storey(&id).map(|()| "已刪除樓層，物件併到相鄰的樓層")?,
        E::Assign { ids, id } => {
            doc.assign_storey(&ids, id.as_deref())?;
            if id.is_some() { "已更新物件的樓層" } else { "已拿掉物件的樓層" }
        }
    };
    Ok((msg, None))
}

impl Session {
    pub(crate) fn exec_storeys(&mut self, edit: StoreyEdit) -> Result<String, String> {
        if self.editing_part() {
            return Err("正在編輯零件，請先完成或取消零件編輯".into());
        }
        let mut next = self.doc.clone();
        let (msg, made) = apply(&mut next, edit)?;
        self.history.push(&self.doc.to_data());
        self.doc = next;
        if let Some(made) = made {
            self.selection = made;
        }
        let doc = &self.doc;
        self.selection.retain(|id| doc.get(id).is_some_and(|n| !n.hidden()));
        self.dirty = true;
        Ok(msg.into())
    }
}

/// 改的是整個樓層，不是群組裡的物件。
pub(crate) fn is_storey_command(cmd: &Command) -> bool {
    matches!(cmd, Command::Storey(_))
}

#[cfg(test)]
#[path = "storeys_tests.rs"]
mod tests;
