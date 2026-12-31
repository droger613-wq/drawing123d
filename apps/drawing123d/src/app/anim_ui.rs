//! anim UI adapter：組 AnimCtx（anim 狀態＋唯讀 core＋出口佇列），
//! 段落接縫依序執行出口。anim 模組只碰自己狀態與 core，
//! 改文件/狀態列/開對話框都經出口回到 App，Undo 順序不變。
//! 控制器三檔（anim_ctrl／anim_frames／anim_export_ui）的 adapter 也在
//! 這裡：錄製交易、播放碰撞閘門與匯出提交由 composition root 執行，
//! context 本身不碰 session 與 worker。

use automation::ApiError;
use eframe::egui::{self, RichText, Ui};
use geom::anim::timing::clip_duration;
use geom::anim::AnimTarget;
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};

use crate::anim::path_ui::PathEdit;
use crate::anim::{anim_selection_targets_for, AnimCore, AnimCtx, AnimExit};
use crate::anim_ctrl::{
    AnimSection,
    anim_rec_instance_for, AnimCtrlAfter, AnimCtrlCore, AnimCtrlCtx, AnimCtrlExit, RecKind,
};
use crate::anim_export_ui::AnimExportDialog;
use crate::anim_export_ui::ExportFocus;
use drawing123d_engine::anim_export::{BevyOpts, HtmlOpts};
use drawing123d_engine::direct::WorkerTask;
use std::path::PathBuf;
use super::state::{App, ExportKind};

