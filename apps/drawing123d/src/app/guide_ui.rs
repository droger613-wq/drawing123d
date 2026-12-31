//! 「解說」的 adapter：底部的步驟表格、到某一步時換場景、鏡頭、動畫，以及標示零件。
//!
//! 鏡頭的錄製與播放沿用鏡頭面板的那一套（`interact_record_ui.rs`），差別只在寫進哪裡。

use super::scenes_ui::scene_name;
use super::state::App;
use crate::anim_export_ui::ExportFocus;
use crate::interact::camera_panel::NARROW;
use crate::interact::camera_rig::Run;
use crate::interact::guide_caption::MarkLabel;
use crate::interact::guide_panel::{GuideCtx, GuideExit};
use eframe::egui::{self, vec2};
use geom::anim::timing::clip_duration;
use geom::guide::{Guide, GuideStep, Next};
use geom::interact::{CameraAt, CameraPath, CameraShot};
use geom::viewer_html::ViewerLang;
use session::Command;

impl App {
    pub(crate) fn guide_toggle(&mut self) {
        if self.guide.open {
            return self.guide_close();
        }
        // 兩個都是底部的大面板，只留一個
        self.blocks.stop();
        self.blocks.open = false;
        self.guide.open = true;
        self.guide.lang = ViewerLang::from_code(self.i18n.current_lang());
        if !self.shots.open {
            self.shots.flat = false;
        }
    }

    pub(super) fn guide_close(&mut self) {
        if !self.guide.open {
            return;
        }
        if self.guide_running() {
            self.shots.rig.run = None;
        }
        self.guide_keep_text();
        self.guide = Default::default();
        self.act_drop();
        if self.anim.solo {
            self.anim.home();
        }
    }

    /// 打到一半的說明寫進步驟。
    pub(super) fn guide_keep_text(&mut self) {
        let Some(typed) = self.guide.text.take() else { return };
        let mut guide = self.session.doc.guide.clone();
        typed.put(&mut guide);
        if guide != self.session.doc.guide {
            self.exec(Command::SetGuide { guide });
        }
    }

    /// 正在錄或播某一步的鏡頭移動。
    pub(super) fn guide_running(&self) -> bool {
        let id = match &self.shots.rig.run {
            Some(Run::Record { into: Some(id), .. } | Run::Play { id, .. }) => id,
            _ => return false,
        };
        self.guide.open && self.session.doc.guide.step(id).is_some()
    }

    /// 鏡頭面板或解說的某一步用這個 id 存的畫面。
    pub(super) fn shot_of(&self, id: &str) -> Option<&CameraShot> {
        let doc = &self.session.doc;
        let saved = doc.interact.camera.shot(id).filter(|_| self.shots.open);
        saved.or_else(|| doc.guide.step(id).filter(|_| self.guide.open)?.view.as_ref())
    }

