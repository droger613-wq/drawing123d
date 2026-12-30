//! 「試玩」的 adapter：每幀推進積木，把滑鼠與鍵盤變成事件，結果套到顯示。
//!
//! 拖動、姿態與結束沿用互動節點的預覽（`interact_ui.rs`），所以一樣只改顯示。

use super::interact_ui::Picked;
use super::state::App;
use crate::blocks::{Prep, Travel};
use crate::blocks::physics::{self, Frame, PlayPhysics};
use crate::blocks::play::Play;
use crate::interact::Preview;
use crate::speaker::Speaker;
use eframe::egui::{self, Align2, FontId, Key, RichText};
use geom::interact::{draggable_node, evaluate_shifted};
use logic_run::{Ask, Event, Fault, Input, Physics};
use play::names::chain;
use serde_json::Value;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;
use ui_kit::{LIGHT_CAD, disable_ime_while_focused, focus_field, normalize_ime_digits};

impl App {
    pub(super) fn play_start(&mut self) {
        self.interact_take_over();
        self.blocks.stop();
        if let Some(setup) = self.session.doc.logic_setup() {
            self.play_prepare(setup);
        }
    }

    /// 用到物理時先在背景準備，再開始。
    pub(super) fn play_prepare(&mut self, setup: Value) {
        if setup.get("physics").is_none() {
            return self.play_run(&setup, None);
        }
        let (tx, done) = std::sync::mpsc::channel();
        let (doc, asked) = (self.session.doc.clone(), setup["physics"].clone());
        let job = move || {
            let _ = tx.send(physics::start(&doc, &asked));
        };
        self.blocks.prep = Some(Prep { rev: self.doc_rev, setup, done });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(job);
        #[cfg(target_arch = "wasm32")]
        job();
    }

    /// 物理準備好就開始試玩；途中改了模型就算了。
    pub(super) fn play_prep_tick(&mut self, ctx: &egui::Context) {
        let Some(prep) = &self.blocks.prep else { return };
        if prep.rev != self.doc_rev || !self.blocks.open || self.interact_blocked().is_some() {
            self.blocks.prep = None;
            return;
        }
        let made = match prep.done.try_recv() {
            Ok(made) => made,
            Err(TryRecvError::Empty) => return ctx.request_repaint_after(Duration::from_millis(50)),
            Err(TryRecvError::Disconnected) => Err("stopped".into()),
        };
        let Some(prep) = self.blocks.prep.take() else { return };
        match made {
            Ok(physics) => self.play_run(&prep.setup, Some(physics)),
            Err(e) => self.set_err(self.tr_args("err.blocks.physics", &[("error", &e)])),
        }
    }

    fn play_run(&mut self, setup: &Value, physics: Option<PlayPhysics>) {
        self.interact_clear();
        self.interact_seize();
        // 重新試玩要從開場鏡頭再來
        self.shots_end();
        let clickable = self.session.doc.logic_clickable().into_iter().collect();
        match Play::new(setup, Rc::new(self.session.doc.anim_scene()), clickable) {
            Ok(mut play) => {
                play.physics = physics;
                play.speaker = self.play_speaker(setup);
                self.interact.preview = Some(Preview { play: Some(play), ..Default::default() });
                self.interact_refresh();
            }
            Err(e) => self.set_err(self.tr_args("err.blocks.run", &[("error", &e)])),
        }
    }

    /// 有聲音積木時打開聲音；打不開就說明原因，其他照常試玩。
    fn play_speaker(&mut self, setup: &Value) -> Option<Speaker> {
        setup.get("sound")?;
        match Speaker::new() {
            Ok(speaker) => Some(speaker),
            Err(e) => {
                self.set_err(self.tr_args("err.blocks.sound", &[("error", &e)]));
                None
            }
        }
    }

