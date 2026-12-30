//! 場景清單的指令：新增、複製、刪除、改名、排序、設開場、切換。
use crate::{Command, Session};

impl Session {
    pub(crate) fn exec_scenes(&mut self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::AddScene { name, copy_of, share } => self.scene_add(name.as_deref(), copy_of.as_deref(), share),
            Command::SetInScene { ids, scene, on } => self.set_in_scene(&ids, &scene, on),
            Command::UnshareModels { ids } => {
                let changed = self.scene_edit(|doc| Ok(doc.unshare_models(&ids)))?;
                Ok(if changed { "已改成這個場景獨立的物件" } else { "物件沒有和其他場景共用" }.into())
            }
            Command::DeleteScene { id } => {
                let name = self.scene_label(&id);
                self.scene_edit(|doc| doc.delete_scene(&id).map(|()| true))?;
                Ok(format!("已刪除場景「{name}」"))
            }
            Command::RenameScene { id, name } => {
                let changed = self.scene_edit(|doc| doc.rename_scene(&id, &name))?;
                Ok(if changed {
                    format!("場景已改名為「{}」", self.scene_label(&id))
                } else {
                    "場景名稱沒有變更".into()
                })
            }
            Command::MoveScene { id, to } => {
                let changed = self.scene_edit(|doc| doc.move_scene(&id, to))?;
                Ok(if changed { "已調整場景順序" } else { "場景順序沒有變更" }.into())
            }
            Command::SetStartScene { id } => {
                let changed = self.scene_edit(|doc| doc.set_start_scene(&id))?;
                Ok(if changed {
                    format!("開場場景改為「{}」", self.scene_label(&id))
                } else {
                    "開場場景沒有變更".into()
                })
            }
            Command::SwitchScene { id } => {
                if self.doc.switch_scene(&id)? {
                    self.selection.clear();
                }
                Ok(format!("已切換到場景「{}」", self.scene_label(&id)))
            }
            _ => unreachable!("exec_scenes 只接受分派給它的指令"),
        }
    }

    fn scene_label(&self, id: &str) -> String {
        self.doc.scenes().get(id).map(|s| s.label().to_owned()).unwrap_or_default()
    }

    /// 有改變才留一筆復原；換了場景就清掉選取，留著會指到別的場景的物件。
    fn scene_edit(&mut self, edit: impl FnOnce(&mut doc::Doc) -> Result<bool, String>) -> Result<bool, String> {
        let prev = self.doc.to_data();
        let changed = edit(&mut self.doc)?;
        if changed {
            if prev.scenes.active() != self.doc.scenes().active() {
                self.selection.clear();
            }
            self.history.push(&prev);
            self.dirty = true;
        }
        Ok(changed)
    }

    fn set_in_scene(&mut self, ids: &[String], scene: &str, on: bool) -> Result<String, String> {
        let changed = self.scene_edit(|doc| match on {
            true => doc.place_in_scene(ids, scene),
            false => doc.remove_from_scene(ids, scene),
        })?;
        let label = self.scene_label(scene);
        Ok(match (on, changed) {
            (true, true) => format!("已放進場景「{label}」"),
            (true, false) => format!("物件已經在場景「{label}」裡"),
            (false, true) => format!("已從場景「{label}」移出"),
            (false, false) => format!("場景「{label}」裡沒有這個物件"),
        })
    }

    fn scene_add(&mut self, name: Option<&str>, copy_of: Option<&str>, share: bool) -> Result<String, String> {
        self.scene_edit(|doc| doc.add_scene(name, copy_of, share).map(|_| true))?;
        let label = self.scene_label(self.doc.scenes().active());
        Ok(if copy_of.is_some() { format!("已複製場景「{label}」") } else { format!("已新增場景「{label}」") })
    }
}
