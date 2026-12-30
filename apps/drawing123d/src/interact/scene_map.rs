//! 連線圖：每個場景一個方塊，「換場景」積木是箭頭；走不到的與沒選目的地的用紅色虛線。

use doc::{Doc, Route, RouteBy};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use i18n::I18n;
use std::collections::BTreeMap;
use ui_kit::LIGHT_CAD;

const BOX: Vec2 = vec2(132.0, 46.0);
const GAP: Vec2 = vec2(104.0, 44.0);
const MARGIN: f32 = 20.0;
const ACTIVE: Color32 = Color32::from_rgb(214, 232, 248);

struct Spot {
    id: String,
    name: String,
    /// （欄, 列）；欄是從開場走幾步。
    cell: (usize, usize),
    reachable: bool,
    active: bool,
}

/// 從 `from` 到 `to` 的一支箭頭；兩個場景之間的多條路合成一支。
struct Line {
    from: usize,
    to: Option<usize>,
    label: String,
    works: bool,
}

pub(crate) struct SceneMap {
    spots: Vec<Spot>,
    lines: Vec<Line>,
    problems: Vec<String>,
}

/// 每個場景離開場幾步；走不到的排在最後一欄。
fn columns(ids: &[&str], start: &str, routes: &[Route]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = ids.iter().map(|id| (*id == start).then_some(0)).collect();
    for step in 0..ids.len() {
        let here: Vec<&str> = ids.iter().zip(&out).filter(|(_, c)| **c == Some(step)).map(|(id, _)| *id).collect();
        let next = routes.iter().filter(|r| r.by != RouteBy::Never && here.contains(&r.from.as_str()));
        for to in next.filter_map(|r| r.to.as_deref()) {
            if let Some(i) = ids.iter().position(|id| *id == to).filter(|i| out[*i].is_none()) {
                out[i] = Some(step + 1);
            }
        }
    }
    out
}

impl SceneMap {
    pub(crate) fn new(doc: &Doc, i18n: &I18n) -> Self {
        let routes = doc.routes();
        let set = doc.scenes();
        let name = |n: &str| if n.is_empty() { i18n.t("panel.scene.first").to_owned() } else { n.to_owned() };
        let ids: Vec<&str> = set.list().iter().map(|s| s.id.as_str()).collect();
        let columns = columns(&ids, set.start(), &routes);
        let last = columns.iter().flatten().max().map_or(0, |c| c + 1);
        let mut rows = BTreeMap::<usize, usize>::new();
        let spots: Vec<Spot> = (set.list().iter().zip(&columns))
            .map(|(s, column)| {
                let column = column.unwrap_or(last);
                let row = rows.entry(column).or_default();
                *row += 1;
                Spot {
                    id: s.id.clone(),
                    name: name(&s.name),
                    cell: (column, *row - 1),
                    reachable: column < last,
                    active: s.id == set.active(),
                }
            })
            .collect();
        let lines = lines(doc, i18n, &ids, &routes);
        let mut problems: Vec<String> = Vec::new();
        for s in spots.iter().filter(|s| !s.reachable) {
            problems.push(i18n.t_args("panel.scene_map.unreachable", &[("name", &s.name)]));
        }
        for (s, id) in spots.iter().zip(&ids) {
            let mine = routes.iter().filter(|r| r.from == *id);
            let (lost, idle) = mine.fold((0, 0), |(a, b), r| (a + usize::from(r.to.is_none()), b + usize::from(r.by == RouteBy::Never)));
            for (count, key) in [(lost, "panel.scene_map.lost"), (idle, "panel.scene_map.idle")] {
                if count > 0 {
                    problems.push(i18n.t_args(key, &[("name", &s.name), ("n", &count.to_string())]));
                }
            }
        }
        Self { spots, lines, problems }
    }

    /// 畫出整張圖；回傳點到的場景。
    pub(crate) fn ui(&self, ui: &mut egui::Ui, i18n: &I18n) -> Option<String> {
        let size = self.spots.iter().fold(Vec2::ZERO, |s, p| s.max(corner(p.cell) + BOX));
        let lost = self.lines.iter().any(|l| l.to.is_none());
        let size = size + vec2(MARGIN, if lost { GAP.y + MARGIN } else { MARGIN });
        let mut picked = None;
        egui::ScrollArea::both().id_salt("scene_map").max_height(ui.available_height() - 24.0 * self.problems.len() as f32 - 30.0).show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(size.max(ui.available_size()), Sense::hover());
            let boxes: Vec<Rect> = self.spots.iter().map(|p| Rect::from_min_size(area.min + corner(p.cell), BOX)).collect();
            self.lines.iter().for_each(|l| draw_line(ui, &boxes, l));
            for (p, rect) in self.spots.iter().zip(&boxes) {
                if draw_box(ui, p, *rect).on_hover_text(i18n.t("panel.scene_map.open_tip")).clicked() {
                    picked = Some(p.id.clone());
                }
            }
        });
        for text in &self.problems {
            ui.label(egui::RichText::new(text).color(LIGHT_CAD.err_red).size(12.5));
        }
        if self.lines.is_empty() {
            ui.label(egui::RichText::new(i18n.t("panel.scene_map.empty")).color(LIGHT_CAD.muted).size(12.5));
        }
        picked
    }
}

fn corner((x, y): (usize, usize)) -> Vec2 {
    vec2(MARGIN + x as f32 * (BOX.x + GAP.x), MARGIN + y as f32 * (BOX.y + GAP.y))
}