    /// 每幀推進一次；不在試玩時不做事。
    pub(super) fn play_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let stick = self.pad_stick(ctx);
        if self.blocks.travel.as_ref().is_some_and(Travel::away) {
            return;
        }
        let Some(preview) = &mut self.interact.preview else { return };
        let Some(play) = &mut preview.play else { return };
        let dt = play.advance(now);
        let mut input = Input { dt, stick, events: std::mem::take(&mut play.events), ..Default::default() };
        input.physics = play.physics.as_ref().map(PlayPhysics::sensed);
        if let Some(d) = &preview.drag {
            let id = &d.grab.node_id;
            input.held = Some(id.clone());
            input.values.extend(preview.values.get(id).map(|v| (id.clone(), *v)));
        }
        let out = match play.runner.step(input) {
            Ok(out) => out,
            Err(e) => {
                self.interact_stop();
                self.set_err(self.tr_args("err.blocks.run", &[("error", &e)]));
                return;
            }
        };
        preview.values = out.values.clone();
        preview.fixed = match &out.clip {
            Some(c) => self.session.doc.logic_clip_pose(&play.scene, &c.id, c.time, &c.released),
            None => Default::default(),
        };
        let fault = out.errors.first().cloned();
        let commands = out.physics.clone();
        let views = out.camera.clone();
        let objects = out.objects.clone();
        let scene = out.scene.clone();
        if let Some(speaker) = &mut play.speaker {
            speaker.run(&out.sounds);
        }
        play.update(out, now);
        self.play_spawns(&objects);
        self.shots_carry(dt);
        self.play_physics(dt, &commands);
        self.play_copies_moved();
        self.interact_refresh();
        self.play_zones();
        self.shots_orders(&views, dt);
        if let Some(f) = fault {
            self.play_fault(f);
        }
        if let Some(go) = scene {
            self.travel_begin(go, now);
        }
        ctx.request_repaint();
    }

    /// 推進物理；碰到的東西下一幀交給積木。
    fn play_physics(&mut self, dt: f64, commands: &[Physics]) {
        let shifts = self.shots_shifts();
        let setup = &self.session.doc.interact;
        let Some(preview) = &mut self.interact.preview else { return };
        let held = preview.drag.as_ref().and_then(|d| setup.node(&d.grab.node_id)).map(|n| &n.target);
        let Some(play) = &mut preview.play else { return };
        let Some(physics) = &mut play.physics else { return };
        let poses = evaluate_shifted(&play.scene, setup, &preview.values, &preview.fixed, &shifts);
        let frame = Frame { dt, scene: &play.scene, poses: &poses, held, hidden: &play.look.hidden };
        play.events.extend(physics.step(commands, &frame));
    }

    /// 出錯的那一串停下來，其他的繼續；選取那塊積木讓使用者找得到。
    fn play_fault(&mut self, f: Fault) {
        let model = self.blocks_model();
        let name = model.ws.find(&f.block).map(|b| format!("panel.blocks.name.{}", b.label()));
        let name = name.map(|key| self.tr(&key).to_owned()).unwrap_or_default();
        self.blocks.show(f.block);
        self.set_err(self.tr_args("err.blocks.step", &[("block", &name), ("error", &f.message)]));
    }

    /// 試玩時按鍵交給積木，不啟動工具；Ctrl／⌘ 組合鍵照常。
    pub(super) fn play_keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(play) = self.interact.play_mut() else { return false };
        let typing = ctx.egui_wants_keyboard_input() || self.anim_output.anim_export_dialog.is_some();
        if typing || ctx.input(|i| i.modifiers.command || i.modifiers.ctrl) {
            return false;
        }
        let keys = ctx.input(|i| i.events.iter().filter_map(pressed_key).collect::<Vec<_>>());
        play.events.extend(keys.into_iter().map(|key| Event::Key { key }));
        true
    }

    /// 試玩中點到的物件在積木裡的寫法，以及現在能不能拖。
    fn play_objects(&mut self, p: &Picked) -> (Vec<String>, bool) {
        let scene = self.interact_scene();
        if let Some(c) = self.interact.play().and_then(|play| play.copies.get(p.leaf.leaf_id())) {
            return (c.names.clone(), false);
        }
        let node = draggable_node(&scene, &self.session.doc.interact, &p.leaf);
        let objects = chain(&scene, &p.leaf, node.map(|n| &n.target));
        let movable = node.is_some() && self.interact.play().is_some_and(|play| play.draggable(&objects));
        (objects, movable)
    }

    pub(super) fn play_click(&mut self, p: &Picked) {
        let (objects, _) = self.play_objects(p);
        if let Some(play) = self.interact.play_mut() {
            play.events.push(Event::Click { objects });
        }
    }

    /// 開始拖動；積木關掉拖動時回 `false`。
    pub(super) fn play_drag_start(&mut self, p: &Picked) -> bool {
        let (objects, movable) = self.play_objects(p);
        if let Some(play) = self.interact.play_mut().filter(|_| movable) {
            play.events.push(Event::DragStart { objects: objects.clone() });
            play.dragging = Some(objects);
        }
        movable
    }

    pub(super) fn play_drag_end(&mut self) {
        if let Some(play) = self.interact.play_mut()
            && let Some(objects) = play.dragging.take()
        {
            play.events.push(Event::DragEnd { objects });
        }
    }

    /// 滑鼠移過時，能點或能拖的才亮起。
    pub(super) fn play_reacts(&mut self, p: &Picked) -> bool {
        let (objects, movable) = self.play_objects(p);
        movable || self.interact.play().is_some_and(|play| play.clickable(&objects))
    }

    /// 「顯示文字」的內容與積木問的問題，疊在 3D 畫面上方中央。
    pub(super) fn play_overlay_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        let ok = self.tr("panel.blocks.answer_ok").to_owned();
        let Some(play) = self.interact.play_mut() else { return };
        let text = play.out.text.clone();
        let ask = play.out.ask.clone();
        if text.is_empty() && ask.is_none() {
            return;
        }
        egui::Area::new(egui::Id::unique("blocks_play_text"))
            .fixed_pos(stage.center_top() + egui::vec2(0.0, 64.0))
            .pivot(Align2::CENTER_TOP)
            .interactable(ask.is_some())
            .show(ctx, |ui| {
                ui.set_max_width((stage.width() * 0.8).max(120.0));
                let frame = egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(16, 8));
                if !text.is_empty() {
                    frame.show(ui, |ui| {
                        ui.label(RichText::new(text).font(FontId::proportional(22.0)).color(LIGHT_CAD.text));
                    });
                }
                if let Some(ask) = ask {
                    frame.show(ui, |ui| ask_ui(ui, play, &ask, &ok));
                }
            });
    }
}

