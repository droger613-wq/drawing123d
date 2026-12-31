//! 屬性面板的「自訂屬性」：一列一個「名稱＝值」，打完字離開欄位才更新。

use doc::{Prop, SceneNode};
use egui::Ui;
use i18n::I18n;
use session::Command;

/// 正在編輯的內容；選取或文件變了就重讀。
#[derive(Default)]
pub(crate) struct PropsEdit {
    rows: Vec<Prop>,
}

impl PropsEdit {
    pub(crate) fn sync(&mut self, node: Option<&SceneNode>) {
        self.rows = node.map(|n| n.props().to_vec()).unwrap_or_default();
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, i18n: &I18n, node: &SceneNode) -> Option<Command> {
        if matches!(node, SceneNode::Sketch(_)) {
            return None;
        }
        ui.add_space(6.0);
        let title = egui::RichText::new(i18n.t("panel.inspector.props")).strong().size(12.0);
        let shown = egui::CollapsingHeader::new(title)
            .id_salt("inspector_props")
            .default_open(!node.props().is_empty())
            .show(ui, |ui| self.rows_ui(ui, i18n));
        shown.body_returned.unwrap_or(false).then(|| self.command(node)).flatten()
    }

    /// 回傳改好了沒。
    fn rows_ui(&mut self, ui: &mut Ui, i18n: &I18n) -> bool {
        ui.label(egui::RichText::new(i18n.t("panel.inspector.props_hint")).weak().size(11.5));
        let (mut done, mut gone) = (false, None);
        for (i, row) in self.rows.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                for (text, hint, width) in
                    [(&mut row.name, "panel.inspector.prop_name", 78.0), (&mut row.value, "panel.inspector.prop_value", 86.0)]
                {
                    let field = egui::TextEdit::singleline(text).id_salt((hint, i)).hint_text(i18n.t(hint));
                    done |= ui.add_sized([width, 24.0], field).lost_focus();
                }
                if ui.button("✕").on_hover_text(i18n.t("panel.inspector.prop_delete")).clicked() {
                    gone = Some(i);
                }
            });
        }
        if let Some(i) = gone {
            self.rows.remove(i);
        }
        if ui.button(i18n.t("panel.inspector.prop_add")).clicked() {
            self.rows.push(Prop::default());
        }
        done || gone.is_some()
    }

    /// 還沒取名的列先不存。
    fn command(&self, node: &SceneNode) -> Option<Command> {
        let props: Vec<Prop> = self.rows.iter().filter(|p| !p.name.trim().is_empty()).cloned().collect();
        (props != node.props()).then(|| Command::SetProps { id: node.id().to_owned(), props })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unnamed_rows_wait_and_changes_become_one_command() {
        let mut doc = doc::Doc::default();
        let kind = geom::PrimKind::Box;
        let geom = geom::Geom::Prim { kind, params: kind.default_params() };
        let id = doc.add_solid(geom, Default::default(), "方塊", None);
        let prop = |name: &str, value: &str| Prop { name: name.into(), value: value.into() };
        doc.set_props(&id, vec![prop("重量", "3")]).unwrap();
        let node = doc.get(&id).unwrap();
        let mut edit = PropsEdit::default();
        edit.sync(Some(node));
        edit.rows.push(prop("", "5"));
        assert!(edit.command(node).is_none());
        edit.rows[1].name = "分數".into();
        let Some(Command::SetProps { props, .. }) = edit.command(node) else { panic!("要有指令") };
        assert_eq!(props, [prop("重量", "3"), prop("分數", "5")]);
        edit.rows.clear();
        assert!(matches!(edit.command(node), Some(Command::SetProps { props, .. }) if props.is_empty()));
    }
}
