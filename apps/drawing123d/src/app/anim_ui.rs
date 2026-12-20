//! anim UI adapter：組 AnimCtx（anim 狀態＋唯讀 core＋出口佇列），
//! 段落接縫依序執行出口。anim 模組只碰自己狀態與 core，
//! 改文件/狀態列/開對話框都經出口回到 App，Undo 順序不變。

use automation::ApiError;
use eframe::egui::{self, RichText, Ui};
use geom::anim::timing::clip_duration;
use geom::anim::AnimTarget;
use session::Command;
use ui_kit::{LIGHT_CAD, num_field_value};

use crate::anim::path_ui::PathEdit;
use crate::anim::{anim_selection_targets_for, AnimCore, AnimCtx, AnimExit};
use super::state::App;

impl App {
    /// 組 context 跑一段 anim UI，結束後依序執行出口。
    fn with_anim_ctx<R>(&mut self, f: impl FnOnce(&mut AnimCtx<'_>) -> R) -> R {
        // 爆炸百分比要讀 anim/assembly，先算好再借 anim 狀態。
        let explode_percent = self.explode_percent();
        let frames_busy = self.frames_job.is_some();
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
                AnimExit::OpenAnimExport { html } => self.open_anim_export(html, None),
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
    /// 段落列表：head -> 物理 poll -> 物理本體 -> rows，
    /// 每段之間 flush 出口，後段看到的是前段套用後的文件。
    pub(crate) fn anim_clip_list_ui(&mut self, ui: &mut Ui) {
        let has_clips = self.with_anim_ctx(|ctx| ctx.anim_clip_list_head(ui));
        self.with_anim_ctx(|ctx| ctx.physics_poll_job());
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

    pub(crate) fn anim_collision_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.anim_collision_overlay_ui(ctx, stage));
    }

    pub(crate) fn explode_arrows_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.explode_arrows_overlay_ui(ctx, stage));
    }

    pub(crate) fn physics_bounce_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        self.with_anim_ctx(|c| c.physics_bounce_overlay_ui(ctx, stage));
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
}
