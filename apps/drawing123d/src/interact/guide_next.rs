//! 解說表格的「下一步」欄與選項，以及打字中的說明和選項。

use super::guide_panel::{GAP, GuideCtx, Pick, Row, TOUCH};
use eframe::egui::{Button, Color32, ComboBox, RichText, TextEdit, Ui, vec2};
use geom::guide::{CHOICE_MAX, Choice, Guide, LABEL_MAX, Next, TEXT_MAX};
use geom::viewer_html::ViewerLang;
use ui_kit::LIGHT_CAD;

/// 還沒寫字的底色。
const EMPTY: Color32 = Color32::from_rgb(255, 247, 214);
/// 選項「去哪一步」的寬度。
const TARGET: f32 = 130.0;

/// 打字中、還沒寫進文件的內容。
pub(crate) struct Typed {
    pub(crate) step: String,
    /// 第幾個選項；`None` 是說明。
    pub(crate) choice: Option<usize>,
    pub(crate) lang: ViewerLang,
    pub(crate) text: String,
}

impl Typed {
    /// 寫進步驟；步驟或選項已經不在就算了。
    pub(crate) fn put(self, guide: &mut Guide) {
        let Some(step) = guide.steps.iter_mut().find(|s| s.id == self.step) else { return };
        let field = match (self.choice, &mut step.next) {
            (None, _) if self.lang == ViewerLang::En => Some(&mut step.text_en),
            (None, _) => Some(&mut step.text),
            (Some(i), Next::Choice(list)) => list.get_mut(i).map(|c| words(c, self.lang)),
            _ => None,
        };
        if let Some(field) = field {
            *field = self.text.trim().to_owned();
        }
    }
}

fn words(c: &mut Choice, lang: ViewerLang) -> &mut String {
    if lang == ViewerLang::En { &mut c.text_en } else { &mut c.text }
}

/// 一個可以打字的格子：現在的字，以及另一種語言寫了什麼。
struct Field<'a> {
    step: &'a str,
    choice: Option<usize>,
    /// 中文、英文。
    texts: [&'a str; 2],
}

