//! 動畫分頁本體：段落列表、參照失效清單與跨子模組共用的小方法。
//! 碰撞與物理區塊由 `anim_clip_list_ui` 呼叫同模組的
//! `collision_ui`／`physics_ui`；時間軸與爆炸工具各自成檔。

use super::{AnimCtx, AnimExit, WARN};
use automation::ApiError;
use automation::ops::anim as ops;
use eframe::egui::{self, RichText, Ui};
use geom::anim::eval::Evaluator;
use geom::anim::timing::{clip_duration, scale_clip_to_duration};
use geom::anim::{AnimClip, AnimTarget, DiagCode};
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};

/// 段落列一幀收集到的操作，迴圈後統一套用（每項一筆 Undo）。
#[derive(Default)]
struct ClipRowEvents {
    pick: Option<String>,
    commit_rename: Option<(String, String)>,
    planned: Option<Result<Command, ApiError>>,
    reverse: Option<(String, String)>,
    start_rename: Option<(String, String)>,
    deleting: bool,
    set_duration: Option<(String, f64)>,
}

impl AnimCtx<'_> {
    pub(crate) fn anim_zh(&self) -> bool {
        self.lang() == "zh-TW"
    }

    /// 執行規劃好的動畫指令；規劃失敗時顯示原因。
    // 所有動畫修改的單一出口：ops 規劃成 Command 再 exec，
    // 面板不直接改文件，Undo 粒度與 CLI/MCP 一致。
    pub(crate) fn anim_run(&mut self, planned: Result<Command, ApiError>) {
        match planned {
            Ok(cmd) => self.queue_exec(cmd),
            Err(e) => {
                let msg = if self.anim_zh() {
                    e.message
                } else {
                    self.tr("err.anim.edit_failed").to_owned()
                };
                self.queue_set_err(msg);
            }
        }
    }

    pub(super) fn anim_clip(&self) -> Option<AnimClip> {
        self.state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
            .cloned()
    }

    /// 目前選取的物件當動畫目標：樹狀選了組裝裡的零件時是那個零件。
    pub(crate) fn anim_selection_targets(&self) -> Vec<AnimTarget> {
        anim_selection_targets_for(self.core.selected_instance, self.selection())
    }

    fn anim_target_specs(&self) -> Vec<ops::TargetSpec> {
        self.anim_selection_targets()
            .into_iter()
            .map(|t| match t {
                AnimTarget::Node { id } => ops::TargetSpec::Node { id },
                AnimTarget::Instance {
                    assembly_id,
                    instance_id,
                } => ops::TargetSpec::Instance {
                    assembly_id,
                    instance_id,
                },
            })
            .collect()
    }

    /// 選段落並回到起點。
    pub(crate) fn anim_pick_clip(&mut self, id: String) {
        self.state.physics_preview = None;
        self.state.clip = Some(id);
        self.state.t = 0.0;
        self.state.sel.clear();
        self.state.stop_preview_pub();
    }

    /// 段落列表：選取、改名、複製、反向、排序、刪除。
    // 段落列表是動畫分頁主畫面：碰撞/物理區塊掛在選中段落下，
    // 入口常駐可見，不可用時灰顯說明，不整顆消失。
    /// 段落列表前段：標題、空清單提示、匯出列（錄製鈕與碰撞區塊由 adapter 接著畫）。
    /// 回傳是否有段落（adapter 依此決定要不要畫 rows）。
    pub(crate) fn anim_clip_list_head(&mut self, ui: &mut Ui) -> bool {
        ui.label(RichText::new(self.tr("panel.anim.clips")).strong());
        if self.doc().anim_clips.is_empty() {
            ui.label(
                RichText::new(self.tr("panel.anim.empty"))
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            return false;
        }
        true
    }

    /// 段落列表後段：段落列與操作套用（物理區塊之後，adapter 呼叫）。
    pub(crate) fn anim_clip_list_rows(&mut self, ui: &mut Ui) {
        let rows: Vec<(String, String, f64)> = self.doc()
            .anim_clips
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), clip_duration(c)))
            .collect();
        let count = rows.len();
        let sec = self.tr("panel.anim.seconds").to_owned();
        let mut ev = ClipRowEvents::default();
        for (i, (id, name, dur)) in rows.iter().enumerate() {
            let selected = self.state.clip.as_deref() == Some(id.as_str());
            let renaming = matches!(&self.state.rename, Some((rid, _)) if rid == id);
            self.anim_clip_row(ui, id, name, *dur, &sec, selected, renaming, &mut ev);
            self.anim_clip_row_actions(ui, i, id, name, count, selected, renaming, &mut ev);
        }
        self.anim_clip_apply(ev);
    }

    /// 匯出選項（HTML/GLB/連續圖/MP4，底部工具列的「匯出」選單），
    /// 工作進行中灰掉對應入口。
    pub(crate) fn anim_export_row(&mut self, ui: &mut Ui) {
        ui.vertical(|ui| {
            if ui
                .small_button(self.tr("panel.anim.export_html"))
                .on_hover_text(self.tr("panel.anim.export_html_tip"))
                .clicked()
            {
                self.state.stop_preview_pub();
                self.exits.push(AnimExit::OpenAnimExport { html: true, focus: crate::anim_export_ui::ExportFocus::Animation });
            }
            if ui
                .small_button(self.tr("panel.anim.export_glb"))
                .on_hover_text(self.tr("panel.anim.export_glb_tip"))
                .clicked()
            {
                self.state.stop_preview_pub();
                self.exits.push(AnimExit::OpenAnimExport { html: false, focus: crate::anim_export_ui::ExportFocus::Animation });
            }
            if ui
                .add_enabled(
                    self.state.rec.is_none() && !self.core.frames_busy,
                    egui::Button::new(self.tr("panel.anim.export_frames")).small(),
                )
                .on_hover_text(self.tr("panel.anim.export_frames_tip"))
                .clicked()
            {
                self.exits.push(AnimExit::OpenFramesDialog);
            }
            if ui
                .add_enabled(
                    self.state.rec.is_none()
                        && !self.core.frames_busy
                        && self.state.mp4_job.is_none(),
                    egui::Button::new(self.tr("panel.anim.export_mp4")).small(),
                )
                .on_hover_text(self.tr("panel.anim.export_mp4_tip"))
                .clicked()
            {
                self.state.stop_preview_pub();
                self.exits.push(AnimExit::OpenMp4Dialog);
            }
        });
    }

    /// 段落列本體：選取、改名輸入、秒數欄；操作收集到 ev。
    fn anim_clip_row(&mut self, ui: &mut Ui, id: &str, name: &str, dur: f64, sec: &str, selected: bool, renaming: bool, ev: &mut ClipRowEvents) {
        ui.horizontal(|ui| {
            if renaming {
                let Some((_, buf)) = self.state.rename.as_mut() else {
                    return;
                };
                let resp = ui.add(egui::TextEdit::singleline(buf).desired_width(150.0));
                if resp.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ev.commit_rename = Some((id.to_owned(), buf.trim().to_owned()));
                } else {
                    resp.request_focus();
                }
            } else {
                if ui.selectable_label(selected, name).clicked() {
                    ev.pick = Some(id.to_owned());
                }
                if dur > 1e-9 {
                    // 秒數每列都可直接改（0.38.1，含物理烘焙段落）：
                    // 整段等比例變快／變慢。欄位 salt 帶段落 id，
                    // 身分不隨選取列版面變動而跳掉，輸入才不會被重置。
                    let (committed, resp) = num_field_value(
                        ui,
                        ("clip_duration", id),
                        dur,
                        0.05..=3600.0,
                        2,
                        sec,
                        64.0,
                    );
                    resp.on_hover_text(self.tr("panel.anim.clip_duration_tip"));
                    if let Some(new_dur) = committed && (new_dur - dur).abs() > 1e-9 {
                        ev.set_duration = Some((id.to_owned(), new_dur));
                    }
                } else {
                    ui.label(format!("{dur:.2} {sec}"));
                }
            }
        });
    }

    /// 選中段落的操作列（改名/複製/反向/排序/刪除），入口常駐。
    fn anim_clip_row_actions(&mut self, ui: &mut Ui, i: usize, id: &str, name: &str, count: usize, selected: bool, renaming: bool, ev: &mut ClipRowEvents) {
        if selected && !renaming {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(self.tr("panel.anim.rename")).clicked() {
                    ev.start_rename = Some((id.to_owned(), name.to_owned()));
                }
                if ui
                    .small_button(self.tr("panel.anim.copy_clip"))
                    .on_hover_text(self.tr("panel.anim.copy_clip_tip"))
                    .clicked()
                {
                    let copy_name = self.tr_args("panel.anim.copy_name", &[("name", name)]);
                    ev.planned = Some(ops::clip_copy(self.doc(), id, Some(&copy_name)));
                }
                if ui
                    .small_button(self.tr("panel.anim.reverse_clip"))
                    .on_hover_text(self.tr("panel.anim.reverse_clip_tip"))
                    .clicked()
                {
                    ev.reverse = Some((
                        id.to_owned(),
                        self.tr_args("panel.anim.reverse_name", &[("name", name)]),
                    ));
                }
                if ui
                    .add_enabled(i > 0, egui::Button::new("↑").small())
                    .clicked()
                {
                    ev.planned = Some(ops::clip_reorder(self.doc(), id, i - 1));
                }
                if ui
                    .add_enabled(i + 1 < count, egui::Button::new("↓").small())
                    .clicked()
                {
                    ev.planned = Some(ops::clip_reorder(self.doc(), id, i + 1));
                }
                if ui.small_button(self.tr("panel.anim.delete")).clicked() {
                    ev.deleting = true;
                    ev.planned = Some(ops::clip_delete(self.doc(), id));
                }
            });
        }
    }

    /// 套用段落列收集的操作；複製出的新段落直接選起來。
    fn anim_clip_apply(&mut self, ev: ClipRowEvents) {
        let ClipRowEvents { pick, commit_rename, mut planned, reverse, start_rename, deleting, set_duration } = ev;
        if let Some(id) = pick {
            self.anim_pick_clip(id);
        }
        if start_rename.is_some() {
            self.state.rename = start_rename;
        }
        if deleting {
            self.state.stop_preview_pub();
        }
        if let Some((id, name)) = commit_rename {
            self.state.rename = None;
            if !name.is_empty()
                && self.doc()
                    .anim_clip(&id)
                    .is_some_and(|c| c.name != name)
            {
                planned = Some(ops::clip_rename(self.doc(), &id, &name));
            }
        }
        if let Some((id, name)) = reverse {
            match ops::clip_reverse(self.doc(), &id, Some(&name)) {
                Ok((cmd, notes)) => {
                    let new_id = match &cmd {
                        Command::UpsertAnimClip { clip } => Some(clip.id.clone()),
                        _ => None,
                    };
                    self.queue_exec(cmd);
                    if let Some(new_id) = new_id {
                        self.exits.push(AnimExit::PickClipIfExists(new_id));
                    }
                    if !notes.is_empty() {
                        let n = notes.len().to_string();
                        self.queue_set_ok(self.tr_args("msg.anim.reverse_approx", &[("count", &n)]));
                    }
                }
                Err(e) => self.anim_run(Err(e)),
            }
        }
        if let Some((id, new_dur)) = set_duration
            && let Some(mut clip) = self.doc().anim_clip(&id).cloned()
            && scale_clip_to_duration(&mut clip, new_dur)
        {
            self.queue_exec(Command::UpsertAnimClip { clip });
            self.exits.push(AnimExit::ClampAnimTime { clip_id: id });
        }
        if let Some(p) = planned {
            let mut before: Vec<String> = self.doc()
                .anim_clips
                .iter()
                .map(|c| c.id.clone())
                .collect();
            // 反向段落已排在佇列裡、尚未進文件快照，先算進 before，
            // 才不會把反向段落誤認成複製出的新段落。
            for exit in self.exits.iter() {
                if let AnimExit::PickClipIfExists(id) = exit {
                    before.push(id.clone());
                }
            }
            self.anim_run(p);
            // 新複製的段落直接選起來
            self.exits.push(AnimExit::PickAddedClip { before });
        }
    }

    /// 參照失效：列出找不到物件的動作，可改成目前選取、暫停或刪除。
    // 參照失效（物件被刪/改名）集中在這裡修復：重新指向或移除，
    // 不讓失效段落默默留在文件裡播放時才爆。
    pub(crate) fn anim_refs_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        let scene = self.doc().anim_scene_nodes();
        let diags = Evaluator::new(&scene, &clip).diags;
        let mut broken: Vec<(String, String)> = Vec::new();
        for d in diags.iter().filter(|d| d.code == DiagCode::MissingTarget) {
            let Some(aid) = d.action_id.clone() else {
                continue;
            };
            if broken.iter().any(|(a, _)| *a == aid) {
                continue;
            }
            let what = d
                .target
                .as_ref()
                .map(|t| t.leaf_id().to_owned())
                .unwrap_or_default();
            broken.push((aid, what));
        }
        if broken.is_empty() {
            return;
        }
        ui.label(
            RichText::new(
                self.tr_args("panel.anim.broken", &[("count", &broken.len().to_string())]),
            )
            .strong()
            .color(WARN),
        );
        let has_targets = !self.anim_selection_targets().is_empty();
        let mut planned = None;
        for (aid, what) in &broken {
            let label = clip
                .find_action(aid)
                .map(|a| {
                    let k = self.tr(crate::anim_ctrl::kind_key(&a.kind)).to_owned();
                    if a.name.is_empty() {
                        k
                    } else {
                        format!("{k}「{}」", a.name)
                    }
                })
                .unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.broken_row",
                        &[("action", &label), ("target", what)],
                    ))
                    .size(11.0),
                );
                if ui
                    .add_enabled(
                        has_targets,
                        egui::Button::new(self.tr("panel.anim.retarget")).small(),
                    )
                    .clicked()
                {
                    let specs = self.anim_target_specs();
                    planned = Some(self.anim_retarget_missing(&clip, aid, &specs));
                }
                if ui
                    .small_button(self.tr("panel.anim.pause_action"))
                    .clicked()
                {
                    planned = Some(ops::action_edit(
                        self.doc(),
                        edit_only(&clip.id, aid, |e| e.disabled = Some(true)),
                    ));
                }
                if ui.small_button(self.tr("panel.anim.delete")).clicked() {
                    planned = Some(ops::action_delete(
                        self.doc(),
                        &clip.id,
                        std::slice::from_ref(aid),
                    ));
                }
            });
        }
        if let Some(p) = planned {
            self.anim_run(p);
        }
    }

    /// 把失效的目標換成目前選取（其餘仍存在的目標保留）。
    fn anim_retarget_missing(
        &self,
        clip: &AnimClip,
        aid: &str,
        specs: &[ops::TargetSpec],
    ) -> Result<Command, ApiError> {
        let scene = self.doc().anim_scene_nodes();
        let Some(mut a) = clip.find_action(aid).cloned() else {
            return ops::action_delete(self.doc(), &clip.id, &[aid.to_owned()]);
        };
        a.targets.retain(|t| scene.nodes.contains_key(t));
        for s in specs {
            let t = s.target();
            if !a.targets.contains(&t) {
                a.targets.push(t);
            }
        }
        ops::replace_action(self.doc(), &clip.id, a)
    }
}

