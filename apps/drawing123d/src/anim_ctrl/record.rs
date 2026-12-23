//! 錄製：指令檢查、步驟記錄、開始／停止與錄製列。

use super::{AnimCtrlAfter, AnimCtrlCtx, AnimCtrlExit, REC_BAR_ID, RecKind, RecStep, Recorder, anim_rec_instance_for};
use crate::app::{SessionSnapshot, anim_tile};
use doc::Doc;
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::math::M4;
use geom::anim::record::{StepHint, derive_step};
use geom::anim::{AnimAction, AnimClip, AnimScene, AnimTarget, PlaySettings, StartPose};
use glam::{DMat4, DQuat, DVec3};
use session::Command;
use ui_kit::LIGHT_CAD;
use ui_kit::icons::{Icons, tool_tile};

/// 錄下一步操作的預設時長（秒）。
const STEP_SECONDS: f64 = 1.0;

/// 世界座標中的變換 `delta` 作用在組裝實例上：新的實例矩陣 `A⁻¹·Δ·A·M`。
fn instance_after(asm_world: DMat4, inst: &M4, delta: DMat4) -> M4 {
    (asm_world.inverse() * delta * asm_world * DMat4::from_cols_array(inst)).to_cols_array()
}

impl<'a> AnimCtrlCtx<'a> {
    /// 錄製中選到的組裝實例：選取只有一個組裝、樹狀選了其中一個實例時。
    pub(crate) fn anim_rec_instance(&self) -> Option<(String, String)> {
        anim_rec_instance_for(
            self.state.rec.is_some(),
            self.selected_instance.clone(),
            self.selection,
        )
    }

    /// 錄製中送指令前的檢查：只允許擺放類指令；組裝裡選了單一零件時把移動、
    /// 旋轉改成只動那個零件。回傳要實際執行的指令。
    pub(crate) fn anim_guard(&mut self, cmd: Command) -> Result<Command, String> {
        let Some(rec) = self.state.rec.as_ref() else {
            return Ok(cmd);
        };
        let inst = self.anim_rec_instance();
        let asm_world = |doc: &Doc, aid: &str| {
            doc
                .anim_scene_nodes()
                .rest_world(&AnimTarget::node(aid))
                .map(|m| DMat4::from_cols_array(&m))
        };
        let inst_matrix = |doc: &Doc, aid: &str, iid: &str| {
            doc
                .assembly(aid)
                .and_then(|a| a.instances.iter().find(|i| i.id == iid))
                .map(|i| i.matrix)
        };
        let mut hint = None;
        let out = match cmd {
            Command::Undo if rec.steps.is_empty() => {
                return Err(self.tr("err.anim.rec_undo_start").to_owned());
            }
            Command::Redo if rec.redo.is_empty() => {
                return Err(self.tr("err.anim.rec_redo").to_owned());
            }
            Command::Undo | Command::Redo => cmd,
            Command::Translate { ids, delta } => match &inst {
                Some((aid, iid)) if ids.len() == 1 && &ids[0] == aid => {
                    let (Some(aw), Some(m)) = (asm_world(self.doc(), aid), inst_matrix(self.doc(), aid, iid))
                    else {
                        return Err(self.tr("err.anim.rec_instance").to_owned());
                    };
                    Command::SetInstanceMatrix {
                        assembly_id: aid.clone(),
                        instance_id: iid.clone(),
                        matrix: instance_after(
                            aw,
                            &m,
                            DMat4::from_translation(DVec3::from_array(delta)),
                        ),
                    }
                }
                _ => Command::Translate { ids, delta },
            },
            Command::Rotate {
                ids,
                axis,
                angle_deg,
                pivot,
            } => {
                let on_instance =
                    matches!(&inst, Some((aid, _)) if ids.len() == 1 && &ids[0] == aid);
                let targets = match (&inst, on_instance) {
                    (Some((aid, iid)), true) => vec![AnimTarget::instance(aid, iid)],
                    _ => ids.iter().map(AnimTarget::node).collect(),
                };
                hint = Some(StepHint::Rotate {
                    axis_world: axis,
                    angle_deg,
                    pivot_world: pivot,
                    targets,
                });
                match (&inst, on_instance) {
                    (Some((aid, iid)), true) => {
                        let (Some(aw), Some(m)) =
                            (asm_world(self.doc(), aid), inst_matrix(self.doc(), aid, iid))
                        else {
                            return Err(self.tr("err.anim.rec_instance").to_owned());
                        };
                        let ax = DVec3::from_array(axis).normalize_or_zero();
                        if ax == DVec3::ZERO {
                            return Err(self.tr("err.anim.rec_instance").to_owned());
                        }
                        let p = DVec3::from_array(pivot);
                        let delta = DMat4::from_translation(p)
                            * DMat4::from_quat(DQuat::from_axis_angle(ax, angle_deg.to_radians()))
                            * DMat4::from_translation(-p);
                        Command::SetInstanceMatrix {
                            assembly_id: aid.clone(),
                            instance_id: iid.clone(),
                            matrix: instance_after(aw, &m, delta),
                        }
                    }
                    _ => Command::Rotate {
                        ids,
                        axis,
                        angle_deg,
                        pivot,
                    },
                }
            }
            Command::Scale { ids, .. } if matches!(&inst, Some((aid, _)) if ids.len() == 1 && &ids[0] == aid) =>
            {
                return Err(self.tr("err.anim.rec_instance_scale").to_owned());
            }
            c @ (Command::Scale { .. }
            | Command::SetTransform { .. }
            | Command::Align { .. }
            | Command::SnapFace { .. }
            | Command::SetInstanceMatrix { .. }
            | Command::Copy { .. }) => c,
            _ => return Err(self.tr("err.anim.rec_blocked").to_owned()),
        };
        if let Some(rec) = self.state.rec.as_mut() {
            rec.hint = hint;
        }
        Ok(out)
    }

