//! 動畫時間軸：右側停靠面板的窄版（每個動作一條，點選跳到該時間，
//! 片段列可前移／後移／刪除）與底部寬版共用的片段模型。
//! 列資料由 `rows` 依排程展開，合併動作的子動作縮排顯示；
//! 底部寬版（拖右緣改時長、拖本體改延遲）在 `timeline_panel`。
//! 兩版都不改動畫模型：拖曳最後換算成 duration／delay 的
//! `action_edit` 一筆 Command，`.d123` 格式不變。

use super::AnimCtx;
use automation::ApiError;
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use geom::anim::timing::{Span, clip_duration, schedule_list};
use geom::anim::{ActionKind, AnimAction, AnimClip, AnimScene, StartRule};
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

/// 底部時間軸的一個片段：排程後的絕對起訖＋所屬平行組的原點。
/// 拖本體只改 delay，所以要記組原點：開始時間不能早於原點，
/// 早於原點就是想跨到前一組，v1 不支援（彈回並說明）。
pub(super) struct Seg {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: &'static str,
    pub(super) span: Span,
    pub(super) delay: f64,
    pub(super) group_origin: f64,
    pub(super) is_group: bool,
    pub(super) is_sampled: bool,
    /// 物理片段的前面動作改過，要重算。
    pub(super) stale: bool,
    pub(super) lane: usize,
}

/// 底部時間軸拖曳模式：右緣改時長、本體改延遲、播放列跳轉、捲軸平移。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimelineDragMode {
    Duration,
    Delay,
    Scrub,
    Pan,
}

/// 一次底部時間軸拖曳的狀態：拖曳中只預覽（cur_*），
/// 放開才送一筆 Command，所以一次拖曳就是一個復原步驟。
#[derive(Clone)]
pub(crate) struct TimelineDrag {
    pub(super) mode: TimelineDragMode,
    pub(super) clip_id: String,
    pub(super) id: String,
    pub(super) orig_duration: f64,
    pub(super) orig_delay: f64,
    pub(super) orig_start: f64,
    pub(super) group_origin: f64,
    /// Delay 模式：抓取點與片段起點的秒差；Pan 模式：起始捲動秒數。
    pub(super) grab: f64,
    /// Pan 模式：起始指標 x。
    pub(super) start_x: f32,
    pub(super) cur_duration: f64,
    pub(super) cur_delay: f64,
    /// 想拖到組原點之前（跨組）：夾回原點並顯示說明。
    pub(super) blocked: bool,
    pub(super) is_sampled: bool,
}

