//! 試玩中換場景：淡出 → 文件換成那個場景的複本 → 物件從入口出現 → 重新開始 → 淡入。
//!
//! 使用者的文件收在 `Session` 裡（`session/visit.rs`），停止試玩就整份換回來。

use super::state::App;
use crate::blocks::Travel;
use eframe::egui::{self, Color32};
use geom::geom_key;
use logic_run::GoScene;
use serde_json::Value;

/// 形狀太久還沒準備好就先開始。
const MESH_WAIT: f64 = 10.0;

impl App {
    /// 積木要換場景：先淡出，這時遊戲停住。
    pub(super) fn travel_begin(&mut self, go: GoScene, now: f64) {
        self.blocks.travel = Some(Travel::Out { go, since: now });
    }

    /// 每幀一次，在推進積木之前。
    pub(super) fn travel_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(travel) = self.blocks.travel.take() else {
            // 停在別的場景裡卻沒有在玩了，就回到使用者的文件
            if self.session.visiting() && !self.interact.busy() && self.blocks.prep.is_none() {
                self.interact_stop();
            }
            return;
        };
        self.blocks.travel = match travel {
            Travel::Out { go, since } if now - since >= go.secs * 0.5 => {
                self.travel_visit(&go).then(|| Travel::Load { go, since: now })
            }
            Travel::Load { go, since } if self.travel_ready() || now - since > MESH_WAIT => {
                self.travel_arrive(&go);
                Some(Travel::Start { secs: go.secs })
            }
            Travel::Start { secs } if self.interact.play().is_some() => Some(Travel::In { since: now, secs }),
            // 物理沒準備好或程式不能執行，原因已經顯示
            Travel::Start { .. } if self.blocks.prep.is_none() => {
                self.interact_stop();
                None
            }
            Travel::In { since, secs } if now - since >= secs * 0.5 => None,
            stay => Some(stay),
        };
        if self.blocks.travel.is_some() {
            ctx.request_repaint();
        }
    }

    /// 畫面與文件換到那個場景；目的地已經不在時停下來說明。
    fn travel_visit(&mut self, go: &GoScene) -> bool {
        let Some((scene, _)) = self.session.home().destination(&go.entry) else {
            self.interact_stop();
            self.set_err(self.tr("err.blocks.no_scene").to_owned());
            return false;
        };
        self.interact_clear();
        self.shots_leave();
        if !self.session.visiting() {
            self.blocks.home_view = Some(self.camera.clone());
        }
        if let Err(e) = self.session.visit_scene(&scene) {
            self.interact_stop();
            self.set_err(e);
            return false;
        }
        self.scene_show(scene);
        true
    }

    /// 這個場景的形狀都算好了；算不出來的不等。
    pub(super) fn travel_ready(&self) -> bool {
        let flats = self.session.doc.flatten(false);
        let mut waiting = flats.iter().map(|f| geom_key(&f.geom)).filter(|k| !self.meshes.contains_key(k)).peekable();
        waiting.peek().is_none() || !self.worker.is_busy() && waiting.all(|k| self.requested_meshes.contains(&k))
    }

    /// 物件搬到入口，帶著變數開始試玩。
    fn travel_arrive(&mut self, go: &GoScene) {
        let entry = self.session.home().destination(&go.entry).and_then(|(_, entry)| entry);
        if let Some(entry) = entry
            && let Some(object) = &entry.object
        {
            let scene = self.interact_scene();
            let (lo, hi) = self.interact_bounds(&scene, object);
            let wide = |p: glam::Vec3| p.to_array().map(f64::from);
            self.session.visit_arrive(&entry, (wide(lo), wide(hi)));
            self.doc_rev = self.doc_rev.wrapping_add(1);
        }
        // 沒看過的場景要一次看到全部，不要在淡入時還在移動
        if std::mem::take(&mut self.pending_fit) {
            self.fit_all(0.0);
        }
        if let Some(a) = self.camera.anim.take() {
            (self.camera.pos, self.camera.target) = (a.to_pos, a.to_target);
        }
        let mut setup = self.session.doc.play_setup();
        setup["carried"] = Value::Object(go.vars.clone());
        self.play_prepare(setup);
    }

    /// 停止試玩：不在自己的文件裡就換回來，視角也回到出發前。
    pub(super) fn travel_home(&mut self) {
        self.blocks.travel = None;
        if !self.session.visiting() {
            return;
        }
        self.shots_leave();
        self.session.end_visit();
        let home = self.session.doc.scenes().active().to_owned();
        self.scene_show(home);
        if let Some(view) = self.blocks.home_view.take() {
            self.camera = view;
            self.pending_fit = false;
        }
    }

    /// 要用到使用者自己的文件之前（存檔、開檔、匯出、復原）：在別的場景裡試玩就先停止。
    pub(crate) fn travel_stop(&mut self) {
        if self.session.visiting() {
            self.blocks.prep = None;
            self.interact_stop();
        }
    }

    /// 換場景時蓋在 3D 畫面上的黑幕。
    pub(super) fn travel_curtain_ui(&self, ctx: &egui::Context, stage: egui::Rect) {
        let Some(travel) = &self.blocks.travel else { return };
        let dark = travel.dark(ctx.input(|i| i.time));
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("blocks_travel"));
        ctx.layer_painter(layer).rect_filled(stage, 0.0, Color32::from_black_alpha((dark * 255.0) as u8));
    }
}

#[cfg(test)]
#[path = "blocks_travel_tests.rs"]
mod tests;
