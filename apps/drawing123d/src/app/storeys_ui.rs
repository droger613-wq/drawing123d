//! 樓層清單（物件樹上方）、選取物件屬於哪一層，以及目前樓層的地面高度。

use doc::{SceneNode, Storey};
use eframe::egui::{Button, CollapsingHeader, ComboBox, Id, RichText, TextEdit, Ui, vec2};
use geom::LengthUnit;
use session::{Command, StoreyEdit as Edit};

use super::build_ui::{ROW, length_field};
use super::state::App;

/// 正在打的名稱；樓層清單變了就重讀。
#[derive(Default)]
pub(super) struct StoreysEdit {
    seen: Vec<Storey>,
    names: Vec<String>,
}

impl StoreysEdit {
    fn sync(&mut self, now: &[Storey]) {
        if self.seen != now {
            self.seen = now.to_vec();
            self.names = now.iter().map(|s| s.name.clone()).collect();
        }
    }
}

/// 第一層的高度。
const FIRST: f64 = 3000.0;

impl App {
    fn storeys_ready(&self) -> bool {
        self.session.part_editing().is_none() && self.session.shared_hole_editing().is_none()
    }

    /// 現在畫圖的地面高度。
    pub(crate) fn work_z(&self) -> f32 {
        if self.storeys_ready() { self.doc().storeys().work_z() as f32 } else { 0.0 }
    }

    /// 正在畫的樓層有多高；不分樓層時沒有。
    pub(super) fn storey_height(&self) -> Option<f64> {
        self.doc().storeys().active().map(|s| s.h)
    }

    pub(super) fn storeys_ui(&mut self, ui: &mut Ui) {
        if !self.storeys_ready() {
            return;
        }
        let mut edit = std::mem::take(&mut self.storeys_edit);
        edit.sync(self.doc().storeys().list());
        let title = RichText::new(self.tr("panel.storeys.title")).strong().size(13.0);
        let shown = CollapsingHeader::new(title)
            .id_salt("storeys")
            .default_open(!edit.seen.is_empty())
            .show(ui, |ui| self.storeys_body_ui(ui, &mut edit));
        self.storeys_edit = edit;
        if let Some(cmd) = shown.body_returned.flatten() {
            self.exec(Command::Storey(cmd));
            // 沒有成功的改名要換回原來的字
            self.storeys_edit.seen.clear();
        }
    }

    fn storeys_body_ui(&self, ui: &mut Ui, edit: &mut StoreysEdit) -> Option<Edit> {
        let mut out = None;
        ui.label(RichText::new(self.tr("panel.storeys.hint")).weak().size(11.5));
        let active = self.doc().storeys().active().map(|s| s.id.clone());
        // 畫面上由上到下，和房子一樣
        for (i, (s, name)) in edit.seen.iter().zip(&mut edit.names).enumerate().rev() {
            out = self.storey_row_ui(ui, (i, s), name, active.as_ref() == Some(&s.id)).or(out);
        }
        let h = edit.seen.last().map_or(FIRST, |s| s.h);
        ui.horizontal_wrapped(|ui| {
            let tool = |ui: &mut Ui, key: &'static str, tip: &'static str| {
                ui.add(Button::new(self.tr(key)).min_size(vec2(0.0, ROW))).on_hover_text(self.tr(tip)).clicked()
            };
            if tool(ui, "panel.storeys.add", "panel.storeys.add_tip") {
                out = Some(Edit::Add { name: None, h, below: false });
            }
            if edit.seen.is_empty() {
                return;
            }
            if tool(ui, "panel.storeys.below", "panel.storeys.below_tip") {
                out = Some(Edit::Add { name: None, h, below: true });
            }
            if edit.seen.iter().any(|s| s.hidden) && tool(ui, "panel.storeys.all", "panel.storeys.all_tip") {
                out = Some(Edit::Only { id: None });
            }
            if active.is_some() && tool(ui, "panel.storeys.leave", "panel.storeys.leave_tip") {
                out = Some(Edit::Activate { id: None });
            }
        });
        out
    }