/// 把段落展開成片段清單，軌道依目標物件分組（同物件的前進／回程
/// 在同一軌，顯示分組而已，不改清單順序與排程）。
/// 回傳（片段, 軌道標籤）；停用的動作不畫（與右側窄版一致）。
pub(super) fn collect_segs(
    scene: &AnimScene,
    clip: &AnimClip,
    kind_label: &dyn Fn(&'static str) -> String,
) -> (Vec<Seg>, Vec<String>) {
    let mut raw: Vec<(Seg, String, String)> = Vec::new();
    collect_list(scene, &clip.actions, 0.0, 0, kind_label, &mut raw);
    let stale = geom::anim::sim_basis::stale_physics(&clip.actions);
    for (seg, _, _) in &mut raw {
        seg.stale = stale.contains(&seg.id);
    }
    let mut keys: Vec<String> = Vec::new();
    let mut lanes: Vec<String> = Vec::new();
    let mut segs = Vec::with_capacity(raw.len());
    for (mut seg, key, lane_label) in raw {
        seg.lane = match keys.iter().position(|k| *k == key) {
            Some(i) => i,
            None => {
                keys.push(key);
                lanes.push(lane_label);
                lanes.len() - 1
            }
        };
        segs.push(seg);
    }
    (segs, lanes)
}

fn collect_list(
    scene: &AnimScene,
    list: &[AnimAction],
    origin: f64,
    depth: usize,
    kind_label: &dyn Fn(&'static str) -> String,
    out: &mut Vec<(Seg, String, String)>,
) {
    // 與 schedule_list 同一套組別判定：接續開始開新組、與上一步同時
    // 開始加入目前組；組原點就是 delay 的零點。
    let spans = schedule_list(list, origin);
    let mut group_origin = origin;
    let mut group_end = origin;
    let mut have_group = false;
    for (a, span) in list.iter().zip(spans) {
        let Some(span) = span else { continue };
        let join = have_group && a.start == StartRule::WithPrevious;
        if !join {
            if have_group {
                group_origin = group_end;
            }
            have_group = true;
            group_end = group_origin;
        }
        group_end = group_end.max(span.end);
        let is_group = matches!(a.kind, ActionKind::Group { .. });
        let targets = crate::anim_ctrl::target_names(scene, a);
        let lane_label = if is_group {
            // 合併動作自己一軌，子動作照各自目標分軌（縮排標示層級）。
            let label = if a.name.is_empty() {
                kind_label(crate::anim_ctrl::kind_key(&a.kind))
            } else {
                a.name.clone()
            };
            format!("{}{label}", "　".repeat(depth))
        } else if targets.is_empty() {
            format!("{}{}", "　".repeat(depth), kind_label(crate::anim_ctrl::kind_key(&a.kind)))
        } else {
            format!("{}{targets}", "　".repeat(depth))
        };
        let lane_key = if is_group {
            format!("group:{}", a.id)
        } else {
            lane_label.clone()
        };
        out.push((
            Seg {
                id: a.id.clone(),
                name: a.name.clone(),
                kind: crate::anim_ctrl::kind_key(&a.kind),
                span,
                delay: a.delay.max(0.0),
                group_origin,
                is_group,
                is_sampled: matches!(a.kind, ActionKind::Sampled { .. }),
                stale: false,
                lane: 0,
            },
            lane_key,
            lane_label,
        ));
        if let ActionKind::Group { children } = &a.kind {
            collect_list(scene, children, span.start, depth + 1, kind_label, out);
        }
    }
}

/// 吸附：先吸鄰近片段邊緣（門檻內取最近），否則吸 0.1 秒格線。
pub(super) fn snap_time(t: f64, edges: &[f64], thresh: f64) -> f64 {
    let mut best: Option<(f64, f64)> = None;
    for &e in edges {
        let d = (e - t).abs();
        if d <= thresh && best.map_or(true, |(bd, _)| d < bd) {
            best = Some((d, e));
        }
    }
    match best {
        Some((_, e)) => e,
        None => (t * 10.0).round() / 10.0,
    }
}

/// 拖曳預覽：把 cur 值套到段落副本上重算排程，後續片段跟著移，
/// 使用者放開前就看到結果；文件本身放開才改。
pub(super) fn preview_clip(clip: &AnimClip, drag: &TimelineDrag) -> AnimClip {
    let mut clip = clip.clone();
    fn find<'a>(list: &'a mut [AnimAction], id: &str) -> Option<&'a mut AnimAction> {
        for a in list {
            if a.id == id {
                return Some(a);
            }
            if let ActionKind::Group { children } = &mut a.kind
                && let Some(x) = find(children, id)
            {
                return Some(x);
            }
        }
        None
    }
    if let Some(a) = find(&mut clip.actions, &drag.id) {
        match drag.mode {
            TimelineDragMode::Duration => a.duration = drag.cur_duration,
            TimelineDragMode::Delay => a.delay = drag.cur_delay,
            _ => {}
        }
    }
    clip
}

#[cfg(test)]
mod tests {
    use super::snap_time;

