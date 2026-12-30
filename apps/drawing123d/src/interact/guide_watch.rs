//! 觀看解說：播到哪一步、什麼時候開始播動畫、該不該換下一步，以及畫面上的說明與按鈕。
//!
//! 計時的規則和 `tools/glb-viewer/src/guide_run.js` 相同，匯出後看到的才會一樣。

use eframe::egui::{self, Align, Align2, Area, Button, Color32, Frame, Id, Layout, Margin, Order, RichText, Sense, Stroke, Ui, vec2};
use geom::interact::CameraMove;
use i18n::I18n;
use ui_kit::LIGHT_CAD;

/// 換場景時淡出、淡入各幾秒。
const FADE: f64 = 0.2;
/// 形狀太久還沒準備好就先開始。
const LOAD_MAX: f64 = 10.0;
/// 步驟再多就只寫數字，不畫點。
const DOTS: usize = 12;
/// 說明最寬多少。
const WIDTH: f32 = 720.0;
const PANEL: Color32 = Color32::from_rgba_premultiplied(14, 30, 50, 238);
const INK: Color32 = Color32::from_rgb(15, 32, 54);
const DOT: Color32 = Color32::from_rgb(251, 191, 36);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    Show,
    /// 淡出中，全黑了才換場景。
    Out,
    /// 換好場景，等形狀算好。
    Load,
}

/// 這一幀該做什麼。
#[derive(Debug, PartialEq)]
pub(crate) enum Beat {
    Rest,
    /// 換到這一步的場景。
    Swap,
    /// 場景準備好了，開始這一步。
    Enter,
    /// 鏡頭到了，開始播動畫與錄好的移動。
    Begin,
    /// 停夠了，換下一步。
    Next,
}

/// 觀看中的狀態。
pub(crate) struct Watch {
    /// 要看的步驟 id；換場景的途中，畫面還停在上一步。
    pub(crate) at: String,
    pub(crate) auto: bool,
    pub(crate) phase: Phase,
    /// 鏡頭移到這一步的起點。
    pub(crate) glide: Option<CameraMove>,
    /// 看的人自己轉了畫面，這一步的鏡頭不再自己動。
    pub(crate) free: bool,
    /// 黑幕多濃，0 到 1。
    pub(crate) dark: f64,
    lead: f64,
    secs: f64,
    begun: bool,
}

impl Watch {
    pub(crate) fn new(at: String) -> Self {
        Self { at, auto: false, phase: Phase::Out, glide: None, free: false, dark: 0.0, lead: 0.0, secs: 0.0, begun: false }
    }

    /// 開始這一步；`lead` 是鏡頭移過來要幾秒，移到了才計時。
    pub(crate) fn enter(&mut self, lead: f64, glide: Option<CameraMove>) {
        (self.phase, self.lead, self.glide) = (Phase::Show, lead, glide);
        (self.secs, self.begun, self.free) = (0.0, false, false);
    }

    /// 走一段時間。`stay` 是這一步停幾秒，`ready` 是新場景的形狀算好了。
    pub(crate) fn tick(&mut self, dt: f64, stay: f64, last: bool, ready: bool) -> Beat {
        match self.phase {
            Phase::Out => {
                self.dark = (self.dark + dt / FADE).min(1.0);
                if self.dark < 1.0 {
                    return Beat::Rest;
                }
                (self.phase, self.secs) = (Phase::Load, 0.0);
                Beat::Swap
            }
            Phase::Load => {
                self.secs += dt;
                if ready || self.secs > LOAD_MAX { Beat::Enter } else { Beat::Rest }
            }
            Phase::Show => {
                self.dark = (self.dark - dt / FADE).max(0.0);
                self.secs += dt;
                if !self.begun && self.secs >= self.lead {
                    self.begun = true;
                    return Beat::Begin;
                }
                if !self.auto || !self.over(stay) {
                    return Beat::Rest;
                }
                self.auto = !last;
                if last { Beat::Rest } else { Beat::Next }
            }
        }
    }

    /// 這一步停夠久了。
    pub(crate) fn over(&self, stay: f64) -> bool {
        self.phase == Phase::Show && self.secs >= self.lead + stay
    }

    /// 不用一直重畫了。
    pub(crate) fn still(&self) -> bool {
        self.phase == Phase::Show && self.begun && !self.auto && self.dark == 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WatchExit {
    Back,
    Next,
    /// 從第一步開始。
    Again,
    Auto(bool),
    End,
}

/// 畫面上的說明與按鈕。
pub(crate) struct Caption<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) text: &'a str,
    pub(crate) index: usize,
    pub(crate) total: usize,
    pub(crate) auto: bool,
}

