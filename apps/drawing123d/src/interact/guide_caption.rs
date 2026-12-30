//! 觀看解說時畫面上的說明、選項與按鈕；播到哪一步在 `guide_watch.rs`。

use super::guide_watch::WatchExit;
use eframe::egui::{self, Align, Align2, Area, Button, Color32, FontId, Frame, Id, Label, Layout, Margin, Order, Painter, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};
use geom::guide::Leave;
use geom::viewer_html::ViewerLang;
use i18n::I18n;
use ui_kit::LIGHT_CAD;

/// 步驟再多就只寫數字，不畫點。
const DOTS: usize = 12;
/// 說明最多寬多少。
const WIDTH: f32 = 720.0;
const PANEL: Color32 = Color32::from_rgba_premultiplied(14, 30, 50, 238);
const INK: Color32 = Color32::from_rgb(15, 32, 54);
const DOT: Color32 = Color32::from_rgb(251, 191, 36);
/// 標示的底色。
const MARK: Color32 = Color32::from_rgb(217, 95, 2);

/// 標示零件的名稱標籤。
pub(crate) struct MarkLabel {
    pub(crate) rect: Rect,
    /// 指著零件的那一點。
    tip: Pos2,
    text: std::sync::Arc<egui::Galley>,
}

impl MarkLabel {
    pub(crate) fn new(painter: &Painter, tip: Pos2, name: String) -> Self {
        let text = painter.layout_no_wrap(name, FontId::proportional(14.0), Color32::WHITE);
        let rect = Align2::CENTER_BOTTOM.anchor_size(tip - vec2(0.0, 14.0), text.size() + vec2(16.0, 8.0));
        Self { rect, tip, text }
    }

    pub(crate) fn paint(self, painter: &Painter) {
        painter.line_segment([self.rect.center_bottom(), self.tip], Stroke::new(2.0, MARK));
        painter.rect_filled(self.rect, 6.0, MARK);
        painter.galley(self.rect.min + vec2(8.0, 4.0), self.text, Color32::WHITE);
    }
}

/// 影片的字幕：和觀看時一樣的框，沒有按鈕。
pub(crate) fn subtitle(painter: &Painter, stage: Rect, text: &str) {
    let margin = vec2(18.0, 12.0);
    let room = (stage.width() - 24.0).min(WIDTH) - margin.x * 2.0;
    let text = painter.layout(text.to_owned(), FontId::proportional(17.0), Color32::WHITE, room);
    let rect = Align2::CENTER_BOTTOM.anchor_size(stage.center_bottom() - vec2(0.0, 16.0), text.size() + margin * 2.0);
    painter.rect_filled(rect, 14.0, PANEL);
    painter.galley(rect.min + margin, text, Color32::WHITE);
}

pub(crate) struct Caption<'a> {
    pub(crate) i18n: &'a I18n,
    /// 說明、選項與按鈕的語言。
    pub(crate) lang: ViewerLang,
    /// 有另一種語言可以換。
    pub(crate) swap: bool,
    pub(crate) text: &'a str,
    pub(crate) leave: Leave<'a>,
    /// 有上一步可以退。
    pub(crate) back: bool,
    pub(crate) index: usize,
    pub(crate) total: usize,
    pub(crate) auto: bool,
    /// 有旁白或配樂時，聲音開著沒有。
    pub(crate) sound: Option<bool>,
}

impl Caption<'_> {
    fn t(&self, key: &str) -> String {
        self.i18n.t_in(self.lang.tag(), &format!("panel.guide.{key}")).to_owned()
    }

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
                        ui.add(Label::new(RichText::new(self.text).color(Color32::WHITE).size(17.0)).wrap());
                        ui.add_space(8.0);
                    }
                    self.choices_ui(ui, &mut out);
                    ui.horizontal(|ui| self.row_ui(ui, &mut out));
                });
            });
        out
    }

    fn top_ui(&self, ui: &mut Ui, out: &mut Option<WatchExit>) {
        let mut button = |key: &str, on: bool| {
            let fill = if on { LIGHT_CAD.accent_bg } else { LIGHT_CAD.panel_bg };
            ui.add(Button::new(self.t(key)).fill(fill).min_size(vec2(72.0, 40.0))).clicked()
        };
        if self.swap && button("other_lang", false) {
            *out = Some(WatchExit::Swap);
        }
        if let Some(on) = self.sound
            && button("sound", on)
        {
            *out = Some(WatchExit::Mute(on));
        }
        if button("auto_play", self.auto) {
            *out = Some(WatchExit::Auto(!self.auto));
        }
        if button("end", false) {
            *out = Some(WatchExit::End);
        }
    }

    /// 一個選項一列，手指好按。
    fn choices_ui(&self, ui: &mut Ui, out: &mut Option<WatchExit>) {
        let Leave::Choices(list) = &self.leave else { return };
        for (i, choice) in list.iter().enumerate() {
            let text = RichText::new(choice.say(self.lang)).color(Color32::WHITE).size(16.0);
            let button = Button::new(text)
                .wrap()
                .fill(Color32::from_white_alpha(31))
                .stroke(edge())
                .corner_radius(9)
                .min_size(vec2(ui.available_width(), 44.0));
            if ui.push_id(i, |ui| ui.add(button)).inner.clicked() {
                *out = Some(WatchExit::Choose(choice.to.clone()));
            }
        }
        ui.add_space(4.0);
    }

    fn row_ui(&self, ui: &mut Ui, out: &mut Option<WatchExit>) {
        self.count_ui(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let big = |key: &str, color: Color32| {
                let text = RichText::new(self.t(key)).color(color).size(16.0);
                Button::new(text).corner_radius(9).min_size(vec2(84.0, 44.0))
            };
            let main = match self.leave {
                Leave::Button | Leave::Auto => Some(("next", WatchExit::Next)),
                Leave::End => Some(("again", WatchExit::Again)),
                Leave::Mark | Leave::Choices(_) => None,
            };
            if let Some((key, exit)) = main
                && ui.add(big(key, INK).fill(Color32::WHITE)).clicked()
            {
                *out = Some(exit);
            }
            if self.leave == Leave::Mark {
                ui.label(RichText::new(self.t("tap_mark")).color(DOT).size(16.0));
            }
            let back = big("back", Color32::WHITE).fill(Color32::TRANSPARENT).stroke(edge());
            if self.back && ui.add(back).clicked() {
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

fn edge() -> Stroke {
    Stroke::new(1.0, Color32::from_white_alpha(110))
}
