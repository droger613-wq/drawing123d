//! 標記清單（物件樹上方）與選取物件的標記、鎖定（屬性面板）。

use eframe::egui::{self, Button, CollapsingHeader, ComboBox, RichText, TextEdit, Ui, vec2};
use doc::{SceneNode, Tag};
use session::Command;

use super::state::App;

/// 手機上也按得到的高度。
const ROW: f32 = 28.0;

/// 正在打的名稱；標記清單變了就重讀。
#[derive(Default)]
pub(super) struct TagsEdit {
    seen: Vec<Tag>,
    names: Vec<String>,
    new: String,
}

impl TagsEdit {
    fn sync(&mut self, tags: &[Tag]) {
        if self.seen != tags {
            self.seen = tags.to_vec();
            self.names = tags.iter().map(|t| t.name.clone()).collect();
        }
    }
}

fn count_tagged(nodes: &[SceneNode], tag: &str) -> usize {
    let inside = |n: &SceneNode| if let SceneNode::Group(g) = n { count_tagged(&g.children, tag) } else { 0 };
    nodes.iter().map(|n| usize::from(n.mark().tag.as_deref() == Some(tag)) + inside(n)).sum()
}

impl App {
    /// 沒有在編輯零件時才有標記可用。
    fn marks_ready(&self) -> bool {
        self.session.part_editing().is_none() && self.session.shared_hole_editing().is_none()
    }

    pub(super) fn tags_ui(&mut self, ui: &mut Ui) {
        if !self.marks_ready() {
            return;
        }
        let mut edit = std::mem::take(&mut self.tags_edit);
        edit.sync(&self.doc().tags);
        let title = RichText::new(self.tr("panel.tags.title")).strong().size(13.0);
        let shown = CollapsingHeader::new(title)
            .id_salt("object_tags")
            .default_open(!edit.seen.is_empty())
            .show(ui, |ui| self.tags_rows_ui(ui, &mut edit));
        ui.separator();
        self.tags_edit = edit;
        if let Some(cmd) = shown.body_returned.flatten() {
            self.exec(cmd);
            // 沒有成功的改名要換回原來的字
            self.tags_edit.seen.clear();
        }
    }

    fn tags_rows_ui(&self, ui: &mut Ui, edit: &mut TagsEdit) -> Option<Command> {
        let mut out = None;
        ui.label(RichText::new(self.tr("panel.tags.hint")).weak().size(11.5));
        for (t, name) in edit.seen.iter().zip(&mut edit.names) {
            ui.horizontal(|ui| {
                let (eye, tip) = if t.hidden { ("◌", "panel.tags.show") } else { ("👁", "panel.tags.hide") };
                if ui.add(Button::new(eye).min_size(vec2(ROW, ROW))).on_hover_text(self.tr(tip)).clicked() {
                    out = Some(Command::SetTagHidden { id: t.id.clone(), hidden: !t.hidden });
                }
                let field = ui.add_sized([110.0, ROW], TextEdit::singleline(name).id_salt(("tag", &t.id)));
                if field.lost_focus() && *name != t.name {
                    out = Some(Command::RenameTag { id: t.id.clone(), name: name.clone() });
                }
                ui.weak(count_tagged(&self.doc().nodes, &t.id).to_string());
                if ui.add(Button::new("✕").min_size(vec2(ROW, ROW))).on_hover_text(self.tr("panel.tags.delete")).clicked() {
                    out = Some(Command::DeleteTag { id: t.id.clone() });
                }
            });
        }
        ui.horizontal(|ui| {
            let hint = self.tr("panel.tags.new_name");
            ui.add_sized([110.0, ROW], TextEdit::singleline(&mut edit.new).id_salt("tag_new").hint_text(hint));
            let add = Button::new(self.tr("panel.tags.add")).min_size(vec2(0.0, ROW));
            let ready = !edit.new.trim().is_empty();
            if ui.add_enabled(ready, add).on_hover_text(self.tr("panel.tags.add_tip")).clicked() {
                let name = std::mem::take(&mut edit.new);
                out = Some(Command::AddTag { name, ids: self.selection().clone() });
            }
        });
        out
    }

    /// 屬性面板：選取物件的標記與鎖定。
    pub(super) fn marks_ui(&self, ui: &mut Ui) -> Option<Command> {
        let doc = self.doc();
        let ids = self.selection();
        let marks: Vec<_> = ids.iter().filter_map(|id| doc.get(id)).map(SceneNode::mark).collect();
        if marks.is_empty() || marks.len() != ids.len() || !self.marks_ready() {
            return None;
        }
        let mut out = None;
        ui.separator();
        let first = &marks[0].tag;
        let same = marks.iter().all(|m| m.tag == *first);
        let none = self.tr("panel.tags.none");
        let now: &str = match doc.tags.iter().find(|t| Some(&t.id) == first.as_ref()) {
            _ if !same => self.tr("panel.tags.mixed"),
            Some(t) => &t.name,
            None => none,
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            ui.label(self.tr("panel.tags.title"));
            ComboBox::from_id_salt("object_tag").selected_text(now).show_ui(ui, |ui| {
                let all = std::iter::once((None, none)).chain(doc.tags.iter().map(|t| (Some(&t.id), t.name.as_str())));
                for (id, name) in all {
                    if ui.selectable_label(same && id == first.as_ref(), name).clicked() {
                        out = Some(Command::AssignTag { ids: ids.clone(), tag: id.cloned() });
                    }
                }
            });
            let mut locked = marks.iter().all(|m| m.locked);
            if ui.checkbox(&mut locked, self.tr("panel.tags.lock")).on_hover_text(self.tr("panel.tags.lock_tip")).changed() {
                out = Some(Command::SetLocked { ids: ids.clone(), locked });
            }
        });
        if doc.tags.is_empty() {
            ui.label(RichText::new(self.tr("panel.tags.how")).weak().size(11.5));
        }
        out
    }

    /// 物件樹上鎖住的物件：按一下解除。
    pub(super) fn lock_button_ui(&mut self, ui: &mut Ui, node: &SceneNode) {
        if node.mark().locked && ui.small_button("🔒").on_hover_text(self.tr("panel.tags.unlock")).clicked() {
            self.exec(Command::SetLocked { ids: vec![node.id().to_owned()], locked: false });
        }
    }

    /// 選取裡有鎖住的物件：不顯示移動、旋轉、縮放的把手。
    pub(super) fn selection_locked(&self) -> bool {
        self.selection().iter().any(|id| self.doc().is_locked(id))
    }
}

#[cfg(test)]
#[path = "marks_ui_tests.rs"]
mod tests;
