//! 逐動作「碰到就停」：片段列的勾選框、背景計算停點、播放前守門。
//! 勾選與停點時間一起寫入文件（一個復原步驟）；桌面在背景執行緒算，
//! WASM 同步算。

use super::AnimCtx;
use automation::collision::{CollisionOptions, Control, StopOutcome};
use eframe::egui::{self, RichText, Ui};
use geom::anim::{ActionKind, AnimClip, touch};
use session::Command;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use ui_kit::LIGHT_CAD;
use ui_kit::icons::{Icons, tool_tile};

use crate::app::anim_tile;

#[derive(Default)]
pub(crate) struct StopState {
    job: Option<Receiver<Result<StopOutcome, String>>>,
    /// 開始計算時文件裡的段落簽名：算完時段落已改就丟掉結果。
    base: u64,
    ctl: Option<Arc<Control>>,
    /// 上次算完的段落簽名：相同就不用重算。
    checked: Option<u64>,
    lines: Vec<String>,
}

impl StopState {
    pub(crate) fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// 一個動作能不能設「碰到就停」、現在有沒有開（含舊檔的整段停點）。
fn stop_state(clip: &AnimClip, action_id: &str) -> (bool, bool) {
    let Some(action) = clip.find_action(action_id) else {
        return (false, false);
    };
    let usable = !matches!(
        action.kind,
        ActionKind::Group { .. } | ActionKind::Sampled { .. } | ActionKind::Dwell
    );
    (usable, action.stop.is_some() || touch::legacy_stopped(clip, action_id))
}

impl AnimCtx<'_> {
    /// 段落內容＋檢查參數的簽名（不含停點時間）。
    fn anim_stop_signature(&self, clip: &AnimClip) -> u64 {
        let mut bare = clip.clone();
        touch::clear_stop_times(&mut bare);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bare.id.hash(&mut h);
        format!("{:?}", bare.actions).hash(&mut h);
        format!("{:?}", bare.start_poses).hash(&mut h);
        bare.play.stop_at.map(f64::to_bits).hash(&mut h);
        self.state.collision_tol.to_bits().hash(&mut h);
        self.state.collision_ignore.hash(&mut h);
        (self.state.collision_shape as u8).hash(&mut h);
        h.finish()
    }

    /// 播放前：有開「碰到就停」而內容改過（或還沒算過）就先算，
    /// 回傳 true 表示這次先不播。
    pub(crate) fn anim_collision_gate_play(&mut self) -> bool {
        let Some(clip) = self.anim_clip() else {
            return false;
        };
        if !touch::has_stops(&clip) {
            return false;
        }
        if self.state.stop.running() {
            return true;
        }
        if self.state.stop.checked == Some(self.anim_stop_signature(&clip)) {
            return false;
        }
        self.anim_stop_run(clip);
        true
    }

    /// 片段列的「碰到就停」勾選框與目前停點說明。
    pub(super) fn anim_stop_toggle_ui(&mut self, ui: &mut Ui, clip: &AnimClip, action_id: &str) {
        let Some(action) = clip.find_action(action_id) else {
            return;
        };
        let (usable, mut on) = stop_state(clip, action_id);
        let running = self.state.stop.running();
        let changed = ui
            .add_enabled(
                usable && !running,
                egui::Checkbox::new(&mut on, self.tr("panel.anim.collision_stop")),
            )
            .on_disabled_hover_text(self.tr(if running {
                "panel.anim.stop_running"
            } else {
                "panel.anim.stop_unavailable"
            }))
            .changed();
        if let Some(stop) = action.stop {
            let text = match stop.at {
                Some(at) => self.tr_args("panel.anim.stop_at", &[("t", &format!("{at:.2}"))]),
                // 算過仍沒有時間＝沒有碰到；否則是改過內容、還沒重算。
                None if self.state.stop.checked == Some(self.anim_stop_signature(clip)) => {
                    self.tr("panel.anim.stop_no_contact").to_owned()
                }
                None => self.tr("panel.anim.stop_pending").to_owned(),
            };
            ui.label(RichText::new(text).size(11.0).color(LIGHT_CAD.muted));
        }
        if changed {
            self.anim_stop_set(clip, action_id, on);
        }
    }