    /// 指令執行成功後更新錄製步驟。
    pub(crate) fn anim_after_exec(&mut self, kind: RecKind) {
        let pushes = self.core.history_pushes;
        // after 要讀 doc()（借整個 self），先在借 rec 之前算好
        let after = match kind {
            RecKind::Other
                if self
                    .state
                    .rec
                    .as_ref()
                    .is_some_and(|rec| pushes != rec.last_pushes) =>
            {
                Some(self.doc().anim_scene_nodes())
            }
            _ => None,
        };
        let Some(rec) = self.state.rec.as_mut() else {
            return;
        };
        let hint = rec.hint.take();
        match kind {
            RecKind::Undo => {
                if let Some(s) = rec.steps.pop() {
                    rec.redo.push(s);
                }
            }
            RecKind::Redo => {
                if let Some(s) = rec.redo.pop() {
                    rec.steps.push(s);
                }
            }
            RecKind::Other => {
                if let Some(after) = after {
                    let mut next = || doc::new_id("act");
                    let actions = derive_step(
                        rec.current(),
                        &after,
                        hint.as_ref(),
                        &mut next,
                        STEP_SECONDS,
                    );
                    rec.steps.push(RecStep { after, actions });
                    rec.redo.clear();
                }
            }
        }
        rec.last_pushes = pushes;
    }

    /// 指令失敗時丟掉這一步的操作內容。
    pub(crate) fn anim_exec_failed(&mut self) {
        if let Some(rec) = self.state.rec.as_mut() {
            rec.hint = None;
        }
    }

    /// 開始錄製。`append` 為真時接在目前段落後面：先把模型擺到段落終點再錄。
    /// 忙碌檢查在這裡做；收工具、快照、套終點姿態是 session 交易，
    /// 排出口給 adapter 做完再回呼 `anim_begin_recording`，順序不變。
    pub(crate) fn anim_start_recording(&mut self, append: bool) {
        if self.state.rec.is_some() {
            return;
        }
        if self.core.part_editing || self.core.shared_editing {
            self.set_err(self.tr("err.parts.edit_busy").to_owned());
            return;
        }
        self.exits.push(AnimCtrlExit::BeginRecording { append });
    }

    /// adapter 做完錄製前交易（收工具、快照、接續錄製套終點姿態）後
    /// 建立錄製狀態；base 場景在此刻讀文件，才是套完姿態的起點。
    pub(crate) fn anim_begin_recording(
        &mut self,
        snapshot: SessionSnapshot,
        append_to: Option<String>,
    ) {
        self.state.stop_preview();
        self.state.rec = Some(Recorder {
            append_to,
            snapshot,
            base: self.doc().anim_scene_nodes(),
            steps: Vec::new(),
            redo: Vec::new(),
            last_pushes: self.core.history_pushes,
            hint: None,
        });
        self.exits.push(AnimCtrlExit::BumpDocRev);
        self.set_ok(self.tr("msg.anim.rec_started").to_owned());
    }

    /// 取出錄製狀態（adapter 還原快照交易用）。
    pub(crate) fn anim_take_recorder(&mut self) -> Option<Recorder> {
        self.state.rec.take()
    }

    /// 取消錄製：模型回到原位，不存段落。還原交易排出口給 adapter。
    pub(crate) fn anim_cancel_recording(&mut self) {
        if self.state.rec.is_some() {
            self.exits
                .push(AnimCtrlExit::RestoreRecording { stop: false });
        }
    }

    /// 停止錄製：模型回到原位，錄到的動作存成段落（單筆 Undo）。
    /// 還原交易排出口給 adapter，還原後回呼 `anim_finish_stop` 組段落。
    pub(crate) fn anim_stop_recording(&mut self) {
        if self.state.rec.is_some() {
            self.exits
                .push(AnimCtrlExit::RestoreRecording { stop: true });
        }
    }