/// 一個問題與填答案的欄位；按 Enter 或「確定」送出。
fn ask_ui(ui: &mut egui::Ui, play: &mut Play, ask: &Ask, ok: &str) {
    let fresh = play.answer.as_ref().is_none_or(|(id, _)| *id != ask.id);
    if fresh {
        play.answer = Some((ask.id, String::new()));
    }
    let Some((_, typed)) = &mut play.answer else { return };
    ui.label(RichText::new(&ask.text).font(FontId::proportional(16.0)).color(LIGHT_CAD.text));
    let sent = ui.horizontal(|ui| {
        let field = egui::TextEdit::singleline(typed).id(egui::Id::unique("blocks_answer")).desired_width(180.0);
        let resp = ui.add(field);
        if ask.number {
            disable_ime_while_focused(ui, &resp);
        }
        if fresh {
            focus_field(ui.ctx(), &resp, 0, false);
        }
        let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.button(ok).clicked() || entered
    });
    if sent.inner {
        let value = if ask.number { normalize_ime_digits(typed) } else { typed.clone() };
        play.events.push(Event::Answer { id: ask.id, value });
    }
}

/// 按下的鍵在積木裡的名稱；按住不放只算一次。
fn pressed_key(e: &egui::Event) -> Option<String> {
    let egui::Event::Key { key, pressed: true, repeat: false, .. } = e else { return None };
    let arrow = matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight);
    let name = key.name();
    let single = name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric();
    if arrow {
        return Some(format!("{key:?}"));
    }
    (single || matches!(key, Key::Space | Key::Enter)).then(|| name.to_owned())
}
