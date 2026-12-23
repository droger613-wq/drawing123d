//! 動畫模式：畫在底部時間軸正上方的工具列，以及進出模式。
//!
//! 這裡只放入口；各功能的設定欄位仍在右側「動畫」分頁，
//! 「沿路徑／爆炸／物理／碰撞」按下後開啟分頁並捲到該區。

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Ui};
use geom::physics::BodyKind;
use viewport::gizmo::GizmoMode;

use super::state::App;
use crate::anim_ctrl::AnimSection;
use crate::chrome::Act;
use crate::dock::DockTab;

/// 區段展開有動畫，捲動要求保留幾幀。
const FOCUS_FRAMES: u8 = 12;

impl App {
    /// 進入動畫模式（收掉擺放與排列工具）並開啟動畫分頁。
    pub(crate) fn anim_enter_mode(&mut self) {
        self.cancel_place();
        self.arrange = None;
        self.input.armed = None;
        self.anim.mode = true;
        self.anim.open = true;
    }

    /// 離開動畫模式：停止預覽、收掉路徑與反彈方向編輯，回到建模。
    /// 錄製中不能離開，要先停止或取消。
    pub(crate) fn anim_exit_mode(&mut self) {
        if self.anim.recording() {
            let msg = self.tr("panel.anim.bar_done_recording").to_owned();
            self.set_err(msg);
            return;
        }
        self.anim.mode = false;
        self.anim.open = false;
        self.anim.focus = None;
        self.anim.stop_preview_pub();
        self.anim.t = 0.0;
        self.anim.set_clock(0.0);
        self.anim.path = None;
        self.anim.physics_brush = None;
        self.anim.physics_bounce_edit = None;
        self.anim.physics_bounce_ring_drag = None;
        if self.dock.tab == DockTab::Anim {
            self.dock_hide();
        }
    }

    /// 上方工具列「動畫」：分頁開著時再按一次離開模式；
    /// 模式中但分頁收著（或切到別的分頁）時，重新打開分頁。
    pub(crate) fn anim_toggle_mode(&mut self) {
        if !self.anim.open {
            self.anim_enter_mode();
        } else if self.anim.recording() {
            self.anim.open = false;
        } else {
            self.anim_exit_mode();
        }
    }

    /// 動畫模式是否鎖住建模。草圖或特徵編輯到一半時不鎖，才能做完。
    pub(crate) fn anim_locks_modeling(&self) -> bool {
        self.anim.mode && self.sketch_session.is_none() && self.feature_session.is_none()
    }

    /// 開啟動畫分頁並捲到指定區段。
    pub(crate) fn anim_focus(&mut self, section: AnimSection) {
        self.anim.open = true;
        self.anim.focus = Some((section, FOCUS_FRAMES));
    }