fn lines(doc: &Doc, i18n: &I18n, ids: &[&str], routes: &[Route]) -> Vec<Line> {
    let mut merged = BTreeMap::<(usize, Option<usize>, bool), Vec<String>>::new();
    let index = |id: &str| ids.iter().position(|i| *i == id);
    for r in routes {
        let Some(from) = index(&r.from) else { continue };
        let by = match &r.by {
            RouteBy::Zone(id) => {
                let view = doc.scene_views().find(|v| v.id == r.from);
                view.and_then(|v| v.interact.places.zone(id)).map(|z| z.name.clone()).unwrap_or_default()
            }
            RouteBy::Click(_) => i18n.t("panel.scene_map.click").to_owned(),
            RouteBy::Other => i18n.t("panel.scene_map.other").to_owned(),
            RouteBy::Never => i18n.t("panel.scene_map.never").to_owned(),
        };
        let to = r.to.as_deref().and_then(index);
        let names = merged.entry((from, to, r.by != RouteBy::Never && to.is_some())).or_default();
        if !names.contains(&by) {
            names.push(by);
        }
    }
    let line = |((from, to, works), names): (_, Vec<String>)| Line { from, to, label: names.join("、"), works };
    merged.into_iter().map(line).collect()
}

fn draw_box(ui: &mut egui::Ui, p: &Spot, rect: Rect) -> egui::Response {
    let r = ui.interact(rect, ui.scope_id().with(&p.id), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &p.name));
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, if p.active { ACTIVE } else { Color32::WHITE });
    if p.reachable {
        let stroke = Stroke::new(if r.hovered() { 2.5 } else { 1.5 }, LIGHT_CAD.accent);
        painter.rect_stroke(rect, 6.0, stroke, StrokeKind::Inside);
    } else {
        let c = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
        painter.extend(Shape::dashed_line(&c, Stroke::new(1.5, LIGHT_CAD.err_red), 6.0, 4.0));
    }
    let name = painter.layout(p.name.clone(), FontId::proportional(14.0), LIGHT_CAD.text, BOX.x - 12.0);
    painter.with_clip_rect(rect).galley(rect.center() - name.size() * 0.5, name, LIGHT_CAD.text);
    r
}

/// 從方塊中心往 `to` 出去時碰到邊的位置。
fn edge(rect: Rect, to: Pos2) -> Pos2 {
    let d = to - rect.center();
    let k = (rect.width() * 0.5 / d.x.abs().max(1e-3)).min(rect.height() * 0.5 / d.y.abs().max(1e-3));
    rect.center() + d * k.min(1.0)
}

fn draw_line(ui: &egui::Ui, boxes: &[Rect], line: &Line) {
    let from = boxes[line.from];
    let color = if line.works { LIGHT_CAD.text } else { LIGHT_CAD.err_red };
    let (a, b) = match line.to {
        // 去自己：右上角繞一個小彎
        Some(to) if to == line.from => (from.right_top() - vec2(30.0, 0.0), from.right_top() + vec2(-8.0, -14.0)),
        Some(to) => {
            // 來回兩支箭頭錯開
            let side = (boxes[to].center() - from.center()).normalized().rot90() * 7.0;
            (edge(from, boxes[to].center()) + side, edge(boxes[to], from.center()) + side)
        }
        None => (from.center_bottom(), from.center_bottom() + vec2(0.0, GAP.y * 0.7)),
    };
    let painter = ui.painter();
    let stroke = Stroke::new(1.8, color);
    if line.works {
        painter.line_segment([a, b], stroke);
    } else {
        painter.extend(Shape::dashed_line(&[a, b], stroke, 6.0, 4.0));
    }
    let back = (a - b).normalized() * 10.0;
    for turn in [0.45_f32, -0.45] {
        let (sin, cos) = turn.sin_cos();
        painter.line_segment([b, b + vec2(back.x * cos - back.y * sin, back.x * sin + back.y * cos)], stroke);
    }
    let mid = pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    let text = if line.to.is_none() { format!("{} → ?", line.label) } else { line.label.clone() };
    let galley = painter.layout(text, FontId::proportional(12.0), color, GAP.x - 8.0);
    let at = Align2::CENTER_CENTER.anchor_size(mid, galley.size());
    painter.rect_filled(at.expand(2.0), 3.0, LIGHT_CAD.panel_bg);
    painter.galley(at.min, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(from: &str, to: Option<&str>, by: RouteBy) -> Route {
        Route { from: from.into(), to: to.map(str::to_owned), entry: None, by, block: String::new() }
    }

    #[test]
    fn scenes_line_up_by_steps_from_the_start() {
        let routes = [
            route("a", Some("b"), RouteBy::Other),
            route("b", Some("c"), RouteBy::Click("s".into())),
            route("c", Some("a"), RouteBy::Other),
            route("a", Some("d"), RouteBy::Never),
            route("a", None, RouteBy::Other),
        ];
        assert_eq!(columns(&["c", "a", "b", "d"], "a", &routes), [Some(2), Some(0), Some(1), None]);
    }

    #[test]
    fn problems_name_the_scene() {
        let mut doc = Doc::default();
        doc.add_scene(Some("森林"), None, false).unwrap();
        let i18n = I18n::new("zh-TW");
        let map = SceneMap::new(&doc, &i18n);
        assert_eq!(map.problems.len(), 1);
        assert!(map.problems[0].contains("森林") && !map.spots[1].reachable && map.spots[1].active);
    }
}
