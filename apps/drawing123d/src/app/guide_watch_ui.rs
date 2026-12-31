//! 觀看解說的 adapter：只留 3D 畫面，照步驟換場景、移鏡頭、播動畫，匯出的 HTML 也是同樣的播法。
//!
//! 鏡頭錄好的移動、動畫與標示沿用編排時的那一套（`guide_ui.rs`、`interact_record_ui.rs`）。

use super::interact_ui::Cursor;
use super::state::App;
use crate::interact::guide_caption::Caption;
use crate::interact::guide_watch::{Beat, Phase, Watch, WatchExit};
use eframe::egui::{self, Color32, Key};
use geom::guide::{GuideStep, LEAD, Leave};
use geom::interact::{CameraMove, shown_fov};
use geom::viewer_html::ViewerLang;
use session::Command;
use viewport::subpick::pick_scene_solid;
use viewport_egui::ViewportEvent;

/// 一幀最多算這麼久，視窗被蓋住再回來才不會跳過好幾步。
const MAX_DT: f64 = 0.1;

impl App {
    pub(crate) fn watching(&self) -> bool {
        self.guide.watch.is_some()
    }

    /// 從第一步開始觀看。
    pub(super) fn watch_start(&mut self) {
        self.watch_from(0);
    }

    /// 從第 `index` 步開始；不能看時留下原因。
    pub(super) fn watch_from(&mut self, index: usize) {
        self.shots.rig.run = None;
        if let Some(why) = self.guide_blocked() {
            return self.set_err(self.tr(why).to_owned());
        }
        self.guide_keep_text();
        let Some(first) = self.session.doc.guide.steps.get(index).cloned() else { return };
        self.interact_take_over();
        self.interact.open = false;
        self.places.open = false;
        self.figures.open = false;
        self.shots_close();
        self.session.selection.clear();
        let was = self.guide.watch.take();
        let mut watch = Watch::new(first.id.clone(), was.as_ref().map_or(self.guide.lang, |w| w.lang));
        if let Some(was) = was {
            (watch.auto, watch.muted, watch.turn) = (was.auto, was.muted, was.turn);
        }
        self.guide.watch = Some(watch);
        if first.scene == self.session.doc.scenes().active() {
            self.watch_enter(&first, 0.0);
        }
    }

    /// 結束觀看，停在剛才看到的步驟。
    pub(super) fn watch_end(&mut self) {
        self.guide.watch = None;
        self.shots.rig.run = None;
        let seen = self.guide.current.as_ref().and_then(|id| self.session.doc.guide.step(id));
        self.shots.viewing = seen.filter(|s| s.view.is_some()).map(|s| s.id.clone());
    }

    /// 目前這一步與它是第幾個。
    pub(super) fn watch_step(&self) -> Option<(usize, &GuideStep)> {
        let at = &self.guide.watch.as_ref()?.at;
        self.session.doc.guide.steps.iter().enumerate().find(|(_, s)| s.id == *at)
    }

