//! 播放預覽：每幀推進、播放列與段落播放設定。

use super::{AnimCtrlCtx, AnimCtrlExit, PoseCache};
use eframe::egui::{self, Color32, RichText, Ui};
use geom::anim::eval::Evaluator;
use geom::anim::timing::{clip_duration, clip_time};
use geom::anim::LoopMode;
use session::Command;
use std::rc::Rc;
use ui_kit::LIGHT_CAD;

impl<'a> AnimCtrlCtx<'a> {
    /// 每幀開頭：推進播放時間、更新預覽姿態。
    pub(crate) fn anim_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = self
            .state
            .last_time
            .map(|l| (now - l).clamp(0.0, 0.25))
            .unwrap_or(0.0);
        self.state.last_time = Some(now);
        // 物理預覽段落（in-memory）：優先於文件段落播放，播完停在終點。
        if let Some(clip) = self.state.physics_preview.clone() {
            let total = clip_duration(&clip);
            if self.state.playing {
                self.state.clock += dt;
                self.state.t = self.state.clock.min(total);
                if self.state.clock >= total {
                    self.state.playing = false;
                    self.state.t = total;
                }
                ctx.request_repaint();
            }
            if self.state.previewing && self.state.rec.is_none() {
                let key = (
                    self.core.doc_rev,
                    format!("{}#physics-preview", clip.id),
                    self.state.t.to_bits(),
                );
                if self.state.pose.as_ref().map(|p| &p.key) != Some(&key) {
                    let scene = self.doc().anim_scene();
                    let (poses, diags) = {
                        let ev = Evaluator::new(&scene, &clip);
                        (ev.eval(self.state.t), ev.diags)
                    };
                    self.state.pose = Some(PoseCache {
                        key,
                        scene: Rc::new(scene),
                        poses: Rc::new(poses),
                        diags,
                    });
                }
            }
            return;
        }
        // 段落被刪掉（復原、開新檔）：清掉選取
        if let Some(id) = &self.state.clip
            && self.doc().anim_clip(id).is_none()
        {
            self.state.clip = None;
            self.state.stop_preview();
            self.state.pose = None;
        }
        if self.state.clip.is_none()
            && let Some(first) = self.doc().anim_clips.first()
        {
            self.state.clip = Some(first.id.clone());
            self.state.t = 0.0;
            self.state.set_clock(0.0);
        }
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
        else {
            self.state.stop_preview();
            return;
        };
        let total = clip_duration(clip);
        let mode = clip.play.loop_mode;
        let clip_id = clip.id.clone();
        // 接續播放的下一段先算好：改 anim 狀態時不能還借著 clip
        // （0.38.1，預設開啟）：依段落清單順序找下一段非空段落直接
        // 接著播（跳過 0 秒空段落），例如物理烘焙段播完自動接下一段；
        // 沒有下一段才停在終點。
        let next_clip = if self.state.play_next_off {
            None
        } else {
            let clips = &self.doc().anim_clips;
            clips
                .iter()
                .position(|c| c.id == clip_id)
                .and_then(|i| {
                    clips[i + 1..]
                        .iter()
                        .find(|c| clip_duration(c) > 1e-9)
                        .map(|c| c.id.clone())
                })
        };
        if self.state.playing {
            self.state.clock += dt;
            self.state.t = clip_time(mode, total, self.state.clock);
            if mode == LoopMode::Once && self.state.clock >= total {
                let next = next_clip;
                match next {
                    Some(next_id) => {
                        let overflow = (self.state.clock - total).max(0.0);
                        self.state.clip = Some(next_id);
                        self.state.sel.clear();
                        self.state.clock = overflow;
                        self.state.t = overflow;
                        self.state.previewing = true;
                    }
                    None => {
                        self.state.playing = false;
                        self.state.t = total;
                    }
                }
            }
            ctx.request_repaint();
        }
        // 預覽姿態用原 clip_id 重取段落評估：推進播放時不能還借著 clip
        // （doc() 借整個 self），借用在抽完 total/mode/clip_id 後就結束。
        if self.state.previewing
            && self.state.rec.is_none()
            && let Some(clip) = self.doc().anim_clip(&clip_id)
        {
            let key = (self.core.doc_rev, clip_id, self.state.t.to_bits());
            if self.state.pose.as_ref().map(|p| &p.key) != Some(&key) {
                let scene = self.doc().anim_scene();
                let (poses, diags) = {
                    let ev = Evaluator::new(&scene, clip);
                    (ev.eval(self.state.t), ev.diags)
                };
                let pose = PoseCache {
                    key,
                    scene: Rc::new(scene),
                    poses: Rc::new(poses),
                    diags,
                };
                self.state.pose = Some(pose);
            }
        }
    }

    /// 播放控制（底部動畫工具列）：沒有段落時灰顯，不消失。
    pub(crate) fn anim_transport_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
            .cloned()
        else {
            for key in ["panel.anim.play", "panel.anim.pause"] {
                ui.add_enabled(false, egui::Button::new(self.tr(key)));
            }
            // 第一次試跑時還沒有段落，也要回得去。
            let trial = self.state.physics_preview.is_some();
            let home = egui::Button::new(self.tr("panel.anim.home"));
            if ui.add_enabled(trial, home).clicked() {
                self.state.home();
            }
            return;
        };
        let total = clip_duration(&clip);
        // 開始與暫停分開常駐顯示，不用同一個按鈕切換文字。
        if ui
            .add_enabled(
                !self.state.playing,
                egui::Button::new(self.tr("panel.anim.play")),
            )
            .clicked()
        {
            // 碰撞閘門在 anim UI context 裡，排出口給 adapter
            // 判定，通過才開始播放（停在終點時從頭播的規則在 adapter）。
            self.exits.push(AnimCtrlExit::PlayGate {
                total,
                loop_once: clip.play.loop_mode == LoopMode::Once,
            });
        }
        if ui
            .add_enabled(
                self.state.playing,
                egui::Button::new(self.tr("panel.anim.pause")),
            )
            .clicked()
        {
            self.state.playing = false;
        }
        if ui
            .button(self.tr("panel.anim.home"))
            .on_hover_text(self.tr("panel.anim.home_tip"))
            .clicked()
        {
            self.state.home();
        }
        let modes = [
            (LoopMode::Once, "panel.anim.loop_once"),
            (LoopMode::Loop, "panel.anim.loop_loop"),
            (LoopMode::PingPong, "panel.anim.loop_pingpong"),
        ];
        let cur = clip.play.loop_mode;
        let mut picked = cur;
        egui::ComboBox::from_id_salt("anim_loop_mode")
            .selected_text(
                self.tr(modes.iter().find(|m| m.0 == cur).map(|m| m.1).unwrap_or("")),
            )
            .show_ui(ui, |ui| {
                for (m, key) in modes {
                    ui.selectable_value(&mut picked, m, self.tr(key));
                }
            });
        if picked != cur {
            let mut c = clip.clone();
            c.play.loop_mode = picked;
            self.exec(Command::UpsertAnimClip { clip: c });
        }
    }

    pub(crate) fn anim_playback_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self
            .state
            .clip
            .as_ref()
            .and_then(|id| self.doc().anim_clip(id))
            .cloned()
        else {
            return;
        };
        let total = clip_duration(&clip);
        // 接續播放下一段（0.38.1）：預設開啟，入口常駐可見。
        let mut play_next = !self.state.play_next_off;
        if ui
            .checkbox(&mut play_next, self.tr("panel.anim.play_next"))
            .on_hover_text(self.tr("panel.anim.play_next_tip"))
            .changed()
        {
            self.state.play_next_off = !play_next;
        }
        let mut t = self.state.t;
        let resp = ui.add(
            egui::Slider::new(&mut t, 0.0..=total.max(1e-6))
                .text(self.tr("panel.anim.seconds"))
                .fixed_decimals(2),
        );
        // 不能用 resp.changed() 判斷使用者拖曳：fixed_decimals(2) 會把播放中的
        // t 四捨五入到小數第二位，egui 因此標成 changed，播放第一幀就被自己暫停（定格）。
        // 只認使用者實際操作：拖曳、點按，或聚焦後用鍵盤／輸入改值。
        let scrubbed = resp.dragged() || resp.clicked() || (resp.changed() && resp.has_focus());
        if scrubbed {
            self.state.physics_preview = None;
            self.state.t = t;
            self.state.set_clock(t);
            self.state.playing = false;
            self.state.previewing = true;
        }
        let status = if self.state.previewing {
            self.tr("panel.anim.state_preview")
        } else {
            self.tr("panel.anim.state_model")
        };
        ui.label(RichText::new(status).size(11.0).color(LIGHT_CAD.muted));
        if let Some(p) = self.state.active_pose()
            && !p.diags.is_empty()
        {
            let n = p.diags.len().to_string();
            ui.label(
                RichText::new(self.tr_args("panel.anim.diags", &[("count", &n)]))
                    .size(11.0)
                    .color(Color32::from_rgb(0xB4, 0x53, 0x09)),
            );
        }
        if ui
            .button(self.tr("panel.anim.apply_pose"))
            .on_hover_text(self.tr("panel.anim.apply_pose_tip"))
            .clicked()
        {
            let t = self.state.t;
            self.exec(Command::ApplyAnimPose {
                clip_id: clip.id.clone(),
                t,
            });
        }
    }
}