impl App {
    /// 組 context 跑一段 anim UI，結束後依序執行出口。
    pub(super) fn with_anim_ctx<R>(&mut self, f: impl FnOnce(&mut AnimCtx<'_>) -> R) -> R {
        // 爆炸百分比要讀 anim/assembly，先算好再借 anim 狀態。
        let explode_percent = self.explode_percent();
        let frames_busy = self.anim_output.frames_job.is_some();
        let mut exits: Vec<AnimExit> = Vec::new();
        let result = {
            let mut ctx = AnimCtx {
                state: &mut self.anim,
                core: AnimCore {
                    doc: &self.session.doc,
                    i18n: &self.i18n,
                    selection: &self.session.selection,
                    camera: &self.camera,
                    selected_instance: self
                        .assembly
                        .selected_instance
                        .as_ref()
                        .map(|(a, i)| (a.as_str(), i.as_str())),
                    frames_busy,
                    explode_percent,
                    meshes: &self.meshes,
                    sketch_regions: &self.sketch_regions,
                },
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        self.apply_anim_exits(exits);
        result
    }

    /// 依排隊順序執行出口：exec 順序就是原 UI 的執行順序。
    fn apply_anim_exits(&mut self, exits: Vec<AnimExit>) {
        for exit in exits {
            match exit {
                AnimExit::Exec(cmd) => self.exec(cmd),
                AnimExit::SetOk(msg) => self.set_ok(msg),
                AnimExit::SetErr(msg) => self.set_err(msg),
                AnimExit::OpenAnimExport { html, focus } => self.open_anim_export_for(html, None, focus),
                AnimExit::OpenFramesDialog => self.open_frames_dialog(),
                AnimExit::OpenMp4Dialog => self.open_mp4_dialog(),
                AnimExit::PickClipIfExists(id) => {
                    if self.doc().anim_clip(&id).is_some() {
                        self.with_anim_ctx(|ctx| ctx.anim_pick_clip(id));
                    }
                }
                AnimExit::SetClipIfExists(id) => {
                    if self.doc().anim_clip(&id).is_some() {
                        self.anim.clip = Some(id);
                    }
                }
                AnimExit::PickAddedClip { before } => {
                    let added = self
                        .doc()
                        .anim_clips
                        .iter()
                        .find(|c| !before.contains(&c.id))
                        .map(|c| c.id.clone());
                    if let Some(id) = added {
                        self.with_anim_ctx(|ctx| ctx.anim_pick_clip(id));
                    }
                }
                AnimExit::ClampAnimTime { clip_id } => {
                    if self.anim.clip.as_deref() == Some(clip_id.as_str()) {
                        let total = self
                            .doc()
                            .anim_clip(&clip_id)
                            .map(clip_duration)
                            .unwrap_or(0.0);
                        self.anim.t = self.anim.t.min(total);
                        self.anim.set_clock(self.anim.t);
                    }
                }
            }
        }
    }

    pub(crate) fn anim_zh(&self) -> bool {
        self.lang() == "zh-TW"
    }

    pub(crate) fn anim_run(&mut self, planned: Result<Command, ApiError>) {
        self.with_anim_ctx(|ctx| ctx.anim_run(planned));
    }

    pub(crate) fn anim_selection_targets(&self) -> Vec<AnimTarget> {
        // 唯讀入口：不組 context，用同一套判定 free function。
        anim_selection_targets_for(
            self.assembly
                .selected_instance
                .as_ref()
                .map(|(a, i)| (a.as_str(), i.as_str())),
            self.selection(),
        )
    }

    // 分段 flush 的理由：碰撞/物理結果套用會改文件（停點、烘焙段落），
    // 若整段列表畫完才執行出口，rows 會慢一幀看到新段落。
    // 接縫選在原呼叫順序的天然邊界，畫面順序與灰顯不變。
    /// 段落列表：head -> 錄製鈕 -> 碰撞 -> 物理 poll -> 物理本體 -> rows，
    /// 每段之間 flush 出口，後段看到的是前段套用後的文件。
    pub(crate) fn anim_clip_list_ui(&mut self, ui: &mut Ui) {
        let has_clips = self.with_anim_ctx(|ctx| ctx.anim_clip_list_head(ui));
        self.anim_scroll_to(ui, AnimSection::Collision);
        self.with_anim_ctx(|ctx| ctx.anim_collision_ui(ui));
        self.with_anim_ctx(|ctx| ctx.physics_poll_job());
        self.anim_scroll_to(ui, AnimSection::Physics);
        self.with_anim_ctx(|ctx| ctx.anim_physics_body_ui(ui));
        if has_clips {
            self.with_anim_ctx(|ctx| ctx.anim_clip_list_rows(ui));
        }
    }

    pub(crate) fn anim_refs_ui(&mut self, ui: &mut Ui) {
        self.with_anim_ctx(|ctx| ctx.anim_refs_ui(ui));
    }

    pub(crate) fn anim_timeline_ui(&mut self, ui: &mut Ui) {
        self.with_anim_ctx(|ctx| ctx.anim_timeline_ui(ui));
    }

    /// 底部寬版時間軸：動畫模式中、選到段落且非錄製中就顯示（可收起成標題列），
    /// 在左右停靠面板之前加入，寬度跨整個視窗下方。
    pub(crate) fn anim_timeline_panel_ui(&mut self, ui: &mut Ui) {
        if !self.anim.mode || self.anim.clip.is_none() || self.anim.rec.is_some() {
            return;
        }
        egui::Panel::bottom("anim_timeline_panel")
            .frame(
                egui::Frame::NONE
                    .fill(ui_kit::LIGHT_CAD.panel_bg)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| {
                self.with_anim_ctx(|ctx| ctx.anim_timeline_panel_ui(ui));
            });
    }

    pub(crate) fn anim_path_ui(&mut self, ui: &mut Ui) {
        self.with_anim_ctx(|ctx| ctx.anim_path_ui(ui));
    }

    pub(crate) fn anim_path_picking(&self) -> bool {
        self.anim.path.as_ref().is_some_and(|p| p.picking) && self.anim.rec.is_none()
    }

    pub(crate) fn anim_path_pick(&mut self, orig: glam::Vec3, dir: glam::Vec3, height: f32) {
        self.with_anim_ctx(|ctx| ctx.anim_path_pick(orig, dir, height));
    }

    pub(crate) fn anim_path_edit_existing(&mut self, clip_id: &str, action_id: &str) {
        self.with_anim_ctx(|ctx| ctx.anim_path_edit_existing(clip_id, action_id));
    }

    pub(crate) fn anim_path_commit(&mut self, pe: &PathEdit) -> bool {
        self.with_anim_ctx(|ctx| ctx.anim_path_commit(pe))
    }

    #[cfg(test)]
    pub(crate) fn anim_path_build(&mut self, pe: &PathEdit) -> Result<geom::anim::PathMotion, ApiError> {
        self.with_anim_ctx(|ctx| ctx.anim_path_build(pe))
    }

    pub(crate) fn anim_collision_gate_play(&mut self) -> bool {
        self.with_anim_ctx(|ctx| ctx.anim_collision_gate_play())
    }

    pub(crate) fn anim_role_pick(&mut self, solid_id: Option<&str>) {
        self.with_anim_ctx(|c| c.anim_role_pick(solid_id));
    }

    pub(crate) fn anim_role_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.anim_role_overlay_ui(ctx, stage));
    }

    pub(crate) fn anim_collision_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.anim_collision_overlay_ui(ctx, stage));
    }

    pub(crate) fn explode_arrows_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.explode_arrows_overlay_ui(ctx, stage));
    }

    pub(crate) fn physics_bounce_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.physics_bounce_overlay_ui(ctx, stage));
    }

    pub(crate) fn anim_trial_banner_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.anim_trial_banner_ui(ctx, stage));
    }

    pub(crate) fn anim_path_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.anim_path_overlay_ui(ctx, stage));
    }

    // 外框留在 adapter 的理由：爆炸控制區是 assembly 領域 UI，
    // 與 anim 箭頭/產生按鈕在同一摺疊區交錯；composition root
    // 負責組裝跨領域順序，anim 模組不反過來依賴 assembly。
    /// 爆炸工具區外框：摺疊區內依序是 assembly 爆炸控制區、
    /// anim 箭頭清單、百分比/秒數欄、產生按鈕；執行後 flush
    /// 再畫更新起始姿態，順序與原 anim_tools_ui 相同。
    pub(crate) fn anim_tools_ui(&mut self, ui: &mut Ui) {
        let (mut pct, mut dur, clip_id, regen_ids) =
            self.with_anim_ctx(|ctx| ctx.explode_tools_begin());
        let sec = self.tr("panel.anim.seconds").to_owned();
        let title = self.tr("panel.anim.explode_title").to_owned();
        let mut act = None;
        egui::CollapsingHeader::new(title)
            .id_salt("anim_explode_tools")
            .open(self.anim.focused(AnimSection::Explode).then_some(true))
            .show(ui, |ui| {
                self.explode_controls_ui(ui);
                ui.separator();
                self.with_anim_ctx(|ctx| ctx.explode_arrows_ui(ui));
                ui.separator();
                ui.label(
                    RichText::new(self.tr("panel.anim.explode_tip"))
                        .size(11.0)
                        .color(LIGHT_CAD.muted),
                );
                ui.horizontal(|ui| {
                    if let (Some(new), _) =
                        num_field_value(ui, "explode_pct", pct, 1.0..=300.0, 0, "%", 56.0)
                    {
                        pct = new;
                    }
                    if let (Some(new), _) =
                        num_field_value(ui, "explode_dur", dur, 0.05..=600.0, 2, &sec, 64.0)
                    {
                        dur = new;
                    }
                });
                let now = self.doc().explode_anim_offsets(pct);
                let movers = now
                    .iter()
                    .filter(|(_, v)| v.iter().any(|c| c.abs() > 1e-9))
                    .count();
                if movers == 0 {
                    ui.label(
                        RichText::new(self.tr("panel.anim.explode_none"))
                            .size(11.0)
                            .color(LIGHT_CAD.muted),
                    );
                    return;
                }
                ui.label(
                    RichText::new(self.tr_args(
                        "panel.anim.explode_count",
                        &[("count", &movers.to_string())],
                    ))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
                );
                self.with_anim_ctx(|ctx| {
                    ctx.explode_tools_buttons(ui, clip_id.is_some(), &mut act)
                });
                if regen_ids.is_some() {
                    let changed = self.with_anim_ctx(|ctx| ctx.explode_regen_changed(&now));
                    if let Some(changed) = changed {
                        self.with_anim_ctx(|ctx| ctx.explode_regen_button(ui, changed, &mut act));
                    }
                }
            });
        self.anim.explode = Some((pct, dur));
        if let Some(act) = act {
            let regen_ref = regen_ids
                .as_ref()
                .map(|(cid, aid)| (cid.as_str(), aid.as_str()));
            self.with_anim_ctx(|ctx| {
                ctx.explode_tools_exec(act, pct, dur, clip_id.as_deref(), regen_ref)
            });
        }
        self.with_anim_ctx(|ctx| ctx.anim_update_start_ui(ui));
    }

    /// 組控制器 context 跑一段錄製／播放／連續圖／匯出操作，
    /// 結束後依序執行出口。core 蒸餾值先算好，避免借用衝突。
    pub(crate) fn with_anim_ctrl_ctx<R>(&mut self, f: impl FnOnce(&mut AnimCtrlCtx<'_>) -> R) -> R {
        let core = AnimCtrlCore {
            doc: &self.session.doc,
            i18n: &self.i18n,
            doc_rev: self.doc_rev,
            history_pushes: self.session.history.pushes(),
            part_editing: self.session.part_editing().is_some(),
            shared_editing: self.session.shared_hole_editing().is_some(),
            sketch_active: self.sketch_session.is_some(),
            feature_active: self.feature_session.is_some(),
            vp_px: self.vp_px,
            view: self.view,
            save_name_open: self.file.save_name_dialog.is_some(),
        };
        let mut exits: Vec<AnimCtrlExit> = Vec::new();
        let result = {
            let mut ctx = AnimCtrlCtx {
                state: &mut self.anim,
                frames_dialog: &mut self.anim_output.frames_dialog,
                frames_job: &mut self.anim_output.frames_job,
                anim_export_dialog: &mut self.anim_output.anim_export_dialog,
                camera: &mut self.camera,
                selection: &mut self.session.selection,
                selected_instance: &mut self.assembly.selected_instance,
                sub_sel: &mut self.sub_sel,
                hover_sub: &mut self.hover_sub,
                hovered_top_id: &mut self.hovered_top_id,
                core,
                exits: &mut exits,
            };
            f(&mut ctx)
        };
        self.apply_anim_ctrl_exits(exits);
        result
    }

    /// 「開始播放」的出口：模擬預覽與碰撞閘門都放行才開始播。
    pub(crate) fn apply_play_gate(&mut self, total: f64, loop_once: bool) {
        // 模擬預覽暫停在中途時接著看預覽，不跑段落的碰撞檢查。
        if self.anim.resume_or_drop_physics_preview() || self.anim_collision_gate_play() {
            return;
        }
        // 停在終點（播一次）時從頭播
        if loop_once && self.anim.t >= total - 1e-9 {
            self.anim.t = 0.0;
        }
        self.anim.set_clock(self.anim.t);
        self.anim.playing = true;
        self.anim.previewing = true;
        self.anim.solo = false;
    }

    /// 依排隊順序執行控制器出口：錄製交易（收工具／快照／還原）、
    /// 播放碰撞閘門、擷取請求與匯出提交都在這裡回到 App，
    /// 時點與解耦前逐行執行相同。
    fn apply_anim_ctrl_exits(&mut self, exits: Vec<AnimCtrlExit>) {
        for exit in exits {
            match exit {
                AnimCtrlExit::SetOk(msg) => self.set_ok(msg),
                AnimCtrlExit::SetErr(msg) => self.set_err(msg),
                AnimCtrlExit::Exec(cmd) => self.exec(cmd),
                AnimCtrlExit::ExecThen(cmd, after) => {
                    self.exec(cmd);
                    match after {
                        AnimCtrlAfter::StopRecording(id) => {
                            if !self.status_is_err() {
                                self.anim.clip = Some(id);
                                self.anim.t = 0.0;
                                self.anim.set_clock(0.0);
                            }
                        }
                    }
                }
                AnimCtrlExit::BumpDocRev => {
                    self.doc_rev = self.doc_rev.wrapping_add(1);
                }
                AnimCtrlExit::BeginRecording { append } => {
                    self.travel_stop();
                    self.cancel_modes_for_recording();
                    let snapshot = self.recording_snapshot();
                    let mut append_to = None;
                    if append {
                        let Some(id) = self.anim.clip.clone() else {
                            continue;
                        };
                        let Some(clip) = self.doc().anim_clip(&id).cloned() else {
                            continue;
                        };
                        let end = clip_duration(&clip);
                        // 擺到終點：不進歷程，停止或取消時整份還原
                        self.apply_anim_pose_at(&id, end);
                        append_to = Some(clip.id);
                    }
                    self.with_anim_ctrl_ctx(|ctx| {
                        ctx.anim_begin_recording(snapshot, append_to)
                    });
                }
                AnimCtrlExit::RestoreRecording { stop } => {
                    let rec = self.with_anim_ctrl_ctx(|ctx| ctx.anim_take_recorder());
                    if let Some(rec) = rec {
                        self.restore_recording_snapshot(rec.snapshot());
                        self.gizmo.drag = None;
                        self.doc_rev = self.doc_rev.wrapping_add(1);
                        if stop {
                            self.with_anim_ctrl_ctx(|ctx| ctx.anim_finish_stop(rec));
                        } else {
                            self.set_ok(self.tr("msg.anim.rec_cancelled").to_owned());
                        }
                    }
                }
                AnimCtrlExit::PlayGate { total, loop_once } => self.apply_play_gate(total, loop_once),
                AnimCtrlExit::RequestCapture(req) => self.chrome.request_capture(req),
                AnimCtrlExit::ExportGlbStatic(path) => self.export_glb_static(path),
                AnimCtrlExit::SubmitAnimExport {
                    path,
                    html,
                    lang,
                    style,
                    bevy,
                    plan,
                    guide,
                    msg,
                } => {
                    let kind = if bevy.is_some() {
                        ExportKind::Bevy
                    } else if html {
                        ExportKind::Html
                    } else {
                        ExportKind::Glb
                    };
                    let Some(path) = self.export_path(path, kind) else {
                        continue;
                    };
                    let bevy = bevy.map(|(part, play)| {
                        let source = self.session.doc.to_project_json()?;
                        Ok::<_, String>(BevyOpts { part, play, source })
                    });
                    let bevy = match bevy.transpose() {
                        Ok(bevy) => bevy,
                        Err(e) => {
                            self.set_err(e);
                            continue;
                        }
                    };
                    let html = html.then(|| HtmlOpts {
                        title: path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Drawing123D")
                            .to_owned(),
                        lang,
                        style,
                        clips: plan.animations.iter().map(|a| a.extras.clone()).collect(),
                        interact: plan.interact,
                        faces: plan.faces,
                        camera: plan.camera,
                        guide,
                        acts: plan.acts,
                        bevy,
                        scenes: None,
                    });
                    let physics = plan.physics && html.is_some();
                    let task = WorkerTask::ExportAnim {
                        path,
                        meshes: plan.meshes,
                        nodes: plan.nodes,
                        animations: plan.animations,
                        linear: 0.1,
                        html,
                    };
                    if physics { self.export_with_physics(task) } else { self.worker.submit(task) }
                    self.set_ok(msg);
                }
                AnimCtrlExit::SubmitScenesExport { path, lang, style, plan, msg } => {
                    if let Some(path) = self.export_path(path, ExportKind::Html) {
                        self.export_all_scenes(path, lang, style, plan);
                        self.set_ok(msg);
                    }
                }
            }
        }
    }

    /// 錄製前收起進行中的工具（草圖、特徵、排列、待放置形體）。
    pub(super) fn cancel_modes_for_recording(&mut self) {
        self.cancel_place();
        self.input.armed = None;
        self.arrange = None;
        self.feature_session = None;
        self.feature_preview = None;
        if self.sketch_session.is_some() {
            self.sketch_session = None;
        }
    }

    pub(crate) fn anim_rec_instance(&self) -> Option<(String, String)> {
        anim_rec_instance_for(
            self.anim.rec.is_some(),
            self.assembly.selected_instance.clone(),
            &self.session.selection,
        )
    }

    pub(crate) fn anim_guard(&mut self, cmd: Command) -> Result<Command, String> {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_guard(cmd))
    }

    pub(crate) fn anim_after_exec(&mut self, kind: RecKind) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_after_exec(kind));
    }

    pub(crate) fn anim_exec_failed(&mut self) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_exec_failed());
    }

    pub(crate) fn anim_start_recording(&mut self, append: bool) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_start_recording(append));
    }

    pub(crate) fn anim_cancel_recording(&mut self) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_cancel_recording());
    }

    pub(crate) fn anim_stop_recording(&mut self) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_stop_recording());
    }

    pub(crate) fn anim_tick(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.anim_tick(ctx));
    }

    pub(crate) fn anim_rec_bar_ui(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.anim_rec_bar_ui(ctx));
    }

    /// 停靠面板右側「動畫」分頁：錄製中只畫狀態列；其餘依原順序
    /// 組裝段落列表（含錄製按鈕）、參照、播放、時間軸、路徑與爆炸工具，
    /// 跨 context 的順序由 adapter 負責，入口位置不變。
    pub(crate) fn anim_panel_ui(&mut self, ui: &mut Ui) {
        if self.with_anim_ctrl_ctx(|ctx| ctx.anim_recording_panel_ui(ui)) {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("anim_panel_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.anim_clip_list_ui(ui);
                if self.anim.clip.is_some() {
                    ui.separator();
                    self.anim_refs_ui(ui);
                    self.with_anim_ctrl_ctx(|ctx| ctx.anim_playback_ui(ui));
                    self.anim_timeline_ui(ui);
                }
                // 沿路徑移動在前，爆炸圖移到最下方（0.33.6）。
                ui.separator();
                self.anim_scroll_to(ui, AnimSection::Path);
                self.anim_path_ui(ui);
                ui.separator();
                self.anim_scroll_to(ui, AnimSection::Explode);
                self.anim_tools_ui(ui);
            });
        // 捲動要求用完幾幀就清掉，之後使用者可以自由捲動。
        self.anim.focus = self.anim.focus.and_then(|(s, n)| n.checked_sub(1).map(|n| (s, n)));
    }

    fn anim_scroll_to(&self, ui: &mut Ui, section: AnimSection) {
        if self.anim.focused(section) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
    }

    /// 播放列入口（面板組裝與測試共用原名）。
    pub(crate) fn anim_playback_ui(&mut self, ui: &mut Ui) {
        self.with_anim_ctrl_ctx(|ctx| ctx.anim_playback_ui(ui));
    }

    pub(crate) fn open_frames_dialog(&mut self) {
        self.with_anim_ctrl_ctx(|ctx| ctx.open_frames_dialog());
    }

    pub(crate) fn open_mp4_dialog(&mut self) {
        self.with_anim_ctrl_ctx(|ctx| ctx.open_mp4_dialog());
    }

    pub(crate) fn frames_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.frames_dialog_ui(ctx));
    }

    pub(crate) fn frames_tick(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.frames_tick(ctx));
    }

    pub(crate) fn frames_progress_ui(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.frames_progress_ui(ctx));
    }

    pub(crate) fn frames_job_id(
        &self,
        clip: &geom::anim::AnimClip,
        size: (u32, u32),
        fps: geom::anim::frames::Fps,
        camera: &viewport::Camera,
    ) -> String {
        crate::anim_frames::frames_job_id_for(
            &self.session.doc,
            self.view,
            clip,
            size,
            fps,
            camera,
        )
    }

    pub(crate) fn open_anim_export(&mut self, html: bool, path: Option<PathBuf>) {
        self.open_anim_export_for(html, path, ExportFocus::All);
    }

    pub(crate) fn open_anim_export_for(&mut self, html: bool, path: Option<PathBuf>, focus: ExportFocus) {
        self.travel_stop();
        self.with_anim_ctrl_ctx(|ctx| ctx.open_anim_export(html, path, focus));
    }

    pub(crate) fn anim_export_dialog_ui(&mut self, ctx: &egui::Context) {
        self.with_anim_ctrl_ctx(|c| c.anim_export_dialog_ui(ctx));
    }

    pub(crate) fn run_anim_export(&mut self, d: AnimExportDialog) {
        self.with_anim_ctrl_ctx(|ctx| ctx.run_anim_export(d));
    }
}