    /// 底部工具列的「碰到就停」：切換時間軸上選取的那個片段。
    pub(crate) fn anim_stop_tile_ui(&mut self, ui: &mut Ui, icons: &Icons) {
        let running = self.state.stop.running();
        let picked = self.anim_clip().filter(|_| self.state.rec.is_none()).and_then(|clip| {
            let [id] = self.state.sel.as_slice() else {
                return None;
            };
            clip.find_action(id)?;
            Some((clip.clone(), id.clone()))
        });
        let (usable, on) = picked.as_ref().map_or((false, false), |(clip, id)| stop_state(clip, id));
        let tile = anim_tile("anim-touch", self.tr("panel.anim.collision_stop"), on, usable && !running);
        let tip = self.tr(if running {
            "panel.anim.stop_running"
        } else if picked.is_none() {
            "panel.anim.bar_stop_pick"
        } else if usable {
            "panel.anim.bar_stop_tip"
        } else {
            "panel.anim.stop_unavailable"
        });
        let resp = tool_tile(ui, icons, tile).on_hover_text(tip);
        if resp.clicked()
            && let Some((clip, id)) = picked
        {
            self.anim_stop_set(&clip, &id, !on);
        }
    }

    /// 開關一個動作的「碰到就停」：要停就先算停點再寫入，關掉則直接寫入。
    fn anim_stop_set(&mut self, clip: &AnimClip, action_id: &str, on: bool) {
        let mut next = clip.clone();
        touch::adopt_legacy_stop(&mut next);
        touch::set_stop(&mut next, action_id, on);
        if touch::has_stops(&next) {
            self.anim_stop_run(next);
        } else {
            self.state.stop.lines.clear();
            self.queue_exec(Command::UpsertAnimClip { clip: next });
        }
    }

    /// 進度、取消與找到的停點。
    pub(super) fn anim_stop_status_ui(&mut self, ui: &mut Ui) {
        if self.state.stop.running() {
            ui.horizontal(|ui| {
                ui.label(self.tr("panel.anim.stop_running"));
                if ui.button(self.tr("panel.anim.collision_cancel")).clicked()
                    && let Some(ctl) = &self.state.stop.ctl
                {
                    ctl.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            });
        }
        for line in &self.state.stop.lines {
            ui.label(RichText::new(line).size(11.5));
        }
    }

    /// `next` 是要寫入的段落（可能含剛切換的勾選），算好停點再一次寫入。
    fn anim_stop_run(&mut self, next: AnimClip) {
        let base = match self.anim_clip() {
            Some(current) => self.anim_stop_signature(&current),
            None => return,
        };
        self.state.stop.base = base;
        let ctl = Arc::new(Control::default());
        self.state.stop.ctl = Some(ctl.clone());
        let opts = CollisionOptions {
            tolerance_mm: self.state.collision_tol,
            ignore: self
                .state
                .collision_ignore
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            shape_mode: self.state.collision_shape,
            control: Some(ctl),
            ..Default::default()
        };
        let doc = self.doc().clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.state.stop.job = Some(rx);
        let work = move || {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            let r = automation::collision::resolve_stops(&doc, &mut api.kernel, &next, &opts)
                .map_err(|e| e.message);
            let _ = tx.send(r);
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(work);
        #[cfg(target_arch = "wasm32")]
        {
            work();
            self.anim_stop_poll_job();
        }
    }

    /// 收背景結果（底部工具列每幀經 `collision_poll_job` 呼叫）。
    pub(super) fn anim_stop_poll_job(&mut self) {
        let Some(rx) = &self.state.stop.job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.state.stop.job = None;
                return;
            }
        };
        self.state.stop.job = None;
        self.state.stop.ctl = None;
        match result {
            Ok(outcome) => self.anim_stop_apply(outcome),
            Err(e) => self.queue_set_err(e),
        }
    }

    fn anim_stop_apply(&mut self, outcome: StopOutcome) {
        let Some(current) = self.anim_clip() else {
            return;
        };
        if outcome.cancelled
            || current.id != outcome.clip.id
            || self.anim_stop_signature(&current) != self.state.stop.base
        {
            return;
        }
        self.state.stop.checked = Some(self.anim_stop_signature(&outcome.clip));
        let mut lines: Vec<String> = outcome
            .hits
            .iter()
            .map(|h| {
                self.tr_args("panel.anim.stop_hit", &[("a", &h.a_name), ("b", &h.b_name)])
            })
            .collect();
        lines.extend(outcome.undetermined.iter().cloned());
        self.state.stop.lines = lines;
        // 舞台標出最早的接觸點，時間跳到那一刻。
        let first = outcome.hits.iter().min_by(|a, b| a.time.total_cmp(&b.time));
        self.state.collision_marker = first.map(|h| {
            (
                h.time,
                h.point,
                format!("{} \u{2194} {}", h.a_name, h.b_name),
            )
        });
        if let Some(h) = first {
            self.state.physics_preview = None;
            self.state.t = h.time;
            self.state.set_clock(h.time);
            self.state.previewing = true;
            self.state.playing = false;
        }
        if current != outcome.clip {
            self.queue_exec(Command::UpsertAnimClip { clip: outcome.clip });
        }
    }
}
