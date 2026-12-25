//! 「試玩」的 adapter：每幀推進積木，把滑鼠與鍵盤變成事件，結果套到顯示。
//!
//! 拖動、姿態與結束沿用互動節點的預覽（`interact_ui.rs`），所以一樣只改顯示。

use super::interact_ui::Picked;
use super::state::App;
use crate::blocks::play::{Play, chain};
use crate::interact::Preview;
use eframe::egui::{self, Align2, FontId, Key, RichText};
use geom::interact::draggable_node;
use logic_run::{Event, Fault, Input};
use std::rc::Rc;
use ui_kit::LIGHT_CAD;

impl App {
    pub(super) fn play_start(&mut self) {
        let model = self.blocks_model();
        let Some(setup) = self.session.doc.logic_setup() else { return };
        self.interact_take_over();
        self.blocks.stop();
        let clicks = model.ws.stacks.iter().filter_map(|s| s.first()).filter(|b| b.kind == "d123_on_click");
        let clickable = clicks.filter(|b| !b.disabled()).map(|b| b.text("OBJ").to_owned()).collect();
        match Play::new(&setup, Rc::new(self.session.doc.anim_scene()), clickable) {
            Ok(play) => {
                self.interact.preview = Some(Preview { play: Some(play), ..Default::default() });
                self.interact_refresh();
            }
            Err(e) => self.set_err(self.tr_args("err.blocks.run", &[("error", &e)])),
        }
    }

    /// 每幀推進一次；不在試玩時不做事。
    pub(super) fn play_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(preview) = &mut self.interact.preview else { return };
        let Some(play) = &mut preview.play else { return };
        let mut input = Input { dt: play.advance(now), events: std::mem::take(&mut play.events), ..Default::default() };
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
        play.update(out, now);
        self.interact_refresh();
        if let Some(f) = fault {
            self.play_fault(f);
        }
        ctx.request_repaint();
    }

    /// 出錯的那一串停下來，其他的繼續；選取那塊積木讓使用者找得到。
    fn play_fault(&mut self, f: Fault) {
        let model = self.blocks_model();
        let name = model.ws.find(&f.block).map(|b| format!("panel.blocks.name.{}", b.kind.to_lowercase()));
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

    /// 「顯示文字」的內容，疊在 3D 畫面上方中央。
    pub(super) fn play_overlay_ui(&self, ctx: &egui::Context, stage: egui::Rect) {
        let Some(text) = self.interact.play().map(|p| p.out.text.as_str()).filter(|t| !t.is_empty()) else { return };
        egui::Area::new(egui::Id::unique("blocks_play_text"))
            .fixed_pos(stage.center_top() + egui::vec2(0.0, 64.0))
            .pivot(Align2::CENTER_TOP)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
                    ui.set_max_width((stage.width() * 0.8).max(120.0));
                    ui.label(RichText::new(text).font(FontId::proportional(22.0)).color(LIGHT_CAD.text));
                });
            });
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