impl Caption<'_> {
    pub(crate) fn ui(&self, ctx: &egui::Context, stage: egui::Rect) -> Option<WatchExit> {
        let mut out = None;
        Area::new(Id::unique("guide_watch_top"))
            .order(Order::Foreground)
            .fixed_pos(stage.right_top() + vec2(-12.0, 12.0))
            .pivot(Align2::RIGHT_TOP)
            .show(ctx, |ui| ui.horizontal(|ui| self.top_ui(ui, &mut out)));
        let width = (stage.width() - 24.0).min(WIDTH);
        Area::new(Id::unique("guide_watch_caption"))
            .order(Order::Foreground)
            .fixed_pos(stage.center_bottom() - vec2(0.0, 16.0))
            .pivot(Align2::CENTER_BOTTOM)
            .show(ctx, |ui| {
                let margin = Margin::symmetric(18, 14);
                Frame::NONE.fill(PANEL).corner_radius(14).inner_margin(margin).show(ui, |ui| {
                    ui.set_width(width - margin.sum().x);
                    if !self.text.is_empty() {
                        ui.add(egui::Label::new(RichText::new(self.text).color(Color32::WHITE).size(17.0)).wrap());
                        ui.add_space(8.0);
                    }
                    ui.horizontal(|ui| self.row_ui(ui, &mut out));
                });
            });
        out
    }

    fn top_ui(&self, ui: &mut Ui, out: &mut Option<WatchExit>) {
        let mut button = |key: &str, on: bool| {
            let fill = if on { LIGHT_CAD.accent_bg } else { LIGHT_CAD.panel_bg };
            ui.add(Button::new(self.i18n.t(key)).fill(fill).min_size(vec2(72.0, 40.0))).clicked()
        };
        if button("panel.guide.auto_play", self.auto) {
            *out = Some(WatchExit::Auto(!self.auto));
        }
        if button("panel.guide.end", false) {
            *out = Some(WatchExit::End);
        }
    }

    fn row_ui(&self, ui: &mut Ui, out: &mut Option<WatchExit>) {
        self.count_ui(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let last = self.index + 1 == self.total;
            let (key, exit) = if last { ("again", WatchExit::Again) } else { ("next", WatchExit::Next) };
            let big = |key: &str, color: Color32| {
                let text = RichText::new(self.i18n.t(&format!("panel.guide.{key}"))).color(color).size(16.0);
                Button::new(text).corner_radius(9).min_size(vec2(84.0, 44.0))
            };
            if ui.add(big(key, INK).fill(Color32::WHITE)).clicked() {
                *out = Some(exit);
            }
            let edge = Stroke::new(1.0, Color32::from_white_alpha(110));
            let back = big("back", Color32::WHITE).fill(Color32::TRANSPARENT).stroke(edge);
            if self.index > 0 && ui.add(back).clicked() {
                *out = Some(WatchExit::Back);
            }
        });
    }

    fn count_ui(&self, ui: &mut Ui) {
        if self.total > DOTS {
            ui.label(RichText::new(format!("{} / {}", self.index + 1, self.total)).color(Color32::WHITE).size(16.0));
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(self.total as f32 * 14.0, 44.0), Sense::hover());
        for i in 0..self.total {
            let color = if i == self.index { DOT } else { Color32::from_white_alpha(77) };
            ui.painter().circle_filled(rect.left_center() + vec2(5.0 + i as f32 * 14.0, 0.0), 4.5, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_arrives_before_the_step_is_timed() {
        let mut w = Watch::new("a".into());
        w.enter(1.0, None);
        assert_eq!(w.tick(0.5, 3.0, false, false), Beat::Rest);
        assert_eq!(w.tick(0.5, 3.0, false, false), Beat::Begin);
        assert_eq!(w.tick(99.0, 3.0, false, false), Beat::Rest, "沒有自動播放就等人按");
        assert!(w.still());
        w.auto = true;
        w.enter(1.0, None);
        assert_eq!(w.tick(1.0, 3.0, false, false), Beat::Begin);
        assert_eq!(w.tick(2.9, 3.0, false, false), Beat::Rest);
        assert_eq!(w.tick(0.2, 3.0, false, false), Beat::Next);
        w.enter(0.0, None);
        assert_eq!(w.tick(0.1, 2.0, true, false), Beat::Begin);
        assert_eq!(w.tick(2.0, 2.0, true, false), Beat::Rest);
        assert!(!w.auto && w.over(2.0), "最後一步停下來");
    }

    #[test]
    fn a_new_scene_waits_in_the_dark_for_its_shapes() {
        let mut w = Watch::new("a".into());
        assert_eq!(w.tick(0.1, 3.0, false, false), Beat::Rest);
        assert_eq!(w.tick(0.15, 3.0, false, false), Beat::Swap);
        assert_eq!(w.tick(0.1, 3.0, false, false), Beat::Rest);
        assert_eq!((w.tick(0.1, 3.0, false, true), w.dark), (Beat::Enter, 1.0));
        w.enter(0.0, None);
        assert_eq!(w.tick(0.1, 3.0, false, false), Beat::Begin);
        assert!((w.dark - 0.5).abs() < 1e-9 && !w.still());
        w.phase = Phase::Load;
        assert_eq!(w.tick(LOAD_MAX + 1.0, 3.0, false, false), Beat::Enter, "算太久就不等了");
    }
}