    /// 一層兩排：切換、名稱、顯示、刪除；高度與整層的動作。
    fn storey_row_ui(&self, ui: &mut Ui, (i, s): (usize, &Storey), name: &mut String, active: bool) -> Option<Edit> {
        let mut out = None;
        let id = || s.id.clone();
        let small = |ui: &mut Ui, text: &str, tip: &'static str| {
            ui.add(Button::new(text).min_size(vec2(ROW, ROW))).on_hover_text(self.tr(tip)).clicked()
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            if ui.radio(active, "").on_hover_text(self.tr("panel.storeys.draw_tip")).clicked() && !active {
                out = Some(Edit::Activate { id: Some(id()) });
            }
            let field = ui.add_sized([84.0, ROW], TextEdit::singleline(name).id_salt(("storey", &s.id)));
            if field.lost_focus() && *name != s.name {
                out = Some(Edit::Rename { id: id(), name: name.clone() });
            }
            let (eye, tip) = if s.hidden { ("◌", "panel.storeys.show") } else { ("👁", "panel.storeys.hide") };
            if small(ui, eye, tip) {
                out = Some(Edit::Hide { id: id(), hidden: !s.hidden });
            }
            if small(ui, self.tr("panel.storeys.only"), "panel.storeys.only_tip") {
                out = Some(Edit::Only { id: Some(id()) });
            }
            if small(ui, "✕", "panel.storeys.delete") {
                out = Some(Edit::Delete { id: id() });
            }
        });
        let unit = self.unit();
        ui.horizontal_wrapped(|ui| {
            ui.add_space(ROW);
            ui.label(self.tr("panel.storeys.height"));
            if let Some(h) = length_field(ui, Id::new(("storey_h", &s.id)), s.h, unit) {
                out = Some(Edit::Height { id: id(), h });
            }
            if small(ui, self.tr("panel.storeys.copy"), "panel.storeys.copy_tip") {
                out = Some(Edit::Copy { id: id() });
            }
            let floor = unit_text(unit, self.doc().storeys().floor(i));
            ui.label(RichText::new(format!("{} {floor}", self.tr("panel.storeys.floor"))).weak().size(11.5));
        });
        out
    }

    /// 屬性面板：選取物件屬於哪一層。
    pub(super) fn storey_of_ui(&self, ui: &mut Ui) -> Option<Command> {
        let doc = self.doc();
        let list = doc.storeys().list();
        let ids = self.selection();
        let nodes: Vec<&SceneNode> = ids.iter().filter_map(|id| doc.get(id)).collect();
        if list.is_empty() || nodes.is_empty() || nodes.len() != ids.len() || doc.group_open() || !self.storeys_ready() {
            return None;
        }
        let first = &nodes[0].mark().storey;
        let same = nodes.iter().all(|n| n.mark().storey == *first);
        let none = self.tr("panel.storeys.none");
        let now: &str = match list.iter().find(|s| Some(&s.id) == first.as_ref()) {
            _ if !same => self.tr("panel.storeys.mixed"),
            Some(s) => &s.name,
            None => none,
        };
        let mut out = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            ui.label(self.tr("panel.storeys.title"));
            ComboBox::from_id_salt("object_storey").selected_text(now).show_ui(ui, |ui| {
                let all = std::iter::once((None, none)).chain(list.iter().map(|s| (Some(&s.id), s.name.as_str())));
                for (id, name) in all {
                    if ui.selectable_label(same && id == first.as_ref(), name).clicked() {
                        out = Some(Command::Storey(Edit::Assign { ids: ids.clone(), id: id.cloned() }));
                    }
                }
            });
        });
        out
    }
}

fn unit_text(unit: LengthUnit, mm: f64) -> String {
    format!("{} {}", unit.format_mm(mm), unit.code())
}

#[cfg(test)]
#[path = "storeys_ui_tests.rs"]
mod tests;
