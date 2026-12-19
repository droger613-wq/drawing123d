//! 動畫時間軸：每個動作一條，點選跳到該時間，片段列可前移／後移／刪除。
//! 列資料由 `rows` 依排程展開，合併動作的子動作縮排顯示。

use crate::App;
use automation::ApiError;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use geom::anim::timing::{Span, clip_duration, schedule_list};
use geom::anim::{ActionKind, AnimAction, AnimClip, AnimScene};
use session::Command;
use ui_kit::LIGHT_CAD;

/// 時間軸的一列（合併動作的子動作縮排顯示）。
struct Row {
    id: String,
    depth: usize,
    kind: &'static str,
    name: String,
    targets: String,
    span: Option<Span>,
    disabled: bool,
    reversed: bool,
    is_group: bool,
}

fn rows(scene: &AnimScene, list: &[AnimAction], origin: f64, depth: usize, out: &mut Vec<Row>) {
    for (a, span) in list.iter().zip(schedule_list(list, origin)) {
        out.push(Row {
            id: a.id.clone(),
            depth,
            kind: crate::anim_ctrl::kind_key(&a.kind),
            name: a.name.clone(),
            targets: crate::anim_ctrl::target_names(scene, a),
            span,
            disabled: a.disabled,
            reversed: a.reversed,
            is_group: matches!(a.kind, ActionKind::Group { .. }),
        });
        if let ActionKind::Group { children } = &a.kind {
            rows(
                scene,
                children,
                span.map(|s| s.start).unwrap_or(origin),
                depth + 1,
                out,
            );
        }
    }
}

/// 動作在同層清單的位置與同層總數（時間軸片段前移／後移用，0.33.9）。
fn sibling_pos(list: &[AnimAction], id: &str) -> Option<(usize, usize)> {
    for (i, a) in list.iter().enumerate() {
        if a.id == id {
            return Some((i, list.len()));
        }
        if let ActionKind::Group { children } = &a.kind
            && let Some(p) = sibling_pos(children, id)
        {
            return Some(p);
        }
    }
    None
}