    /// 這一步怎麼往下走。
    pub(super) fn watch_leave(&self) -> Option<Leave<'_>> {
        let (index, step) = self.watch_step()?;
        if self.guide.film.is_some() {
            // 影片沒有人可以按，照順序播完
            return Some(if self.film_after(index).is_some() { Leave::Auto } else { Leave::End });
        }
        let marked = step.mark.is_some() && !self.session.doc.step_look(step).mark_lost;
        Some(self.session.doc.guide.leave(index, marked))
    }

    /// 清單的下一步；要選或已經結束時不動。
    fn watch_next(&mut self) {
        if matches!(self.watch_leave(), None | Some(Leave::Choices(_) | Leave::End)) {
            return;
        }
        let Some((index, _)) = self.watch_step() else { return };
        let after = if self.guide.film.is_some() { self.film_after(index) } else { self.session.doc.guide.steps.get(index + 1) };
        if let Some(to) = after.map(|s| s.id.clone()) {
            self.watch_go(to);
        }
    }

    fn watch_go(&mut self, to: String) {
        let Some(watch) = &mut self.guide.watch else { return };
        let from = std::mem::replace(&mut watch.at, to);
        watch.trail.push(from);
        self.watch_moved();
    }

    fn watch_back(&mut self) {
        let Some(watch) = &mut self.guide.watch else { return };
        let Some(to) = watch.trail.pop() else { return };
        watch.at = to;
        self.watch_moved();
    }

    /// 換了一步：同一個場景就把鏡頭移過去，不同場景先淡出。
    fn watch_moved(&mut self) {
        let step = self.watch_step().map(|(_, s)| s.clone());
        let (Some(step), Some(watch)) = (step, &mut self.guide.watch) else { return };
        watch.phase = Phase::Out;
        if step.scene == self.session.doc.scenes().active() {
            self.watch_enter(&step, if step.view.is_some() { LEAD } else { 0.0 });
        }
    }

    /// 開始一步：鏡頭移過去，動畫先停在開頭等它。
    fn watch_enter(&mut self, step: &GuideStep, lead: f64) {
        self.shots.rig.run = None;
        self.guide.current = Some(step.id.clone());
        self.guide_pose(step);
        self.anim.playing = false;
        let from = self.shots_pose();
        let glide = step.view.as_ref().filter(|_| lead > 0.0).map(|v| CameraMove { from, to: v.pose(), orbit: true, secs: lead, elapsed: 0.0 });
        if glide.is_some() {
            self.camera.anim = None;
            self.shots.viewing = None;
            self.shots.rig.about = None;
        }
        if let Some(watch) = &mut self.guide.watch {
            watch.enter(lead, glide);
        }
    }

    /// 鏡頭到了：播動畫，錄好的移動也從頭播。
    fn watch_begin(&mut self, ctx: &egui::Context, step: &GuideStep) {
        self.anim.playing = step.clip.as_ref().is_some_and(|id| self.session.doc.anim_clip(id).is_some());
        self.act_play();
        let fit = std::mem::take(&mut self.pending_fit);
        match &step.view {
            _ if self.guide.watch.as_ref().is_some_and(|w| w.free) => {}
            Some(view) if view.path.is_some() => self.rig_play(ctx, &step.id),
            Some(view) => self.rig_look(ctx, view, true),
            // 沒看過的場景又沒有鏡頭：一次看到全部
            None if fit => self.fit_all(0.0),
            None => {}
        }
    }

    /// 每幀一次，在鏡頭之前。
    pub(super) fn watch_tick(&mut self, ctx: &egui::Context) {
        if !self.watching() {
            return;
        }
        let Some(step) = self.watch_step().map(|(_, s)| s.clone()) else {
            // 步驟不見了（開了別的檔案）
            self.guide.watch = None;
            return;
        };
        let stay = self.session.doc.step_look(&step).secs;
        let dt = f64::from(ctx.input(|i| i.stable_dt)).clamp(0.0, MAX_DT);
        let loading = self.guide.watch.as_ref().is_some_and(|w| w.phase == Phase::Load);
        let ready = loading && self.travel_ready();
        let Some(leave) = self.watch_leave().map(|l| l.kind()) else { return };
        let Some(watch) = &mut self.guide.watch else { return };
        match watch.tick(dt, stay, &leave, ready) {
            Beat::Rest => {}
            Beat::Swap => {
                self.exec(Command::SwitchScene { id: step.scene.clone() });
                if self.session.doc.scenes().active() != step.scene {
                    // 場景已經刪掉，原因已經顯示
                    self.watch_end();
                }
            }
            Beat::Enter => self.watch_enter(&step, 0.0),
            Beat::Begin => self.watch_begin(ctx, &step),
            Beat::Next => self.watch_next(),
        }
        self.watch_glide(dt);
        if self.guide.watch.as_ref().is_some_and(|w| !w.still()) {
            ctx.request_repaint();
        }
    }

    /// 鏡頭往這一步的起點移一小段。
    fn watch_glide(&mut self, dt: f64) {
        let Some(glide) = self.guide.watch.as_mut().and_then(|w| w.glide.as_mut()) else { return };
        glide.elapsed += dt;
        let (now, done) = (glide.now(), glide.done());
        let single = |p| glam::DVec3::from_array(p).as_vec3();
        (self.camera.pos, self.camera.target) = (single(now.pos), single(now.target));
        self.camera.roll = now.roll as f32;
        self.camera.fov_deg = shown_fov(now.fov, f64::from(self.last_vp_aspect)) as f32;
        self.shots.flat = now.flat;
        if done && let Some(watch) = &mut self.guide.watch {
            watch.glide = None;
        }
    }

    /// 按在 3D 畫面上：這一步的鏡頭交給看的人。
    fn watch_let_go(&mut self, ctx: &egui::Context) {
        let pressed = ctx.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
        let Some(at) = pressed else { return };
        if ctx.layer_id_at(at).is_some_and(|l| l.order > egui::Order::Background) {
            return;
        }
        if let Some(watch) = &mut self.guide.watch {
            (watch.glide, watch.free) = (None, true);
        }
        self.shots.rig.run = None;
    }

    /// 在 3D 畫面上點一下：這一步要點零件時，點到零件或它的名稱就換下一步。
    pub(super) fn watch_events(&mut self, ctx: &egui::Context, stage: egui::Rect, events: &[ViewportEvent]) {
        let showing = self.guide.watch.as_ref().is_some_and(|w| w.phase == Phase::Show);
        if !showing || self.watch_leave() != Some(Leave::Mark) {
            return;
        }
        for event in events {
            let ViewportEvent::Clicked { local_x: x, local_y: y, width: w, height: h, .. } = *event else { continue };
            let label = self.guide_label(ctx, stage).is_some_and(|l| l.rect.contains(stage.min + egui::vec2(x, y)));
            if label || self.watch_hits_mark(Cursor { x, y, w, h }) {
                return self.watch_next();
            }
        }
    }

    /// 被別的東西擋住也算，小零件才點得到。
    fn watch_hits_mark(&self, c: Cursor) -> bool {
        let (orig, dir) = self.camera.ray_from_screen(c.x, c.y, c.w, c.h);
        let mut solids = self.collect_solid_pick_targets();
        solids.retain(|s| self.guide.lit.contains(s.solid_id));
        pick_scene_solid(orig, dir, &solids).is_some()
    }

    /// 說明、按鈕與換場景的黑幕。
    pub(super) fn watch_ui(&mut self, ctx: &egui::Context, stage: egui::Rect) {
        if self.guide.film.is_some() {
            return; // 說明燒在影片裡，這裡只看得到進度
        }
        self.watch_let_go(ctx);
        let (Some(watch), Some((index, step))) = (&self.guide.watch, self.watch_step()) else { return };
        if watch.dark > 0.0 {
            let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("guide_watch_dark"));
            ctx.layer_painter(layer).rect_filled(stage, 0.0, Color32::from_black_alpha((watch.dark * 255.0) as u8));
        }
        let Some(leave) = self.watch_leave() else { return };
        let guide = &self.session.doc.guide;
        let exit = Caption {
            i18n: &self.i18n,
            lang: watch.lang,
            swap: guide.bilingual(),
            text: step.say(watch.lang),
            leave,
            back: !watch.trail.is_empty(),
            index,
            total: guide.steps.len(),
            auto: watch.auto,
            sound: guide.audible().then_some(!watch.muted),
        }
        .ui(ctx, stage);
        if let Some(exit) = exit {
            self.watch_exit(exit);
        }
    }

    pub(super) fn watch_exit(&mut self, exit: WatchExit) {
        match exit {
            WatchExit::Back => self.watch_back(),
            WatchExit::Next => self.watch_next(),
            WatchExit::Choose(Some(to)) => self.watch_go(to),
            WatchExit::Choose(None) => self.watch_end(),
            WatchExit::Swap => {
                if let Some(watch) = &mut self.guide.watch {
                    watch.lang = if watch.lang == ViewerLang::En { ViewerLang::ZhTw } else { ViewerLang::En };
                }
            }
            WatchExit::Mute(muted) => {
                if let Some(watch) = &mut self.guide.watch {
                    watch.muted = muted;
                }
            }
            WatchExit::Again => self.watch_start(),
            WatchExit::End => self.watch_end(),
            WatchExit::Auto(on) => {
                let Some((_, step)) = self.watch_step() else { return };
                let (stay, last) = (self.session.doc.step_look(step).secs, self.watch_leave() == Some(Leave::End));
                let Some(watch) = &mut self.guide.watch else { return };
                watch.auto = on;
                // 看完了再按自動播放，就從頭開始
                if on && last && watch.over(stay) {
                    self.watch_start();
                }
            }
        }
    }

    /// 觀看時的按鍵；其他快速鍵都不作用。
    pub(super) fn watch_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.guide.film.is_some() || self.guide.film_dialog.is_some() {
            return true; // 對話框自己收按鍵
        }
        let Some(watch) = &self.guide.watch else { return false };
        let auto = WatchExit::Auto(!watch.auto);
        let keys = [(Key::ArrowRight, WatchExit::Next), (Key::ArrowLeft, WatchExit::Back), (Key::Space, auto), (Key::Escape, WatchExit::End)];
        let hit = ctx.input(|i| keys.into_iter().find(|(key, _)| i.key_pressed(*key)));
        if let Some((_, exit)) = hit {
            self.watch_exit(exit);
        }
        true
    }
}

#[cfg(test)]
#[path = "guide_watch_ui_tests.rs"]
mod tests;
