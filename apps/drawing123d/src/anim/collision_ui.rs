//! 碰撞檢查面板與舞台標記：首次接觸預覽、干涉複核、碰到就停。
//! 桌面在背景執行緒算，WASM 同步算；結果套用回段落停止點。

use super::AnimCtx;
use eframe::egui::{self, Color32, RichText, Ui};
use session::Command;

impl AnimCtx<'_> {
    /// 收背景碰撞檢查結果。底部工具列每幀也會呼叫：停靠面板收起時，
    /// 「碰到就停」的播放前檢查仍要收得到結果。
    pub(crate) fn collision_poll_job(&mut self) {
        // 收背景結果。
        if let Some(rx) = &self.state.collision_job {
            match rx.try_recv() {
                Ok(Ok(report)) => {
                    self.state.collision_job = None;
                    self.state.collision_ctl = None;
                    self.anim_collision_apply(report);
                }
                Ok(Err(e)) => {
                    self.state.collision_job = None;
                    self.state.collision_ctl = None;
                    self.queue_set_err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.state.collision_job = None;
                    self.state.collision_ctl = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// 碰撞檢查（0.33.0 P1）：動畫首次接觸預覽＋干涉複核，結果列在下方。
    /// 桌面在背景執行緒算（OCCT 布林不卡介面），WASM 同步算。
    pub(crate) fn anim_collision_ui(&mut self, ui: &mut Ui) {
        self.collision_poll_job();
        ui.separator();
        ui.label(RichText::new(self.tr("panel.anim.collision")).strong());
        // 面板精簡（0.34.0）：只留「碰到就停」＋「開始碰撞檢查」；
        // 接觸容差／忽略配對／碰撞形狀欄位隱藏，維持既有預設值。
        let mut stop_toggled: Option<bool> = None;
        let collision_stop_label = self.tr("panel.anim.collision_stop").to_owned();
        if ui
            .checkbox(&mut self.state.collision_stop, collision_stop_label)
            .changed()
        {
            stop_toggled = Some(self.state.collision_stop);
        }
        match stop_toggled {
            // 勾起「碰到就停」立刻跑檢查算停點：以前只勾選不按「開始碰撞
            // 檢查」的話段落裡沒有停點，播放照樣穿過去（0.33.9 修）。
            Some(true) if self.state.clip.is_some() => self.anim_collision_run(),
            Some(false) => {
                // 取消「碰到就停」：清掉段落裡存的停點，播放／匯出回到全長。
                self.anim_set_clip_stop(None);
            }
            _ => {}
        }
        let running = self.state.collision_job.is_some();
        if running {
            ui.horizontal(|ui| {
                if let Some(ctl) = &self.state.collision_ctl {
                    let done = ctl.done.load(std::sync::atomic::Ordering::Relaxed);
                    let total = ctl.total.load(std::sync::atomic::Ordering::Relaxed);
                    let frac = if total > 0 {
                        done as f32 / total as f32
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(120.0)
                            .text(format!("{done}/{total}")),
                    );
                }
                let cancel_label = self.tr("panel.anim.collision_cancel").to_owned();
                if ui.button(cancel_label).clicked()
                    && let Some(ctl) = &self.state.collision_ctl
                {
                    ctl.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            });
        }
        let label = if running {
            self.tr("panel.anim.collision_running")
        } else {
            self.tr("panel.anim.collision_run")
        };
        if ui.add_enabled(!running, egui::Button::new(label)).clicked() {
            self.anim_collision_run();
        }
        if let Some(lines) = &self.state.collision_lines {
            for line in lines {
                ui.label(RichText::new(line).size(11.5));
            }
        }
    }

    /// 目前段落＋檢查參數的簽名：段落內容或參數改了，舊檢查結果就不算數。
    fn anim_collision_signature(&self) -> Option<u64> {
        let clip = self.anim_clip()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        clip.id.hash(&mut h);
        format!("{:?}", clip.actions).hash(&mut h);
        format!("{:?}", clip.start_poses).hash(&mut h);
        self.state.collision_tol.to_bits().hash(&mut h);
        self.state.collision_ignore.hash(&mut h);
        (self.state.collision_shape as u8).hash(&mut h);
        Some(h.finish())
    }

    /// 「碰到就停」勾著、段落卻還沒有停點、且目前內容還沒檢查過時，
    /// 播放前先跑檢查（0.33.9）：回傳 true 表示已啟動檢查、這次先不播。
    // 播放前守門：設定碰到就停時先確認檢查結果還有效，
    // 簽章變了（場景改過）就要求重跑，不拿舊結果擋播放。
    pub(crate) fn anim_collision_gate_play(&mut self) -> bool {
        if !self.state.collision_stop {
            return false;
        }
        let Some(clip) = self.anim_clip() else {
            return false;
        };
        if clip.play.stop_at.is_some() {
            return false;
        }
        if self.state.collision_job.is_some() {
            // 檢查還在跑（桌面背景）：等結果出來再播，不然會先穿過去。
            return true;
        }
        if self.anim_collision_signature() == self.state.collision_checked {
            // 已檢查過且沒有接觸，照常播完全長。
            return false;
        }
        self.anim_collision_run();
        true
    }

    /// 跑一次碰撞檢查：桌面背景執行緒、WASM 同步。結果走 anim_collision_apply。
    // 檢查可能跑很久：桌面丟背景執行緒、WASM 同步算，
    // 結果回來先核對簽章，過期就丟棄不套用。
    fn anim_collision_run(&mut self) {
        if self.state.collision_job.is_some() {
            return;
        }
        let opts = automation::collision::CollisionOptions {
            clip: self.state.clip.clone(),
            t: Some(self.state.t),
            tolerance_mm: self.state.collision_tol,
            ignore: self
                .state
                .collision_ignore
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            stop_at_contact: self.state.collision_stop,
            shape_mode: self.state.collision_shape,
            control: Some(
                self.state
                    .collision_ctl
                    .insert(std::sync::Arc::new(
                        automation::collision::Control::default(),
                    ))
                    .clone(),
            ),
            ..Default::default()
        };
        let doc = self.doc().clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.state.collision_job = Some(rx);
            std::thread::spawn(move || {
                let mut api = automation::Api::new(automation::Paths::unrestricted());
                let r = automation::collision::check_doc(&doc, &mut api.kernel, &opts)
                    .map_err(|e| e.message);
                let _ = tx.send(r);
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut api = automation::Api::new(automation::Paths::unrestricted());
            match automation::collision::check_doc(&doc, &mut api.kernel, &opts) {
                Ok(report) => self.anim_collision_apply(report),
                Err(e) => self.queue_set_err(e.message),
            }
        }
    }

    /// 把碰撞停點寫進目前段落（播放與匯出 HTML／GLB／PNG 都繼承，0.33.5）。
    fn anim_set_clip_stop(&mut self, stop_at: Option<f64>) {
        let Some(mut clip) = self.anim_clip() else {
            return;
        };
        if clip.play.stop_at == stop_at {
            return;
        }
        clip.play.stop_at = stop_at;
        self.queue_exec(Command::UpsertAnimClip { clip });
    }

    fn anim_collision_apply(&mut self, report: automation::collision::CollisionReport) {
        // 記下這次檢查對應的段落內容：播放前用它判斷要不要重查（0.33.9）。
        if report.clip.is_some() && !report.cancelled {
            self.state.collision_checked = self.anim_collision_signature();
        }
        let sec = self.tr("panel.anim.seconds").to_owned();
        let mut lines = Vec::new();
        if report.contacts.is_empty() && report.clip.is_some() {
            lines.push(self.tr("panel.anim.collision_none").to_owned());
        }
        if report.cancelled {
            lines.push(self.tr("panel.anim.collision_cancelled").to_owned());
        }
        for c in &report.contacts {
            if c.initial_touch {
                lines.push(self.tr_args(
                    "panel.anim.collision_initial_touch",
                    &[("a", &c.a_name), ("b", &c.b_name)],
                ));
                continue;
            }
            lines.push(self.tr_args(
                "panel.anim.collision_contact",
                &[
                    ("a", &c.a_name),
                    ("b", &c.b_name),
                    ("t", &format!("{:.2} {sec}", c.time)),
                    ("deg", &format!("{:.1}", c.angle_deg)),
                ],
            ));
        }
        for p in &report.pairs {
            match p.status.as_str() {
                "interference" => lines.push(self.tr_args(
                    "panel.anim.collision_interference",
                    &[
                        ("a", &p.a_name),
                        ("b", &p.b_name),
                        (
                            "vol",
                            &format!("{:.1}", p.overlap_volume_mm3.unwrap_or(0.0)),
                        ),
                    ],
                )),
                "touching" => lines.push(self.tr_args(
                    "panel.anim.collision_touching",
                    &[("a", &p.a_name), ("b", &p.b_name)],
                )),
                "undetermined" => lines.push(self.tr_args(
                    "panel.anim.collision_undetermined",
                    &[("a", &p.a_name), ("b", &p.b_name)],
                )),
                _ => {}
            }
        }
        if lines.is_empty() {
            lines.push(self.tr("panel.anim.collision_clear").to_owned());
        }
        self.state.collision_first = report.first_contact.as_ref().map(|c| c.time);
        self.state.collision_marker = report.first_contact.as_ref().map(|c| {
            (
                c.time,
                c.point,
                format!("{} \u{2194} {}", c.a_name, c.b_name),
            )
        });
        self.state.collision_lines = Some(lines);
        // 碰到就停：停點存進段落（播放／匯出繼承），並跳到首次接觸時間停住。
        // 勾了但沒接觸：清掉舊停點。
        if self.state.collision_stop {
            let stop = self.state.collision_first;
            self.anim_set_clip_stop(stop);
            if let Some(t) = stop {
                self.state.physics_preview = None;
                self.state.t = t;
                self.state.set_clock(t);
                self.state.previewing = true;
                self.state.playing = false;
            }
        }
    }

    /// 接觸點 overlay：在畫面上標出首次接觸位置與兩件名稱（時間軸停在該時刻附近時）。
    pub(crate) fn anim_collision_overlay_ui(&self, ctx: &egui::Context, stage: egui::Rect) {
        let Some((t, point, label)) = &self.state.collision_marker else {
            return;
        };
        if !self.state.previewing || (self.state.t - t).abs() > 1e-3 {
            return;
        }
        let Some([x, y]) = self.core.camera.world_to_screen(
            glam::Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32),
            stage.width(),
            stage.height(),
        ) else {
            return;
        };
        let at = stage.min + egui::vec2(x, y);
        let bad = Color32::from_rgb(0xD9, 0x3A, 0x2B);
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("anim_collision_overlay"),
            ))
            .with_clip_rect(stage);
        painter.circle_stroke(at, 9.0, egui::Stroke::new(2.5, bad));
        painter.circle_filled(at, 3.0, bad);
        painter.text(
            at + egui::vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(12.0),
            bad,
        );
    }
}