impl GuideCtx<'_> {
    pub(super) fn text_ui(&mut self, ui: &mut Ui, row: &Row) {
        let texts = [row.step.text.as_str(), row.step.text_en.as_str()];
        self.field_ui(ui, &Field { step: &row.step.id, choice: None, texts }, f32::INFINITY);
    }

    fn field_ui(&mut self, ui: &mut Ui, field: &Field, width: f32) {
        let lang = self.state.lang;
        let [now, other] = if lang == ViewerLang::En { [field.texts[1], field.texts[0]] } else { field.texts };
        let mine = |t: &Typed| t.step == field.step && t.choice == field.choice && t.lang == lang;
        let mut text = self.state.text.as_ref().filter(|t| mine(t)).map_or_else(|| now.to_owned(), |t| t.text.clone());
        let hint = match (other.is_empty(), field.choice) {
            (false, _) => other,
            (true, None) => self.i18n.t("panel.guide.text_hint"),
            (true, Some(_)) => self.i18n.t("panel.guide.choice_hint"),
        };
        let edit = match field.choice {
            None => TextEdit::multiline(&mut text).desired_rows(2).char_limit(TEXT_MAX),
            Some(_) => TextEdit::singleline(&mut text).char_limit(LABEL_MAX).min_size(vec2(0.0, TOUCH)),
        };
        let mut edit = edit.id_salt(("text", field.choice)).desired_width(width).hint_text(hint);
        if now.trim().is_empty() {
            edit = edit.background_color(EMPTY);
        }
        let r = ui.add(edit);
        if r.changed() {
            self.state.text = Some(Typed { step: field.step.to_owned(), choice: field.choice, lang, text });
        }
        let here = |t: &mut Typed| t.step == field.step && t.choice == field.choice;
        if r.lost_focus()
            && let Some(typed) = self.state.text.take_if(here)
        {
            typed.put(&mut self.draft);
        }
    }

    /// 怎麼到下一步。
    pub(super) fn next_ui(&mut self, ui: &mut Ui, row: &Row, width: f32) {
        let next = &row.step.next;
        let ways = [("button", Next::Button), ("auto", Next::Auto), ("mark", Next::Mark), ("choice", Next::Choice(Vec::new())), ("end", Next::End)];
        let same = |a: &Next, b: &Next| std::mem::discriminant(a) == std::mem::discriminant(b);
        let name = |key: &str| self.i18n.t(&format!("panel.guide.next_{key}")).to_owned();
        let shown = ways.iter().find(|(_, way)| same(way, next)).map(|(key, _)| name(key)).unwrap_or_default();
        let mut pick = None;
        let combo = ComboBox::from_id_salt("next").width(width).truncate().selected_text(shown);
        let r = combo.show_ui(ui, |ui| {
            for (key, way) in ways {
                let on = same(&way, next);
                if ui.selectable_label(on, name(key)).clicked() && !on {
                    pick = Some(way);
                }
            }
        });
        r.response.on_hover_text(self.i18n.t("panel.guide.next_tip"));
        if *next == Next::Mark && (row.step.mark.is_none() || row.look.mark_lost) {
            ui.label(RichText::new(self.i18n.t("panel.guide.need_mark")).color(LIGHT_CAD.err_red).size(12.0));
        }
        let Some(way) = pick else { return };
        let way = if matches!(way, Next::Choice(_)) { Next::Choice(self.first_choices(row.index)) } else { way };
        self.change(&row.step.id, |s| s.next = way);
    }

    /// 剛改成選項時先放兩個：繼續與結束，兩種語言都寫好。
    fn first_choices(&self, index: usize) -> Vec<Choice> {
        let words = |key: &'static str, to: Option<String>| Choice {
            text: self.i18n.t_in("zh-TW", key).to_owned(),
            text_en: self.i18n.t_in("en", key).to_owned(),
            to,
        };
        let after = self.doc.guide.steps.get(index + 1).map(|s| s.id.clone());
        let go = after.map(|to| words("panel.guide.choice_go", Some(to)));
        go.into_iter().chain([words("panel.guide.choice_end", None)]).collect()
    }

    /// 選項列在這一步的下面，一個一列。
    pub(super) fn choices_ui(&mut self, ui: &mut Ui, row: &Row) {
        let Next::Choice(list) = &row.step.next else { return };
        let steps = self.doc.guide.steps.iter().enumerate();
        let targets: Vec<(String, String)> = steps
            .filter(|(_, s)| s.id != row.step.id)
            .map(|(i, s)| (s.id.clone(), self.i18n.t_args("panel.guide.step_number", &[("n", &(i + 1).to_string())])))
            .collect();
        let mut edit = None;
        for (i, choice) in list.iter().enumerate() {
            ui.push_id(("choice", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(self.small("panel.guide.choice"));
                    let width = (ui.available_width() - TARGET - TOUCH - GAP * 4.0).clamp(80.0, 420.0);
                    let texts = [choice.text.as_str(), choice.text_en.as_str()];
                    self.field_ui(ui, &Field { step: &row.step.id, choice: Some(i), texts }, width);
                    let name = targets.iter().find(|t| Some(&t.0) == choice.to.as_ref()).map(|t| t.1.clone()).unwrap_or_default();
                    let none = Some(self.i18n.t("panel.guide.choice_finish"));
                    let lost = self.doc.guide.choice_lost(choice);
                    let now = Pick { value: choice.to.clone(), name, lost, none, list: &targets };
                    if let Some(to) = self.choose(ui, "to", TARGET, now) {
                        edit = Some((i, Some(to)));
                    }
                    let drop = ui.add_enabled(list.len() > 1, Button::new("✕").min_size(vec2(TOUCH, TOUCH)));
                    if drop.on_hover_text(self.i18n.t("panel.guide.choice_drop")).clicked() {
                        edit = Some((i, None));
                    }
                });
            });
        }
        let more = list.len() < CHOICE_MAX && self.button(ui, true, "panel.guide.choice_add").clicked();
        if edit.is_none() && !more {
            return;
        }
        // 序號要變了，打到一半的先寫進去
        if let Some(typed) = self.state.text.take() {
            typed.put(&mut self.draft);
        }
        self.change(&row.step.id, |s| {
            let Next::Choice(list) = &mut s.next else { return };
            match edit {
                Some((i, Some(to))) => list[i].to = to,
                Some((i, None)) => drop(list.remove(i)),
                None => list.push(Choice::default()),
            }
        });
    }
}
