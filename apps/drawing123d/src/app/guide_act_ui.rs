//! 解說裡人物的演出：到某一步時從頭走、伸手、拿東西，疊在這一步的動畫上。
//!
//! 位置和姿勢由 `geom::figure::Stage` 算；彎身體的網格在 `figure_show_ui.rs`。做影片時拍的也是這個畫面。

use super::state::App;
use crate::anim_ctrl::PoseCache;
use doc::act_frame;
use eframe::egui;
use geom::anim::AnimTarget;
use geom::anim::eval::Poses;
use geom::figure::{Bounds, Stage};
use geom::geom_key;
use geom::guide::GuideStep;
use glam::{DMat4, DVec3};
use std::cell::Cell;
use std::collections::HashMap;

/// 一幀最多算這麼久，和觀看時的計時一樣。
const MAX_DT: f64 = 0.1;

/// 演出中的一步。
pub(crate) struct ActShow {
    step: String,
    /// 這一步之前的步驟：觀看時是走過的路，編排時是清單上面的。
    before: Vec<String>,
    stage: Option<Stage>,
    /// 用哪一版文件算的；形狀還沒準備好時再記有幾個網格，多了就重算。
    built: Option<(u64, Option<usize>)>,
    t: f64,
    playing: bool,
    /// 動畫在等人物的手碰到。
    waiting: bool,
    /// 每個人物的骨頭位置（人物座標）。
    pub(super) placed: HashMap<String, Vec<DMat4>>,
    /// 手碰不到目標的人物。
    short: Vec<String>,
}

impl App {
    /// 準備演這一步；`playing` 為假時先停在開頭，等 [`App::act_play`]。
    pub(super) fn act_begin(&mut self, step: &GuideStep, before: Vec<String>, playing: bool) {
        self.figure_shown.act = Some(ActShow {
            step: step.id.clone(),
            before,
            stage: None,
            built: None,
            t: 0.0,
            playing,
            waiting: false,
            placed: HashMap::new(),
            short: Vec::new(),
        });
    }

    pub(super) fn act_play(&mut self) {
        if let Some(show) = &mut self.figure_shown.act {
            show.playing = true;
        }
    }

    /// 人物回到模型裡的樣子。
    pub(super) fn act_drop(&mut self) {
        self.figure_shown.act = None;
        self.anim.act_pose = None;
    }

    pub(super) fn act_showing(&self) -> bool {
        self.anim.act_pose.is_some()
    }

    /// 目前這一步裡，手碰不到目標的人物。
    pub(super) fn act_short(&self) -> Vec<String> {
        let show = self.figure_shown.act.as_ref();
        show.filter(|s| self.guide.current.as_ref() == Some(&s.step)).map(|s| s.short.clone()).unwrap_or_default()
    }

    /// 物件在模型裡的外框；沒有形狀的是 `None`，網格還沒算好時記在 `ready`。
    fn act_bounds(&self, target: &AnimTarget, ready: &Cell<bool>) -> Option<Bounds> {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for f in self.session.doc.anim_target_flats(std::slice::from_ref(target)) {
            let Some(mesh) = self.meshes.get(&geom_key(&f.geom)) else {
                ready.set(false);
                continue;
            };
            let b = &mesh.bbox;
            for i in 0..8 {
                let c = |k: usize| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] };
                let p = f.world.transform_point3(DVec3::new(c(0), c(1), c(2)));
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        (lo.x <= hi.x).then(|| (lo.to_array(), hi.to_array()))
    }

    /// 文件改過或形狀剛準備好時重算；時間不變，改握法時看得到結果。
    fn act_build(&self, show: &mut ActShow, step: &GuideStep) {
        let fresh = show.built.is_some_and(|(rev, meshes)| rev == self.doc_rev && meshes.is_none_or(|n| n == self.meshes.len()));
        if fresh {
            return;
        }
        let doc = &self.session.doc;
        let ready = Cell::new(true);
        let before: Vec<&GuideStep> = show.before.iter().filter_map(|id| doc.guide.step(id)).collect();
        show.stage = doc.act_stage(step, &before, &|t| self.act_bounds(t, &ready));
        show.short = show.stage.as_ref().map(|s| s.short().into_iter().map(str::to_owned).collect()).unwrap_or_default();
        show.built = Some((self.doc_rev, (!ready.get()).then_some(self.meshes.len())));
    }

    /// 每幀一次，在動畫與觀看之後、鏡頭之前。
    pub(super) fn act_tick(&mut self, ctx: &egui::Context) {
        let Some(mut show) = self.figure_shown.act.take() else { return };
        let free = self.guide.open && self.interact.play().is_none() && (self.anim.solo || !self.anim.previewing);
        let step = self.session.doc.guide.step(&show.step).cloned();
        let step = step.filter(|s| free && s.scene == self.session.doc.scenes().active());
        if let Some(step) = &step {
            self.act_build(&mut show, step);
        }
        let (Some(step), Some(stage)) = (step, &show.stage) else {
            self.act_drop();
            return self.figure_bend();
        };
        if show.playing {
            show.t += f64::from(ctx.input(|i| i.stable_dt)).clamp(0.0, MAX_DT);
            // 編排時演完就停；觀看時站著等
            show.playing = self.watching() || show.t < self.session.doc.step_look(&step).secs.max(stage.end());
            ctx.request_repaint();
        }
        if show.t < stage.cue() && self.anim.playing {
            self.anim.playing = false;
            self.anim.t = 0.0;
            self.anim.set_clock(0.0);
            show.waiting = true;
        } else if show.waiting && show.t >= stage.cue() {
            self.anim.playing = true;
            show.waiting = false;
        }
        let scene = self.interact_scene();
        let still = Poses::default();
        let base = self.anim.clip_pose().map_or(&still, |p| &*p.poses);
        let frame = act_frame(stage, show.t, &scene, base);
        let figures = self.session.doc.figures();
        let placed = |(id, pose): (String, Vec<geom::Transform>)| {
            let rig = figures.iter().find(|f| f.node.id == id)?.rig;
            Some((id, rig.placed(&pose)))
        };
        show.placed = frame.figures.into_iter().filter_map(placed).collect();
        self.anim.act_pose = Some(PoseCache::fixed(scene, frame.poses));
        self.figure_shown.act = Some(show);
        self.figure_bend();
    }
}

#[cfg(test)]
#[path = "guide_act_ui_tests.rs"]
mod tests;