    /// 底部工具列。要在時間軸面板之後加入，才會疊在它正上方。
    pub(crate) fn anim_bar_ui(&mut self, ui: &mut Ui) {
        if !self.anim.mode {
            return;
        }
        // 停靠面板收起時分頁不會畫，背景結果改由這裡收
        self.with_anim_ctx(|c| c.collision_poll_job());
        self.with_anim_ctx(|c| c.physics_poll_job());
        if self.anim.collision_job.is_some()
            || self.anim.stop.running()
            || self.anim.physics_job.is_some()
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        egui::Panel::bottom("anim_bar")
            .frame(
                egui::Frame::NONE
                    .fill(ui_kit::LIGHT_CAD.panel_bg)
                    .inner_margin(Margin::symmetric(10, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.anim_bar_badge(ui);
                    self.anim_bar_tools(ui);
                    ui.separator();
                    self.anim_bar_record(ui);
                    ui.separator();
                    self.with_anim_ctrl_ctx(|c| c.anim_transport_ui(ui));
                    ui.separator();
                    self.anim_bar_clips(ui);
                    self.anim_bar_done(ui);
                });
            });
    }

    fn anim_bar_badge(&self, ui: &mut Ui) {
        egui::Frame::NONE
            .fill(Color32::from_rgb(0xC2, 0x58, 0x0C))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(8, 2))
            .show(ui, |ui| {
                let text = RichText::new(self.tr("panel.anim.bar_mode")).strong();
                ui.label(text.color(Color32::WHITE));
            });
    }

    fn anim_bar_tools(&mut self, ui: &mut Ui) {
        let moving = self.gizmo.enabled && self.gizmo.mode != GizmoMode::Scale;
        let label = self.tr("panel.anim.bar_move").to_owned();
        let resp = ui.add(egui::Button::selectable(moving, label));
        if resp.clicked() {
            let ctx = ui.ctx().clone();
            self.run_act(Act::ToggleGizmo, resp.rect, &ctx);
        }
        let sections = [
            (AnimSection::Path, "panel.anim.bar_path"),
            (AnimSection::Explode, "panel.anim.bar_explode"),
            (AnimSection::Physics, "panel.anim.bar_physics"),
            (AnimSection::Collision, "panel.anim.bar_collision"),
        ];
        let free = !self.anim.recording();
        for (section, key) in sections {
            let label = self.tr(key).to_owned();
            if ui.add_enabled(free, egui::Button::new(label)).clicked() {
                self.anim_focus(section);
                // 按「物理」同時開啟舞台上的角色選擇列
                self.anim.physics_brush =
                    (section == AnimSection::Physics).then_some(BodyKind::Dynamic);
            }
        }
    }

    /// 錄製中換成停止／取消；平常是開始錄製與接續錄製。
    fn anim_bar_record(&mut self, ui: &mut Ui) {
        if !self.anim.recording() {
            self.with_anim_ctrl_ctx(|c| c.anim_record_buttons_ui(ui));
            return;
        }
        let stop = RichText::new(self.tr("panel.anim.stop")).strong();
        let cancel = self.tr("panel.anim.cancel").to_owned();
        if ui.button(stop).clicked() {
            self.anim_stop_recording();
        }
        if ui.button(cancel).clicked() {
            self.anim_cancel_recording();
        }
    }

    /// 段落選單與匯出。
    fn anim_bar_clips(&mut self, ui: &mut Ui) {
        let clips: Vec<(String, String)> = self
            .doc()
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let free = !self.anim.recording() && !clips.is_empty();
        let current = self.anim.clip.clone();
        let shown = clips
            .iter()
            .find(|(id, _)| current.as_ref() == Some(id))
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| self.tr("panel.anim.bar_no_clip").to_owned());
        let mut picked = None;
        ui.add_enabled_ui(free, |ui| {
            egui::ComboBox::from_id_salt("anim_bar_clip")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (id, name) in &clips {
                        let on = current.as_ref() == Some(id);
                        if ui.selectable_label(on, name.as_str()).clicked() {
                            picked = Some(id.clone());
                        }
                    }
                });
        });
        if let Some(id) = picked {
            self.with_anim_ctx(|c| c.anim_pick_clip(id));
        }
        let export = self.tr("panel.anim.bar_export").to_owned();
        ui.add_enabled_ui(free, |ui| {
            ui.menu_button(export, |ui| {
                self.with_anim_ctx(|c| c.anim_export_row(ui));
            });
        });
    }

    fn anim_bar_done(&mut self, ui: &mut Ui) {
        let label = RichText::new(self.tr("panel.anim.bar_done")).strong();
        let button = egui::Button::new(label.color(Color32::WHITE))
            .fill(Color32::from_rgb(0x15, 0x80, 0x3D));
        let tip = self.tr("panel.anim.bar_done_tip").to_owned();
        let why = self.tr("panel.anim.bar_done_recording").to_owned();
        ui.separator();
        if ui
            .add_enabled(!self.anim.recording(), button)
            .on_hover_text(tip)
            .on_disabled_hover_text(why)
            .clicked()
        {
            self.anim_exit_mode();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Rect};
    use geom::{PrimKind, Transform};
    use session::Command;

    fn app_with_box() -> (App, String) {
        let mut app = App::new();
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let id = app.selection().first().cloned().expect("放置後自動選取");
        (app, id)
    }

    fn act(app: &mut App, act: Act) {
        app.run_act(act, Rect::NOTHING, &Context::default());
    }

    #[test]
    fn animation_mode_blocks_modeling_until_done() {
        let (mut app, id) = app_with_box();
        act(&mut app, Act::Animation);
        app.dock_sync();
        assert!(app.anim.mode && app.anim.open);
        act(&mut app, Act::Delete);
        assert!(app.doc().get(&id).is_some(), "動畫模式中不能刪除");
        app.anim_exit_mode();
        assert!(!app.anim.mode && !app.anim.open && !app.anim.previewing);
        act(&mut app, Act::Delete);
        assert!(app.doc().get(&id).is_none(), "離開後可以刪除");
    }

    #[test]
    fn move_tool_keeps_the_animation_panel_and_mode() {
        // 迴歸：按移動／旋轉把停靠面板整個收起，錄製停止後也不回來。
        let (mut app, _) = app_with_box();
        act(&mut app, Act::Animation);
        app.dock_sync();
        act(&mut app, Act::ToggleGizmo);
        app.dock_sync();
        assert!(app.gizmo.enabled);
        assert!(app.anim.mode && app.anim.open, "面板與模式都還在");
    }

    #[test]
    fn done_is_refused_while_recording() {
        let (mut app, _) = app_with_box();
        act(&mut app, Act::Animation);
        app.anim_start_recording(false);
        app.anim_exit_mode();
        assert!(app.anim.mode && app.anim.recording());
    }

    #[test]
    fn section_button_reopens_the_panel() {
        let (mut app, _) = app_with_box();
        act(&mut app, Act::Animation);
        app.dock_sync();
        app.dock_select(DockTab::Props);
        assert!(app.anim.mode && !app.anim.open, "切到別的分頁仍在動畫模式");
        app.anim_focus(AnimSection::Explode);
        app.dock_sync();
        assert_eq!(app.dock.tab, DockTab::Anim);
        assert!(app.anim.focused(AnimSection::Explode));
    }

    #[test]
    fn bar_draws_with_and_without_clips() {
        let (mut app, id) = app_with_box();
        app.anim_enter_mode();
        let ctx = Context::default();
        let draw = |app: &mut App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_bar_ui(ui));
            out.textures_delta.clear();
        };
        draw(&mut app);
        app.anim_start_recording(false);
        draw(&mut app);
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [80.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        assert_eq!(app.doc().anim_clips.len(), 1);
        draw(&mut app);
    }

    #[test]
    fn clip_controls_sit_on_the_timeline_even_when_collapsed() {
        let (mut app, id) = app_with_box();
        app.anim_enter_mode();
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id],
            delta: [80.0, 0.0, 0.0],
        });
        app.anim_stop_recording();
        let clip = app.doc().anim_clips[0].clone();
        app.anim.clip = Some(clip.id);
        app.anim.sel = vec![clip.actions[0].id.clone()];
        let label = app.tr("panel.anim.collision_stop").to_owned();
        let ctx = Context::default();
        for collapsed in [false, true] {
            app.anim.timeline_collapsed = collapsed;
            // 面板高度第二幀才定下來。
            let mut frame = || {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    app.anim_timeline_panel_ui(ui)
                });
                out.textures_delta.clear();
                out
            };
            frame();
            let out = frame();
            let shown = out.shapes.iter().any(|c| {
                matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == label)
            });
            assert!(shown, "收起={collapsed} 時看不到「碰到就停」");
        }
    }
}