    #[test]
    fn snap_prefers_neighbor_edge_then_tenth_grid() {
        // 門檻內吸邊緣（即使不在 0.1 格線上）
        assert_eq!(snap_time(2.03, &[2.0, 3.5], 0.08), 2.0);
        assert_eq!(snap_time(3.44, &[2.0, 3.5], 0.08), 3.5);
        // 門檻外吸 0.1 秒
        assert_eq!(snap_time(2.24, &[2.0], 0.08), 2.2);
        assert_eq!(snap_time(2.26, &[], 0.08), 2.3);
        // 兩個邊緣都近時取最近的
        assert_eq!(snap_time(2.04, &[2.0, 2.1], 0.08), 2.0);
    }
}

impl AnimCtx<'_> {
    /// 時間軸：每個動作一條，紅線是目前時間。點空白處跳到該時間，點動作條選取並跳到起點。
    // 時間軸只負責顯示與跳轉：列資料由 rows 依排程展開，
    // 改順序/刪除走片段列的 Command，不在這裡改文件。
    pub(crate) fn anim_timeline_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        // 底部寬版時間軸的入口常駐在這裡（任務發生處）：收起後
        // 也能從這裡或底部標題列展開，不藏進其他視窗。
        let toggle = format!(
            "{} {}",
            if self.state.timeline_collapsed { "▸" } else { "▾" },
            self.tr("panel.anim.timeline_toggle")
        );
        if ui
            .small_button(toggle)
            .on_hover_text(self.tr("panel.anim.timeline_hint"))
            .clicked()
        {
            self.state.timeline_collapsed = !self.state.timeline_collapsed;
        }
        let scene = self.doc().anim_scene_nodes();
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
            let selected = self.state.sel.contains(&r.id);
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
        let x = x_of(self.state.t);
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)),
        );
        if let Some((id, t)) = hit {
            self.state.sel = vec![id];
            self.anim_seek(t);
        } else if (resp.clicked() || resp.dragged())
            && let Some(pt) = pointer
        {
            self.anim_seek(t_of(pt.x));
        }
        // 動畫模式中片段操作在底部時間軸旁（`anim_fragment_bar_ui`），這裡不重複。
        if !self.state.mode {
            self.anim_fragment_ui(ui, &clip, &list);
        }
    }

    /// 底部時間軸上方的片段操作列；收起時間軸時仍顯示。
    pub(super) fn anim_fragment_bar_ui(&mut self, ui: &mut Ui, clip: &AnimClip) {
        let scene = self.doc().anim_scene_nodes();
        let mut list = Vec::new();
        rows(&scene, &clip.actions, 0.0, 0, &mut list);
        self.anim_fragment_ui(ui, clip, &list);
    }

    /// 點選的片段可刪除、調整順序、設「碰到就停」或重新模擬（0.33.9，動作面板移除後補回）。
    fn anim_fragment_ui(&mut self, ui: &mut Ui, clip: &AnimClip, list: &[Row]) {
        let Some(row) = list.iter().find(|r| self.state.sel.contains(&r.id)) else {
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
                    self.doc(),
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
                    self.doc(),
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
                    self.doc(),
                    &clip.id,
                    std::slice::from_ref(&row.id),
                ));
            }
            self.anim_stop_toggle_ui(ui, clip, &row.id);
            self.anim_resim_fragment_ui(ui, clip, &row.id);
        });
        if let Some(p) = planned {
            let ok = p.is_ok();
            self.anim_run(p);
            if ok {
                if deleted {
                    self.state.sel.clear();
                }
                // 順序／內容改了：舊碰撞停點已在 ops 清除，時間夾回新總長
                // （出口在 exec 後執行，讀的是新文件）。
                self.exits.push(super::AnimExit::ClampAnimTime {
                    clip_id: clip.id.clone(),
                });
            }
        }
    }

    // 跳轉只改播放位置不改文件，所以不進 Undo。
    pub(super) fn anim_seek(&mut self, t: f64) {
        self.state.physics_preview = None;
        self.state.t = t;
        self.state.set_clock(t);
        self.state.playing = false;
        self.state.previewing = true;
    }
}
