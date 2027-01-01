//! F1 操作說明視窗。

//! F1 說明內容與快速鍵分派分開：改鍵位時兩邊都要改，
//! 這裡只放文字表，不放任何判斷，避免說明與行為各寫一份邏輯。
use super::context::{InputCtx, InputExit};
use crate::UiProfile;
use egui::{Align2, Context, Rect};
use std::borrow::Cow;

/// 內容提到按鍵或介面位置、兩種模式要分開寫的段落。
const ARCH_BODIES: [(&str, &str); 10] = [
    ("help.toolbar.body", "help.toolbar.body_arch"),
    ("help.move.body", "help.move.body_arch"),
    ("help.scale.body", "help.scale.body_arch"),
    ("help.align.body", "help.align.body_arch"),
    ("help.extrude.body", "help.extrude.body_arch"),
    ("help.object_tree.body", "help.object_tree.body_arch"),
    ("help.view.body", "help.view.body_arch"),
    ("help.shortcuts.body", "help.shortcuts.body_arch"),
    ("help.measure.body", "help.measure.body_arch"),
    ("help.sketch.body", "help.sketch.body_arch"),
];

impl<'a> InputCtx<'a> {
    fn body(&self, key: &'a str) -> &'a str {
        let arch = ARCH_BODIES.iter().find(|(k, _)| *k == key && self.core.profile == UiProfile::Architectural);
        self.tr(arch.map_or(key, |(_, a)| *a))
    }
}

impl InputCtx<'_> {
    // ---------- F1 操作說明 ----------

    pub(crate) fn help_ui(&mut self, ctx: &Context, stage: Rect) {
        if !self.core.help_open {
            return;
        }
        let union = self.tr("tool.union.label");
        let cut = self.tr("tool.cut.label");
        let common = self.tr("tool.common.label");
        let rows: [(&str, Cow<str>); 34] = [
            (
                self.tr("help.toolbar.title"),
                Cow::Borrowed(self.body("help.toolbar.body")),
            ),
            (
                self.tr("help.place.title"),
                Cow::Borrowed(self.body("help.place.body")),
            ),
            (
                self.tr("help.select.title"),
                Cow::Borrowed(self.body("help.select.body")),
            ),
            (
                self.tr("help.move.title"),
                Cow::Borrowed(self.body("help.move.body")),
            ),
            (
                self.tr("help.scale.title"),
                Cow::Borrowed(self.body("help.scale.body")),
            ),
            (
                self.tr("help.align.title"),
                Cow::Borrowed(self.body("help.align.body")),
            ),
            (
                self.tr("help.merge.title"),
                Cow::Owned(self.tr_args(
                    "help.merge.body",
                    &[("union", union), ("cut", cut), ("common", common)],
                )),
            ),
            (
                self.tr("help.sketch.title"),
                Cow::Borrowed(self.body("help.sketch.body")),
            ),
            (
                self.tr("help.constraints.title"),
                Cow::Borrowed(self.body("help.constraints.body")),
            ),
            (
                self.tr("help.extrude.title"),
                Cow::Borrowed(self.body("help.extrude.body")),
            ),
            (
                self.tr("help.modify.title"),
                Cow::Borrowed(self.body("help.modify.body")),
            ),
            (
                self.tr("help.text.title"),
                Cow::Borrowed(self.body("help.text.body")),
            ),
            (
                self.tr("help.object_tree.title"),
                Cow::Borrowed(self.body("help.object_tree.body")),
            ),
            (
                self.tr("help.part_library.title"),
                Cow::Borrowed(self.body("help.part_library.body")),
            ),
            (
                self.tr("help.shared_holes.title"),
                Cow::Borrowed(self.body("help.shared_holes.body")),
            ),
            (
                self.tr("help.thread_holes.title"),
                Cow::Borrowed(self.body("help.thread_holes.body")),
            ),
            (
                self.tr("help.exploded.title"),
                Cow::Borrowed(self.body("help.exploded.body")),
            ),
            (
                self.tr("help.interact.title"),
                Cow::Borrowed(self.body("help.interact.body")),
            ),
            (
                self.tr("help.step_assembly.title"),
                Cow::Borrowed(self.body("help.step_assembly.body")),
            ),
            (
                self.tr("help.file.title"),
                Cow::Borrowed(self.body("help.file.body")),
            ),
            (
                self.tr("help.scenes.title"),
                Cow::Borrowed(self.body("help.scenes.body")),
            ),
            (
                self.tr("help.units.title"),
                Cow::Borrowed(self.body("help.units.body")),
            ),
            (
                self.tr("help.ai_drawing.title"),
                Cow::Borrowed(self.body("help.ai_drawing.body")),
            ),
            (
                self.tr("help.view.title"),
                Cow::Borrowed(self.body("help.view.body")),
            ),
            (
                self.tr("help.render.title"),
                Cow::Borrowed(self.body("help.render.body")),
            ),
            (
                self.tr("help.material_library.title"),
                Cow::Borrowed(self.body("help.material_library.body")),
            ),
            (
                self.tr("help.touch.title"),
                Cow::Borrowed(self.body("help.touch.body")),
            ),
            (
                self.tr("help.snap.title"),
                Cow::Borrowed(self.body("help.snap.body")),
            ),
            (
                self.tr("help.shortcuts.title"),
                Cow::Borrowed(self.body("help.shortcuts.body")),
            ),
            (
                self.tr("help.copy_pattern.title"),
                Cow::Borrowed(self.body("help.copy_pattern.body")),
            ),
            (
                self.tr("help.measure.title"),
                Cow::Borrowed(self.body("help.measure.body")),
            ),
            (
                self.tr("help.smart_scale.title"),
                Cow::Borrowed(self.body("help.smart_scale.body")),
            ),
            (
                self.tr("help.import2d.title"),
                Cow::Borrowed(self.body("help.import2d.body")),
            ),
            (
                self.tr("help.mesh.title"),
                Cow::Borrowed(self.body("help.mesh.body")),
            ),
        ];
        let mut open = true;
        let width = (stage.width() - 80.0).clamp(320.0, 760.0);
        egui::Window::new(self.tr_args("help.title", &[("version", env!("CARGO_PKG_VERSION"))]))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(stage.center())
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .max_height((stage.height() - 80.0).max(160.0))
                    .show(ui, |ui| {
                        egui::Grid::new("help")
                            .num_columns(2)
                            .striped(true)
                            .spacing([14.0, 7.0])
                            .show(ui, |ui| {
                                for (k, v) in rows {
                                    ui.strong(k);
                                    ui.scope(|ui| {
                                        ui.set_max_width(width - 180.0);
                                        ui.add(egui::Label::new(&*v).wrap());
                                    });
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.queue(InputExit::SetHelpOpen(open));
    }
}