impl App {
    /// 時間軸：每個動作一條，紅線是目前時間。點空白處跳到該時間，點動作條選取並跳到起點。
    // 時間軸只負責顯示與跳轉：列資料由 rows 依排程展開，
    // 改順序/刪除走片段列的 Command，不在這裡改文件。
    pub(crate) fn anim_timeline_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        let scene = self.session.doc.anim_scene_nodes();
        let mut list = Vec::new();
        rows(&scene, &clip.actions, 0.0, 0, &mut list);
        let total = clip_duration(&clip).max(1e-6);
        let lane = 12.0;
        let height = (list.len() as f32 * lane + 18.0).clamp(30.0, 220.0);
        let width = ui.available_width().max(120.0);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, Color32::from_gray(0xF4));
        let x_of = |t: f64| rect.left() + 4.0 + (t / total) as f32 * (rect.width() - 8.0);
        let t_of = |x: f32| {
            (((x - rect.left() - 4.0) / (rect.width() - 8.0)) as f64 * total).clamp(0.0, total)
        };
        // 每秒刻度
        let step = if total > 20.0 { 5.0 } else { 1.0 };
        let mut s = 0.0;
        while s <= total + 1e-9 {
            let x = x_of(s);
            p.line_segment(
                [
                    egui::pos2(x, rect.bottom() - 12.0),
                    egui::pos2(x, rect.bottom()),
                ],
                egui::Stroke::new(1.0, Color32::from_gray(0xB0)),
            );
            p.text(
                egui::pos2(x + 2.0, rect.bottom() - 1.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{s:.0}"),
                egui::FontId::proportional(9.0),
                LIGHT_CAD.muted,
            );
            s += step;
        }
        let mut hit = None;
        let pointer = resp.interact_pointer_pos();
        for (k, r) in list.iter().enumerate() {
            let Some(span) = r.span else { continue };
            let y = rect.top() + 3.0 + k as f32 * lane;
            let x0 = x_of(span.start);
            let x1 = x_of(span.end).max(x0 + 3.0);
            let bar = egui::Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + lane - 3.0));
            let selected = self.anim.sel.contains(&r.id);
            let fill = if r.is_group {
                Color32::from_rgb(0xC7, 0xD2, 0xFE)
            } else if selected {
                Color32::from_rgb(0x25, 0x63, 0xEB)
            } else {
                Color32::from_rgb(0x93, 0xC5, 0xFD)
            };
            p.rect_filled(bar, 2.0, fill);
            if resp.clicked()
                && let Some(pt) = pointer
                && bar.contains(pt)
                && !r.is_group
            {
                hit = Some((r.id.clone(), span.start));
            }
        }
        let x = x_of(self.anim.t);
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)),
        );
        if let Some((id, t)) = hit {
            self.anim.sel = vec![id];
            self.anim_seek(t);
        } else if (resp.clicked() || resp.dragged())
            && let Some(pt) = pointer
        {
            self.anim_seek(t_of(pt.x));
        }
        self.anim_fragment_ui(ui, &clip, &list);
    }

    /// 時間軸下方：點選的片段可刪除或調整順序（0.33.9，動作面板移除後補回）。
    fn anim_fragment_ui(&mut self, ui: &mut Ui, clip: &AnimClip, list: &[Row]) {
        let Some(row) = list.iter().find(|r| self.anim.sel.contains(&r.id)) else {
            ui.label(
                RichText::new(self.tr("panel.anim.fragment_hint"))
                    .size(11.0)
                    .color(LIGHT_CAD.muted),
            );
            return;
        };
        let Some((index, siblings)) = sibling_pos(&clip.actions, &row.id) else {
            return;
        };
        let kind = self.tr(row.kind).to_owned();
        let label = if row.name.is_empty() {
            format!("{}：{kind} {}", self.tr("panel.anim.fragment"), row.targets)
        } else {
            format!(
                "{}：{kind}「{}」{}",
                self.tr("panel.anim.fragment"),
                row.name,
                row.targets
            )
        };
        let mut planned: Option<Result<Command, ApiError>> = None;
        let mut deleted = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).size(11.5));
            if ui
                .add_enabled(
                    index > 0,
                    egui::Button::new(self.tr("panel.anim.fragment_earlier")).small(),
                )
                .clicked()
            {
                planned = Some(ops::action_move(
                    &self.session.doc,
                    &clip.id,
                    &row.id,
                    index - 1,
                ));
            }
            if ui
                .add_enabled(
                    index + 1 < siblings,
                    egui::Button::new(self.tr("panel.anim.fragment_later")).small(),
                )
                .clicked()
            {
                planned = Some(ops::action_move(
                    &self.session.doc,
                    &clip.id,
                    &row.id,
                    index + 1,
                ));
            }
            if ui
                .small_button(self.tr("panel.anim.fragment_delete"))
                .clicked()
            {
                deleted = true;
                planned = Some(ops::action_delete(
                    &self.session.doc,
                    &clip.id,
                    std::slice::from_ref(&row.id),
                ));
            }
        });
        if let Some(p) = planned {
            let ok = p.is_ok();
            self.anim_run(p);
            if ok {
                if deleted {
                    self.anim.sel.clear();
                }
                // 順序／內容改了：舊碰撞停點已在 ops 清除，時間夾回新總長。
                let total = self.anim_clip().map(|c| clip_duration(&c)).unwrap_or(0.0);
                self.anim.t = self.anim.t.min(total);
                self.anim.set_clock(self.anim.t);
            }
        }
    }

    // 跳轉只改播放位置不改文件，所以不進 Undo。
    fn anim_seek(&mut self, t: f64) {
        self.anim.t = t;
        self.anim.set_clock(t);
        self.anim.playing = false;
        self.anim.previewing = true;
    }
}