/// 目前選取的物件當動畫目標的判定本體（ctx 與 adapter 共用）。
pub(crate) fn anim_selection_targets_for(
    selected_instance: Option<(&str, &str)>,
    selection: &[String],
) -> Vec<AnimTarget> {
    if let Some((aid, iid)) = selected_instance
        && selection.len() == 1
        && selection[0] == aid
    {
        return vec![AnimTarget::instance(aid, iid)];
    }
    selection.iter().map(AnimTarget::node).collect()
}

/// 只改一兩個欄位的 `ActionEdit`。
fn edit_only<'a>(
    clip_id: &'a str,
    action_id: &'a str,
    f: impl FnOnce(&mut ops::ActionEdit<'a>),
) -> ops::ActionEdit<'a> {
    let mut e = ops::ActionEdit {
        clip_id,
        action_id,
        name: None,
        targets: None,
        motion: None,
        frame: None,
        duration: None,
        start: None,
        delay: None,
        easing: None,
        reversed: None,
        disabled: None,
    };
    f(&mut e);
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use geom::{PrimKind, Transform};

    fn recorded(app: &mut App) -> (String, AnimClip) {
        app.exec(Command::AddPrim {
            kind: PrimKind::Box,
            params: Default::default(),
            t: Transform::default(),
        });
        let id = app.selection()[0].clone();
        app.anim_start_recording(false);
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [80.0, 0.0, 0.0],
        });
        app.exec(Command::Translate {
            ids: vec![id.clone()],
            delta: [0.0, 50.0, 0.0],
        });
        app.anim_stop_recording();
        let clip = app.doc().anim_clips[0].clone();
        app.anim.clip = Some(clip.id.clone());
        (id, clip)
    }

    fn frame(app: &mut App) {
        let ctx = egui::Context::default();
        app.anim_tick(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.anim_panel_ui(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn panel_draws_without_action_editor() {
        // 0.33.6：動作編輯面板已移除，面板照常畫出（段落／播放／時間軸／工具）。
        let mut app = App::new();
        let (_, _clip) = recorded(&mut app);
        frame(&mut app);
    }

    #[test]
    fn edits_from_the_panel_are_single_undo_steps() {
        let mut app = App::new();
        let (_, clip) = recorded(&mut app);
        let mut a = clip.actions[0].clone();
        a.duration = 3.0;
        a.start = geom::anim::StartRule::WithPrevious;
        let planned = ops::replace_action(app.doc(), &clip.id, a);
        app.anim_run(planned);
        let now = app.doc().anim_clip(&clip.id).unwrap().clone();
        assert_eq!(now.actions[0].duration, 3.0);
        app.exec(Command::Undo);
        assert_eq!(app.doc().anim_clip(&clip.id).unwrap(), &clip);

        let ids: Vec<String> = clip.actions.iter().map(|a| a.id.clone()).collect();
        let planned = ops::group(app.doc(), &clip.id, &ids, None);
        app.anim_run(planned);
        assert_eq!(
            app.doc().anim_clip(&clip.id).unwrap().actions.len(),
            1
        );
        assert_eq!(
            clip_duration(app.doc().anim_clip(&clip.id).unwrap()),
            clip_duration(&clip)
        );
        app.exec(Command::Undo);
        assert_eq!(app.doc().anim_clip(&clip.id).unwrap(), &clip);

        // 數值不正確時不改文件
        let mut bad = clip.actions[0].clone();
        bad.duration = 0.0;
        let planned = ops::replace_action(app.doc(), &clip.id, bad);
        app.anim_run(planned);
        assert_eq!(app.doc().anim_clip(&clip.id).unwrap(), &clip);
    }

    #[test]
    fn reverse_clip_from_the_panel_selects_the_new_clip() {
        let mut app = App::new();
        let (id, clip) = recorded(&mut app);
        let (cmd, _) = ops::clip_reverse(app.doc(), &clip.id, Some("關")).unwrap();
        app.exec(cmd);
        let rev = app.doc().anim_clips[1].clone();
        let total = clip_duration(&clip);
        let target = AnimTarget::node(&id);
        for t in [0.0, 0.4, 1.0, 1.7, total] {
            let (_, a, _) = app.doc().anim_pose(&rev.id, t).unwrap();
            let (_, b, _) = app.doc().anim_pose(&clip.id, total - t).unwrap();
            for k in 0..16 {
                assert!((a.local[&target][k] - b.local[&target][k]).abs() < 1e-9);
            }
        }
    }
}
