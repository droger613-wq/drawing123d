//! 點進群組編輯：雙擊進入、畫面上方的提示與完成按鈕、外面的物件變淡。

use doc::SceneNode;
use eframe::egui::{self, Align2, Button, RichText, Ui, vec2};
use glam::Vec3;
use session::Command;
use viewport::subpick::{pick_scene_solid, pick_sketch};
use viewport_gpu::RenderInstance;

use super::state::App;
use crate::chrome::Act;

/// 手機上也按得到的高度。
const BUTTON: f32 = 40.0;
/// 群組外面的物件剩下的不透明度。
const FAINT: f32 = 0.2;

/// 可以點進去的群組；人物有自己的編輯方式。
pub(crate) fn opens(node: Option<&SceneNode>) -> bool {
    matches!(node, Some(SceneNode::Group(g)) if g.rig.is_none())
}

impl App {
    /// 互動、動畫這些功能用的是整個場景，打開時不能停在群組裡。
    fn whole_scene_busy(&self) -> bool {
        let interact = self.interact.open || self.interact.busy() || self.blocks.open || self.shots.open;
        let more = self.guide.open || self.places.open || self.figures.open || self.anim.open || self.anim.mode;
        interact || more || self.part_editing().is_some() || self.shared_hole_editing().is_some()
    }

    /// 每幀一次：打開互動或動畫時自動合起群組。
    pub(super) fn group_tick(&mut self) {
        if self.doc().group_open() && self.whole_scene_busy() {
            self.leave_groups(true);
        }
    }

    /// 匯出用的是整份文件，先合起群組。
    pub(crate) fn group_before_act(&mut self, act: Act) {
        if self.doc().group_open() && matches!(act, Act::Export | Act::ExportStl | Act::Export3mf) {
            self.leave_groups(true);
        }
    }

    pub(crate) fn enter_group(&mut self, id: &str) {
        if self.whole_scene_busy() {
            self.set_err(self.tr("err.group.busy").to_owned());
            return;
        }
        self.group_exec(Command::OpenGroup { id: id.to_owned() });
    }

    pub(crate) fn leave_groups(&mut self, all: bool) {
        self.group_exec(Command::CloseGroup { all });
    }

    fn group_exec(&mut self, cmd: Command) {
        self.sub_sel = None;
        self.clear_selected_instance();
        self.gizmo.cancel();
        self.hovered_top_id = None;
        self.hover_sub = None;
        self.exec(cmd);
    }

    /// 雙擊到群組就進去；回傳 false 表示交給原本的雙擊。
    pub(super) fn group_double_click(&mut self, top_id: &str) -> bool {
        if !opens(self.doc().get(top_id)) || self.whole_scene_busy() {
            return false;
        }
        self.enter_group(top_id);
        true
    }

    pub(super) fn group_double_click_at(&mut self, orig: Vec3, dir: Vec3, height: f32) -> bool {
        let solid = pick_scene_solid(orig, dir, &self.collect_solid_pick_targets()).map(|h| h.top_id);
        let top = solid.or_else(|| {
            let sketches = self.collect_sketch_pick_targets();
            pick_sketch(orig, dir, |p| self.camera.world_per_px(p, height), &sketches).map(|h| h.top_id)
        });
        top.is_some_and(|id| self.group_double_click(&id))
    }

    /// 點空白處：已經沒有選取時，再點一下離開群組。
    pub(super) fn group_empty_click(&mut self) -> bool {
        let leave = self.doc().group_open() && self.selection().is_empty();
        if leave {
            self.leave_groups(false);
        }
        leave
    }

    /// 從物件樹選了群組外面的物件：先離開，直到碰得到它。
    pub(super) fn group_reach(&mut self, top_id: &str) {
        while self.doc().group_open() && !self.doc().in_open_group(top_id) {
            self.leave_groups(false);
            if self.doc().get(top_id).is_none() {
                return;
            }
        }
    }

    /// 群組外面的物件畫淡一點。
    pub(super) fn group_fade(&self, top_id: &str, instances: &mut [RenderInstance]) {
        if self.doc().in_open_group(top_id) {
            return;
        }
        for i in instances {
            i.opacity *= FAINT;
        }
    }

    /// 物件樹上群組列的編輯按鈕。
    pub(super) fn group_button_ui(&mut self, ui: &mut Ui, node: &SceneNode, is_top: bool) {
        if !is_top || !opens(Some(node)) {
            return;
        }
        let tip = self.tr("tool.ctx_open_group.tip").to_owned();
        if ui.small_button(self.tr("panel.tree.edit")).on_hover_text(tip).clicked() {
            self.group_reach(node.id());
            self.enter_group(node.id());
        }
    }

    /// 畫面上方：現在在哪個群組裡，以及離開的按鈕。
    pub(super) fn group_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let path = self.doc().open_path();
        if path.is_empty() {
            return;
        }
        let names: Vec<&str> = path.iter().map(|p| p.1.as_str()).collect();
        let title = self.tr_args("panel.group_edit.title", &[("name", &names.join(" › "))]);
        let mut leave = None;
        egui::Area::new(egui::Id::unique("group_edit_banner"))
            .fixed_pos(stage.center_top() + vec2(0.0, 10.0))
            .pivot(Align2::CENTER_TOP)
            .constrain_to(stage)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(6.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(title).strong().size(13.0));
                            ui.label(RichText::new(self.tr("panel.group_edit.hint")).weak().size(11.5));
                        });
                        let button = |key| Button::new(self.tr(key)).min_size(vec2(64.0, BUTTON));
                        if path.len() > 1 && ui.add(button("panel.group_edit.up")).clicked() {
                            leave = Some(false);
                        }
                        if ui.add(button("panel.group_edit.done")).clicked() {
                            leave = Some(true);
                        }
                    });
                });
            });
        if let Some(all) = leave {
            self.leave_groups(all);
        }
    }
}

#[cfg(test)]
#[path = "group_ui_tests.rs"]
mod tests;