    pub(super) fn guide_blocked(&self) -> Option<&'static str> {
        self.scene_blocked().or(self.interact.busy().then_some("err.interact.tool_busy"))
    }

    /// 每幀一次：步驟被刪掉時收起指著它的狀態，並更新要亮起來的零件。
    pub(super) fn guide_tick(&mut self) {
        self.guide.lit.clear();
        if !self.guide.open {
            return;
        }
        let guide = &self.session.doc.guide;
        let gone = |id: &String| guide.step(id).is_none();
        self.guide.current.take_if(|id| gone(id));
        self.guide.text.take_if(|t| gone(&t.step));
        self.guide.secs.take_if(|t| gone(&t.0));
        let Some(mark) = self.guide_mark() else { return };
        let scene = self.interact_scene();
        let mine = scene.nodes.keys().filter(|t| scene.is_ancestor_or_self(&mark, t));
        self.guide.lit.extend(mine.map(|t| t.leaf_id().to_owned()));
    }

    /// 目前這一步要標示的物件；它的場景不在畫面上時是 `None`。
    fn guide_mark(&self) -> Option<geom::anim::AnimTarget> {
        let step = self.session.doc.guide.step(self.guide.current.as_ref()?)?;
        let here = self.guide.open && step.scene == self.session.doc.scenes().active() && self.interact.play().is_none();
        step.mark.clone().filter(|_| here)
    }

    /// 標示的物件頂端在這麼大的畫面上的哪裡，以及它的名稱；看不到時是 `None`。
    pub(super) fn guide_tip(&mut self, size: egui::Vec2) -> Option<(egui::Vec2, String)> {
        let mark = self.guide_mark()?;
        let scene = self.interact_scene();
        if !scene.nodes.contains_key(&mark) {
            return None;
        }
        let (lo, hi) = self.interact_bounds(&scene, &mark);
        let top = ((lo + hi) * 0.5).with_z(hi.z);
        let at = top.is_finite().then(|| self.camera.world_to_screen(top, size.x, size.y)).flatten();
        let [x, y] = at?;
        Some((vec2(x, y), crate::interact::target_name(&scene, &mark)))
    }

    pub(super) fn guide_label(&mut self, ctx: &egui::Context, stage: egui::Rect) -> Option<MarkLabel> {
        let (tip, name) = self.guide_tip(stage.size())?;
        Some(MarkLabel::new(&ctx.layer_painter(egui::LayerId::background()), stage.min + tip, name))
    }

    pub(super) fn guide_label_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if let Some(label) = self.guide_label(ctx, stage) {
            label.paint(&ctx.layer_painter(egui::LayerId::background()).with_clip_rect(stage));
        }
    }

    // ---------- 面板 ----------

    /// 底部面板；要在停靠面板之前加入，才會跨整個寬度。
    pub(super) fn guide_panel_ui(&mut self, ui: &mut egui::Ui) {
        if !self.guide.open || self.watching() {
            return;
        }
        // 手機上留一半以上給 3D 畫面
        let share = if ui.available_width() < NARROW { 0.5 } else { 0.6 };
        let max = (ui.available_height() * share).max(180.0);
        let mut exits = Vec::new();
        let recording = match &self.shots.rig.run {
            Some(Run::Record { into: Some(id), .. }) => Some((id.clone(), self.shots.rig.secs)),
            _ => None,
        };
        let doc = &self.session.doc;
        let scenes = doc.scenes().list().iter().map(|s| (s.id.clone(), scene_name(&self.i18n, s).to_owned())).collect();
        let mut panel = GuideCtx {
            scenes,
            blocked: self.guide_blocked(),
            recording,
            posed: self.anim.solo && self.anim.previewing || self.act_showing(),
            short: self.act_short(),
            target: self.interact_target(),
            draft: doc.guide.clone(),
            state: &mut self.guide,
            doc,
            i18n: &self.i18n,
            exits: &mut exits,
        };
        egui::Panel::bottom("guide_panel")
            .resizable(true)
            .default_size((max * 0.65).max(180.0))
            .size_range(140.0..=max)
            .frame(egui::Frame::NONE.fill(ui_kit::LIGHT_CAD.panel_bg).inner_margin(egui::Margin::symmetric(8, 6)))
            .show(ui, |ui| panel.panel_ui(ui));
        let ctx = ui.ctx().clone();
        for exit in exits {
            self.guide_exit(&ctx, exit);
        }
    }

    pub(super) fn guide_exit(&mut self, ctx: &egui::Context, exit: GuideExit) {
        match exit {
            GuideExit::Set(guide) => self.exec(Command::SetGuide { guide }),
            GuideExit::Add => self.guide_add(),
            GuideExit::Show(id) => self.guide_show(ctx, &id),
            GuideExit::UseView(id) => {
                let view = self.shot_now(id.clone(), String::new());
                self.guide_change(&id, |s| s.view = Some(view));
                self.shots.viewing = Some(id.clone());
                self.guide.current = Some(id);
            }
            GuideExit::Record(id) => {
                let Some(step) = self.session.doc.guide.step(&id).cloned() else { return };
                self.guide.current = Some(id.clone());
                // 動畫跟著一起播，才對得上鏡頭
                self.guide_pose(&step);
                self.rig_record(ctx, Some(id));
            }
            GuideExit::StopRecord => self.rig_stop(ctx),
            GuideExit::Home => {
                self.act_drop();
                self.anim.home();
            }
            GuideExit::Spot(id, figure) => self.guide_spot(ctx, &id, &figure),
            GuideExit::Voice(act) => self.guide_voice(ctx, act),
            GuideExit::Watch => self.watch_start(),
            GuideExit::ExportFilm => self.film_open(),
            GuideExit::ExportHtml => self.open_anim_export_for(true, None, ExportFocus::Guide),
        }
    }

    fn guide_change(&mut self, id: &str, f: impl FnOnce(&mut GuideStep)) {
        let mut guide = self.session.doc.guide.clone();
        let Some(step) = guide.steps.iter_mut().find(|s| s.id == id) else { return };
        f(step);
        if guide != self.session.doc.guide {
            self.exec(Command::SetGuide { guide });
        }
    }

    /// 新的定點放在畫面中央的地面，讓這個人物走過去；打開出入口面板，可以直接拖到想要的位置。
    fn guide_spot(&mut self, ctx: &egui::Context, id: &str, figure: &str) {
        let Some(entry) = self.places_add_spot() else { return };
        if !self.places.open {
            self.places_toggle();
        }
        self.places.selected = Some(entry.clone());
        self.guide_change(id, |s| {
            if let Some(act) = s.acts.iter_mut().find(|a| a.figure == figure) {
                act.go = Some(entry);
            }
        });
        self.guide_show(ctx, id);
    }

    /// 在目前這一步後面加一步，用目前的場景與畫面。
    fn guide_add(&mut self) {
        let mut guide = self.session.doc.guide.clone();
        let steps = &mut guide.steps;
        let id = doc::new_id("step");
        let scene = self.session.doc.scenes().active().to_owned();
        let view = Some(self.shot_now(id.clone(), String::new()));
        let after = self.guide.current.as_ref().and_then(|now| steps.iter().position(|s| s.id == *now));
        let at = after.map_or(steps.len(), |i| i + 1);
        // 接在結束的那一步後面：改由新的這一步結束
        let last = at.checked_sub(1).map(|i| &mut steps[i].next).filter(|n| **n == Next::End);
        let next = last.map(std::mem::take).unwrap_or_default();
        steps.insert(at, GuideStep { id: id.clone(), scene, view, next, ..Default::default() });
        self.exec(Command::SetGuide { guide });
        self.shots.viewing = Some(id.clone());
        self.guide.current = Some(id);
    }

    /// 錄好的移動寫進步驟。
    pub(super) fn guide_recorded(&mut self, id: String, start: CameraAt, path: CameraPath) {
        let now = self.shot_now(id.clone(), String::new());
        let view = CameraShot { pos: start.pos, target: start.target, roll: start.roll, path: Some(path), ..now };
        self.guide_change(&id, |s| s.view = Some(view));
        self.shots.viewing = Some(id);
    }

    // ---------- 到某一步 ----------

    fn guide_show(&mut self, ctx: &egui::Context, id: &str) {
        let Some(step) = self.session.doc.guide.step(id).cloned() else { return };
        self.guide.current = Some(id.to_owned());
        if let Some(why) = self.guide_blocked() {
            return self.set_err(self.tr(why).to_owned());
        }
        let moved = self.session.doc.scenes().active() != step.scene;
        if moved {
            // 先結束鏡頭試看，視角才會還原成試看之前的
            self.shots.preview = None;
            self.shots_end();
            self.exec(Command::SwitchScene { id: step.scene.clone() });
            if self.session.doc.scenes().active() != step.scene {
                return;
            }
        }
        self.guide_pose(&step);
        let Some(view) = &step.view else { return };
        self.pending_fit = false;
        if view.path.is_some() {
            self.rig_play(ctx, id);
        } else {
            self.rig_look(ctx, view, moved);
        }
    }

    /// 播這一步的動畫；沒有動畫時停在同場景前面幾步播完的樣子。
    pub(super) fn guide_pose(&mut self, step: &GuideStep) {
        let doc = &self.session.doc;
        let steps = &doc.guide.steps;
        // 觀看時照走過的路，編排時照清單
        let before: Vec<&GuideStep> = match &self.guide.watch {
            Some(watch) => watch.trail.iter().filter_map(|id| doc.guide.step(id)).collect(),
            None => steps.iter().take_while(|s| s.id != step.id).collect(),
        };
        let shown = before.iter().map(|s| s.id.clone()).collect();
        let before = before.into_iter().rev().take_while(|s| s.scene == step.scene);
        let clip = |s: &GuideStep| Some(doc.anim_clip(s.clip.as_ref()?)?.clone());
        let own = clip(step);
        let playing = own.is_some();
        let clip = own.or_else(|| before.into_iter().find_map(clip));
        self.act_begin(step, shown, self.guide.watch.is_none());
        if self.anim.solo || clip.is_some() {
            self.anim.home();
        }
        let Some(clip) = clip else { return };
        let anim = &mut self.anim;
        anim.t = if playing { 0.0 } else { clip_duration(&clip) };
        anim.set_clock(anim.t);
        anim.sel.clear();
        anim.clip = Some(clip.id);
        (anim.playing, anim.previewing, anim.solo) = (playing, true, true);
    }
}

#[cfg(test)]
#[path = "guide_ui_tests.rs"]
mod tests;
