//! 試玩時的搖桿與按鈕：畫在 3D 畫面下方，手指在 egui 之前先收走。

use super::state::App;
use crate::blocks::pad::{REACH, Zone};
use eframe::egui::{self, Align2, Area, Color32, FontId, Id, Key, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use logic_run::{Event, Stick};
use ui_kit::LIGHT_CAD;

const STICK: f32 = 104.0;
const KNOB: f32 = 23.0;
const BUTTON: f32 = 56.0;
const GAP: f32 = 8.0;
/// 右邊讓出檢視工具，下面讓出格點吸附列。
const RIGHT: f32 = 64.0;
const BOTTOM: f32 = 60.0;

fn area_id(zone: Zone) -> Id {
    Id::unique(match zone {
        Zone::Stick => ("blocks_pad", usize::MAX),
        Zone::Button(i) => ("blocks_pad", i),
    })
}

impl App {
    /// 每一幀 egui 處理輸入之前。
    pub(super) fn pad_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let count = self.interact.play().map(|p| (p.pad.stick, p.pad.buttons.len()));
        // 上面蓋著別的視窗時，按到的是那個視窗
        let hit = |pos| {
            let (stick, buttons) = count?;
            let top = ctx.layer_id_at(pos)?.id;
            let zones = stick.then_some(Zone::Stick).into_iter().chain((0..buttons).map(Zone::Button));
            zones.into_iter().find(|z| area_id(*z) == top)
        };
        let touched = self.blocks.fingers.filter(&mut raw.events, hit);
        let Some(play) = self.interact.play_mut() else { return };
        for (zone, what) in touched {
            if let Some(name) = play.pad.touched(zone, what) {
                play.events.push(Event::Button { name });
            }
        }
    }

    /// 給積木的搖桿數值；沒放搖桿時是 `None`。
    pub(super) fn pad_stick(&self, ctx: &egui::Context) -> Option<Stick> {
        let pad = &self.interact.play()?.pad;
        let mut v = pad.value();
        if self.shots_walking() && !ctx.egui_wants_keyboard_input() {
            v = with_keys(v, |key| ctx.input(|i| i.key_down(key) && !i.modifiers.any()));
        }
        let [right, up] = v;
        let [x, y] = self.shots_ground([right, up]);
        pad.stick.then_some(Stick { right, up, x, y })
    }

    pub(super) fn pad_overlay_ui(&mut self, ctx: &egui::Context, stage: Rect) {
        if self.shots_walking() && self.interact.play().is_some_and(|play| play.pad.aim) {
            crosshair(ctx, stage);
        }
        let Some(play) = self.interact.play_mut() else { return };
        let pad = &mut play.pad;
        let mut left = stage.left() + 10.0;
        if pad.stick {
            let min = pos2(left, stage.bottom() - STICK - 10.0);
            pad.center = min + vec2(STICK, STICK) / 2.0;
            left += STICK + GAP;
            let knob = pad.center + pad.pushed * REACH;
            show(ctx, Zone::Stick, Rect::from_min_size(min, vec2(STICK, STICK)), |p, r| {
                let ring = Stroke::new(2.0, LIGHT_CAD.accent.gamma_multiply(0.4));
                p.circle(r.center(), STICK / 2.0 - 1.0, Color32::from_white_alpha(140), ring);
                p.circle_filled(knob, KNOB, LIGHT_CAD.accent.gamma_multiply(0.85));
            });
        }
        let font = FontId::proportional(16.0);
        let edge = stage.right() - RIGHT;
        let (mut right, mut bottom) = (edge, stage.bottom() - BOTTOM);
        for (i, name) in pad.buttons.iter().enumerate() {
            let down = pad.down.contains(&i);
            let color = if down { Color32::WHITE } else { LIGHT_CAD.accent };
            let room = (edge - left).max(BUTTON);
            let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font.clone(), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room - 28.0);
            let text = ctx.fonts_mut(|f| f.layout_job(job));
            let width = (text.size().x + 28.0).clamp(BUTTON, room);
            if right - width < left && right < edge {
                (right, bottom) = (edge, bottom - BUTTON - GAP);
            }
            let rect = Rect::from_min_max(pos2(right - width, bottom - BUTTON), pos2(right, bottom));
            right -= width + GAP;
            show(ctx, Zone::Button(i), rect, |p, r| {
                let fill = if down { LIGHT_CAD.accent } else { Color32::from_white_alpha(220) };
                let ring = Stroke::new(2.0, LIGHT_CAD.accent.gamma_multiply(0.4));
                p.rect(r.shrink(1.0), BUTTON / 2.0, fill, ring, StrokeKind::Inside);
                p.galley(Align2::CENTER_CENTER.anchor_size(r.center(), text.size()).min, text.clone(), color);
            });
        }
    }
}

/// 第一人稱在電腦上也可以用 WASD 走。
fn with_keys([right, up]: [f64; 2], down: impl Fn(Key) -> bool) -> [f64; 2] {
    let on = |key| f64::from(u8::from(down(key)));
    let v = [right + on(Key::D) - on(Key::A), up + on(Key::W) - on(Key::S)];
    v.map(|x| x / v[0].hypot(v[1]).max(1.0))
}

/// 正中央的準星：黑底白線，什麼背景都看得到。不擋點選與拖拉。
fn crosshair(ctx: &egui::Context, stage: Rect) {
    let id = Id::unique("blocks_aim");
    Area::new(id).fixed_pos(stage.center()).interactable(false).constrain(false).show(ctx, |ui| {
        let p = ui.painter().with_clip_rect(stage);
        for (width, color) in [(4.0, Color32::from_black_alpha(120)), (2.0, Color32::WHITE)] {
            for way in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                p.line_segment([stage.center() + way * 4.0, stage.center() + way * 11.0], Stroke::new(width, color));
            }
        }
    });
}

/// 佔住這塊位置，滑鼠不會穿過去碰到 3D 畫面。
fn show(ctx: &egui::Context, zone: Zone, rect: Rect, paint: impl Fn(&egui::Painter, Rect)) {
    Area::new(area_id(zone)).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
        paint(&ui.painter().with_clip_rect(rect.expand(2.0)), rect);
    });
}