    /// adapter 還原快照後組段落並排 exec；成功才切目前段落（ExecThen）。
    pub(crate) fn anim_finish_stop(&mut self, rec: Recorder) {
        let actions: Vec<AnimAction> = rec.steps.into_iter().flat_map(|s| s.actions).collect();
        if actions.is_empty() {
            self.set_err(self.tr("msg.anim.rec_empty").to_owned());
            return;
        }
        let scene = self.doc().anim_scene_nodes();
        let clip = match rec
            .append_to
            .as_deref()
            .and_then(|id| self.doc().anim_clip(id))
        {
            Some(old) => {
                let mut clip = old.clone();
                let new_targets: Vec<AnimTarget> = actions
                    .iter()
                    .flat_map(|a| a.all_targets())
                    .filter(|t| clip.start_pose(t).is_none())
                    .collect();
                clip.actions.extend(actions);
                clip.play.stop_at = None; // 接續錄製追加後清除舊碰撞停點
                add_start_poses(&mut clip, &rec.base, &new_targets);
                clip
            }
            None => {
                let n = self.doc().anim_clips.len() + 1;
                let mut clip = AnimClip {
                    id: doc::new_id("clip"),
                    name: self.tr_args("panel.anim.default_name", &[("n", &n.to_string())]),
                    actions,
                    start_poses: Vec::new(),
                    play: PlaySettings::default(),
                };
                let targets = clip.controlled();
                add_start_poses(&mut clip, &scene, &targets);
                clip
            }
        };
        let id = clip.id.clone();
        self.exits.push(AnimCtrlExit::ExecThen(
            Command::UpsertAnimClip { clip },
            AnimCtrlAfter::StopRecording(id),
        ));
    }

    /// 錄製中的浮動控制列（停靠面板收起時也看得到）。
    pub(crate) fn anim_rec_bar_ui(&mut self, ctx: &egui::Context) {
        let Some(rec) = self.state.rec.as_ref() else {
            return;
        };
        let count = rec.action_count();
        let label = self.tr_args("panel.anim.rec_bar", &[("count", &count.to_string())]);
        let hint = self.tr("panel.anim.rec_hint").to_owned();
        let stop = self.tr("panel.anim.stop").to_owned();
        let cancel = self.tr("panel.anim.cancel").to_owned();
        let mut act = None;
        egui::Area::new(egui::Id::unique(REC_BAR_ID))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 96.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(0xFF, 0xF4, 0xF2))
                    .stroke(egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("●").color(Color32::from_rgb(0xD9, 0x3A, 0x2B)));
                            ui.label(RichText::new(label).strong());
                            if ui.button(RichText::new(stop).strong()).clicked() {
                                act = Some(true);
                            }
                            if ui.button(cancel).clicked() {
                                act = Some(false);
                            }
                        });
                        ui.label(RichText::new(hint).size(11.0).color(LIGHT_CAD.muted));
                    });
            });
        match act {
            Some(true) => self.anim_stop_recording(),
            Some(false) => self.anim_cancel_recording(),
            None => {}
        }
    }

    /// 停靠面板「動畫」分頁的錄製中狀態列；錄製中回 true（adapter
    /// 就此停住，不畫段落列表），入口與灰顯與解耦前相同。
    pub(crate) fn anim_recording_panel_ui(&mut self, ui: &mut Ui) -> bool {
        if self.state.rec.is_none() {
            return false;
        }
        ui.label(RichText::new(self.tr("panel.anim.rec_in_panel")).color(LIGHT_CAD.muted));
        ui.horizontal(|ui| {
            if ui
                .button(RichText::new(self.tr("panel.anim.stop")).strong())
                .clicked()
            {
                self.anim_stop_recording();
            }
            if ui.button(self.tr("panel.anim.cancel")).clicked() {
                self.anim_cancel_recording();
            }
        });
        true
    }

    /// 錄製／接續錄製按鈕（底部動畫工具列，入口常駐；
    /// 接續錄製沒選段落時灰顯，理由見 hover 說明）。
    pub(crate) fn anim_record_buttons_ui(&mut self, ui: &mut Ui, icons: &Icons) {
        let record = tool_tile(ui, icons, anim_tile("anim-record", self.tr("panel.anim.record"), false, true))
            .on_hover_text(self.tr("panel.anim.record_tip"));
        let can_append = self.state.clip.is_some();
        let append = tool_tile(
            ui,
            icons,
            anim_tile("anim-append", self.tr("panel.anim.record_append"), false, can_append),
        )
        .on_hover_text(self.tr("panel.anim.record_append_tip"));
        if record.clicked() {
            self.anim_start_recording(false);
        } else if append.clicked() {
            self.anim_start_recording(true);
        }
    }
}

/// 補上新受控目標的起始姿態（錄製起點的局部矩陣）。
fn add_start_poses(clip: &mut AnimClip, scene: &AnimScene, targets: &[AnimTarget]) {
    for t in targets {
        if clip.start_pose(t).is_some() {
            continue;
        }
        if let Some(n) = scene.nodes.get(t) {
            clip.start_poses.push(StartPose {
                target: t.clone(),
                local: n.rest_local,
            });
        }
    }
}
