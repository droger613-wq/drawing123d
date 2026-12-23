//! 底部寬版時間軸（剪輯軟體式）：軌道依目標物件分組，
//! 拖片段右緣改時長、拖本體改延遲（同組內）、拖播放列跳轉，
//! 可縮放、吸附 0.1 秒與鄰近邊緣，拖曳中顯示秒數。
//!
//! 為什麼不改模型：排程本來就是 duration＋start rule＋delay 推導
//! 絕對時間，拖曳只是換算回這兩個欄位；跨組拖曳需要改 start rule
//! 與清單順序，v1 不做，彈回組原點並說明。拖曳中只預覽重算排程，
//! 放開才送一筆 `action_edit` Command，一次拖曳一個復原步驟。
//! 物理烘焙片段拖時長是拉伸取樣資料（ops 層同比例縮放取樣鍵），
//! 不是重新模擬，畫面上明標。

use super::timeline::{
    collect_segs, preview_clip, snap_time, Seg, TimelineDrag, TimelineDragMode,
};
use super::{AnimCtx, AnimExit};
use automation::ops::anim as ops;
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use geom::anim::timing::clip_duration;
use geom::anim::AnimClip;
use ui_kit::LIGHT_CAD;

const LABEL_W: f32 = 118.0;
const RULER_H: f32 = 20.0;
const SCROLL_H: f32 = 12.0;

/// 繪圖區座標換算：scroll／visible 是目前可視的時間窗（秒）。
struct Plot {
    rect: egui::Rect,
    scroll: f64,
    visible: f64,
    lane_h: f32,
    zoomed: bool,
}

impl Plot {
    fn plot_left(&self) -> f32 {
        self.rect.left() + LABEL_W
    }
    fn plot_w(&self) -> f32 {
        (self.rect.width() - LABEL_W - 6.0).max(40.0)
    }
    fn px_per_sec(&self) -> f64 {
        self.plot_w() as f64 / self.visible.max(1e-6)
    }
    fn x_of(&self, t: f64) -> f32 {
        self.plot_left() + ((t - self.scroll) * self.px_per_sec()) as f32
    }
    fn t_of(&self, x: f32) -> f64 {
        self.scroll + (x - self.plot_left()) as f64 / self.px_per_sec()
    }
    fn lane_y(&self, lane: usize) -> f32 {
        self.rect.top() + RULER_H + lane as f32 * self.lane_h
    }
    fn bar(&self, seg: &Seg) -> egui::Rect {
        let x0 = self.x_of(seg.span.start);
        let x1 = self.x_of(seg.span.end).max(x0 + 4.0);
        let y = self.lane_y(seg.lane) + 2.0;
        egui::Rect::from_min_max(
            egui::pos2(x0, y),
            egui::pos2(x1, y + self.lane_h - 4.0),
        )
    }
    fn scroll_rect(&self) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(self.plot_left(), self.rect.bottom() - SCROLL_H),
            egui::pos2(self.rect.right() - 6.0, self.rect.bottom() - 2.0),
        )
    }
}

impl AnimCtx<'_> {
    /// 底部時間軸本體：標題列（縮放／收起）＋提示＋軌道區。
    /// 沒有段落或錄製中由 adapter 不呼叫（入口在右側面板常駐）。
    pub(crate) fn anim_timeline_panel_ui(&mut self, ui: &mut Ui) {
        let Some(clip) = self.anim_clip() else {
            return;
        };
        self.timeline_header_ui(ui, &clip);
        self.anim_fragment_bar_ui(ui, &clip);
        if self.state.timeline_collapsed {
            return;
        }
        ui.label(
            RichText::new(self.tr("panel.anim.timeline_hint"))
                .size(11.0)
                .color(LIGHT_CAD.muted),
        );
        let scene = self.doc().anim_scene_nodes();
        let (segs, lanes) = collect_segs(&scene, &clip, &|k| self.tr(k).to_owned());
        if segs.iter().any(|s| s.is_sampled) {
            ui.label(
                RichText::new(self.tr("panel.anim.timeline_sampled"))
                    .size(11.0)
                    .color(Color32::from_rgb(0xB4, 0x53, 0x09)),
            );
        }
        let total = clip_duration(&clip).max(0.1);
        // 右側留頭空間：最後一片段才能往右拖長，不必先縮放。
        let scale_total = total * 1.2 + 0.5;
        let zoom = if self.state.timeline_zoom <= 0.0 {
            1.0
        } else {
            self.state.timeline_zoom.clamp(1.0, 50.0)
        };
        self.state.timeline_zoom = zoom;
        let visible = scale_total / zoom;
        let max_scroll = (scale_total - visible).max(0.0);
        self.state.timeline_scroll = self.state.timeline_scroll.clamp(0.0, max_scroll);
        let lane_count = lanes.len().max(1);
        let lane_h = (176.0 / lane_count as f32).clamp(15.0, 24.0);
        let height = RULER_H + lane_count as f32 * lane_h + if zoom > 1.0 { SCROLL_H } else { 4.0 };
        let width = ui.available_width().max(200.0);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
        let plot = Plot {
            rect,
            scroll: self.state.timeline_scroll,
            visible,
            lane_h,
            zoomed: zoom > 1.0,
        };
        self.timeline_wheel(ui, &resp, &plot, scale_total);
        self.timeline_pointer(ui, &resp, &plot, &segs, &clip, total);
        // 互動後再算繪圖片段，拖曳預覽同一幀就跟上。
        let drag = self.state.timeline_drag.clone();
        let (draw_segs, draw_lanes) = match &drag {
            Some(d)
                if d.clip_id == clip.id
                    && matches!(
                        d.mode,
                        TimelineDragMode::Duration | TimelineDragMode::Delay
                    ) =>
            {
                let preview = preview_clip(&clip, d);
                collect_segs(&scene, &preview, &|k| self.tr(k).to_owned())
            }
            _ => (segs, lanes),
        };
        self.draw_timeline(ui, &plot, &draw_segs, &draw_lanes, scale_total, drag.as_ref());
        if drag.as_ref().is_some_and(|d| d.blocked) {
            ui.label(
                RichText::new(self.tr("panel.anim.timeline_cross_group"))
                    .size(11.0)
                    .color(Color32::from_rgb(0xB4, 0x53, 0x09)),
            );
        }
    }

    fn timeline_header_ui(&mut self, ui: &mut Ui, clip: &AnimClip) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tr("panel.anim.timeline_title")).strong())
                .on_hover_text(self.tr("panel.anim.timeline_hint"));
            ui.label(
                RichText::new(&clip.name)
                    .size(11.5)
                    .color(LIGHT_CAD.muted),
            );
            if ui.small_button("−").clicked() {
                self.timeline_zoom_by(1.0 / 1.5);
            }
            if ui.small_button("+").clicked() {
                self.timeline_zoom_by(1.5);
            }
            if ui
                .small_button(self.tr("panel.anim.timeline_fit"))
                .clicked()
            {
                self.state.timeline_zoom = 1.0;
                self.state.timeline_scroll = 0.0;
            }
            let label = if self.state.timeline_collapsed {
                self.tr("panel.anim.timeline_expand")
            } else {
                self.tr("panel.anim.timeline_collapse")
            };
            if ui.small_button(label).clicked() {
                self.state.timeline_collapsed = !self.state.timeline_collapsed;
            }
        });
    }

    /// 以目前可視窗中心為錨縮放（按鈕用；滾輪以指標為錨）。
    fn timeline_zoom_by(&mut self, factor: f64) {
        let zoom = if self.state.timeline_zoom <= 0.0 {
            1.0
        } else {
            self.state.timeline_zoom
        };
        self.state.timeline_zoom = (zoom * factor).clamp(1.0, 50.0);
        if self.state.timeline_zoom <= 1.0 {
            self.state.timeline_scroll = 0.0;
        }
    }

    fn timeline_wheel(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        plot: &Plot,
        scale_total: f64,
    ) {
        if !resp.hovered() {
            return;
        }
        let (zoom_delta, scroll_y, ctrl, shift, hover) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta.y,
                i.modifiers.ctrl,
                i.modifiers.shift,
                i.pointer.hover_pos(),
            )
        });
        let factor = if (zoom_delta - 1.0).abs() > 1e-4 {
            zoom_delta as f64
        } else if ctrl && scroll_y.abs() > 0.5 {
            (-scroll_y as f64 / 240.0).exp()
        } else {
            1.0
        };
        if factor != 1.0 {
            let zoom = self.state.timeline_zoom.max(1.0);
            let new_zoom = (zoom * factor).clamp(1.0, 50.0);
            if let Some(pt) = hover {
                // 指標下的時間不動，縮放才不會迷路。
                let t = plot.t_of(pt.x);
                let visible = scale_total / new_zoom;
                let px = plot.plot_w() as f64 / visible;
                self.state.timeline_scroll =
                    t - (pt.x - plot.plot_left()) as f64 / px;
            }
            self.state.timeline_zoom = new_zoom;
        } else if shift && scroll_y.abs() > 0.5 {
            self.state.timeline_scroll -= scroll_y as f64 / plot.px_per_sec();
        }
    }

    fn timeline_pointer(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        plot: &Plot,
        segs: &[Seg],
        clip: &AnimClip,
        total: f64,
    ) {
        self.timeline_cursor(ui, resp, plot, segs);
        if resp.drag_started() {
            let pos = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos());
            if let Some(pt) = pos {
                self.timeline_drag_begin(plot, segs, clip, total, pt);
            }
        }
        if resp.dragged()
            && let Some(pt) = resp.interact_pointer_pos()
        {
            self.timeline_drag_update(plot, segs, total, pt);
        }
        let released = resp.drag_stopped()
            || (self.state.timeline_drag.is_some()
                && ui.input(|i| i.pointer.any_released())
                && !resp.dragged());
        if released {
            if let Some(pt) = resp.interact_pointer_pos() {
                self.timeline_drag_update(plot, segs, total, pt);
            }
            self.timeline_drag_commit(clip);
        } else if resp.clicked()
            && let Some(pt) = resp.interact_pointer_pos()
        {
            // 點片段選取並跳到起點（與右側窄版一致）；點空白／尺規跳轉。
            if let Some((seg, _)) = hit_seg(plot, segs, pt) {
                self.state.sel = vec![seg.id.clone()];
                self.anim_seek(seg.span.start);
            } else if pt.x >= plot.plot_left() {
                self.anim_seek(plot.t_of(pt.x).clamp(0.0, total));
            }
        }
    }

    fn timeline_cursor(&self, ui: &Ui, resp: &egui::Response, plot: &Plot, segs: &[Seg]) {
        if let Some(d) = &self.state.timeline_drag {
            ui.ctx().set_cursor_icon(match d.mode {
                TimelineDragMode::Duration => egui::CursorIcon::ResizeHorizontal,
                _ => egui::CursorIcon::Grabbing,
            });
            return;
        }
        if resp.hovered()
            && let Some(pt) = ui.input(|i| i.pointer.hover_pos())
            && let Some((_, right_edge)) = hit_seg(plot, segs, pt)
        {
            ui.ctx().set_cursor_icon(if right_edge {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::Grab
            });
        }
    }

    fn timeline_drag_begin(
        &mut self,
        plot: &Plot,
        segs: &[Seg],
        clip: &AnimClip,
        total: f64,
        pt: egui::Pos2,
    ) {
        let base = TimelineDrag {
            mode: TimelineDragMode::Scrub,
            clip_id: clip.id.clone(),
            id: String::new(),
            orig_duration: 0.0,
            orig_delay: 0.0,
            orig_start: 0.0,
            group_origin: 0.0,
            grab: 0.0,
            start_x: pt.x,
            cur_duration: 0.0,
            cur_delay: 0.0,
            blocked: false,
            is_sampled: false,
        };
        if plot.zoomed && plot.scroll_rect().contains(pt) {
            self.state.timeline_drag = Some(TimelineDrag {
                mode: TimelineDragMode::Pan,
                grab: self.state.timeline_scroll,
                ..base
            });
            return;
        }
        let playhead_x = plot.x_of(self.state.t);
        let on_ruler = pt.y < plot.rect.top() + RULER_H;
        if pt.x >= plot.plot_left() && (on_ruler || (pt.x - playhead_x).abs() <= 5.0) {
            self.anim_seek(plot.t_of(pt.x).clamp(0.0, total));
            self.state.timeline_drag = Some(base);
            return;
        }
        if let Some((seg, right_edge)) = hit_seg(plot, segs, pt) {
            self.state.sel = vec![seg.id.clone()];
            let duration = seg.span.duration();
            self.state.timeline_drag = Some(TimelineDrag {
                mode: if right_edge {
                    TimelineDragMode::Duration
                } else {
                    TimelineDragMode::Delay
                },
                id: seg.id.clone(),
                orig_duration: duration,
                orig_delay: seg.delay,
                orig_start: seg.span.start,
                group_origin: seg.group_origin,
                grab: plot.t_of(pt.x) - seg.span.start,
                cur_duration: duration,
                cur_delay: seg.delay,
                is_sampled: seg.is_sampled,
                ..base
            });
            return;
        }
        if pt.x >= plot.plot_left() {
            self.anim_seek(plot.t_of(pt.x).clamp(0.0, total));
            self.state.timeline_drag = Some(base);
        }
    }

    fn timeline_drag_update(&mut self, plot: &Plot, segs: &[Seg], total: f64, pt: egui::Pos2) {
        let Some(mut drag) = self.state.timeline_drag.clone() else {
            return;
        };
        match drag.mode {
            TimelineDragMode::Scrub => {
                self.anim_seek(plot.t_of(pt.x).clamp(0.0, total));
            }
            TimelineDragMode::Pan => {
                self.state.timeline_scroll =
                    drag.grab - (pt.x - drag.start_x) as f64 / plot.px_per_sec();
            }
            TimelineDragMode::Duration | TimelineDragMode::Delay => {
                let thresh = 8.0 / plot.px_per_sec();
                let mut edges: Vec<f64> = segs
                    .iter()
                    .filter(|s| s.id != drag.id)
                    .flat_map(|s| [s.span.start, s.span.end])
                    .collect();
                edges.push(drag.group_origin);
                if drag.mode == TimelineDragMode::Duration {
                    let end = snap_time(plot.t_of(pt.x), &edges, thresh);
                    drag.cur_duration = (end - drag.orig_start).max(0.1);
                } else {
                    let want = plot.t_of(pt.x) - drag.grab;
                    drag.blocked = want < drag.group_origin - 1e-9;
                    let start = snap_time(want, &edges, thresh);
                    drag.cur_delay = (start - drag.group_origin).max(0.0);
                    if drag.blocked {
                        drag.cur_delay = 0.0;
                    }
                }
            }
        }
        self.state.timeline_drag = Some(drag);
    }

    /// 放開才送一筆 Command：一次拖曳一個復原步驟。
    fn timeline_drag_commit(&mut self, clip: &AnimClip) {
        let Some(drag) = self.state.timeline_drag.take() else {
            return;
        };
        if drag.clip_id != clip.id {
            return;
        }
        let changed = match drag.mode {
            TimelineDragMode::Duration => {
                (drag.cur_duration - drag.orig_duration).abs() > 1e-9
            }
            TimelineDragMode::Delay => (drag.cur_delay - drag.orig_delay).abs() > 1e-9,
            _ => false,
        };
        if changed {
            let planned = ops::action_edit(
                self.doc(),
                ops::ActionEdit {
                    clip_id: &clip.id,
                    action_id: &drag.id,
                    name: None,
                    targets: None,
                    motion: None,
                    frame: None,
                    duration: (drag.mode == TimelineDragMode::Duration)
                        .then_some(drag.cur_duration),
                    start: None,
                    delay: (drag.mode == TimelineDragMode::Delay)
                        .then_some(drag.cur_delay),
                    easing: None,
                    reversed: None,
                    disabled: None,
                },
            );
            let ok = planned.is_ok();
            self.anim_run(planned);
            if ok {
                self.exits.push(AnimExit::ClampAnimTime {
                    clip_id: clip.id.clone(),
                });
            }
        }
        if drag.blocked {
            // 彈回組原點要講清楚為什麼，順序調整入口在右側面板。
            let msg = self.tr("panel.anim.timeline_cross_group").to_owned();
            self.queue_set_err(msg);
        }
    }

    fn draw_timeline(
        &self,
        ui: &Ui,
        plot: &Plot,
        segs: &[Seg],
        lanes: &[String],
        scale_total: f64,
        drag: Option<&TimelineDrag>,
    ) {
        let p = ui.painter_at(plot.rect);
        p.rect_filled(plot.rect, 3.0, Color32::from_gray(0xF4));
        self.draw_ruler(&p, plot, scale_total);
        self.draw_lanes(&p, plot, segs, lanes, drag);
        // 播放列
        let x = plot.x_of(self.state.t);
        if x >= plot.plot_left() && x <= plot.rect.right() {
            p.line_segment(
                [
                    egui::pos2(x, plot.rect.top()),
                    egui::pos2(x, plot.rect.bottom()),
                ],
                egui::Stroke::new(1.5, Color32::from_rgb(0xD9, 0x3A, 0x2B)),
            );
            p.circle_filled(
                egui::pos2(x, plot.rect.top() + RULER_H / 2.0),
                5.0,
                Color32::from_rgb(0xD9, 0x3A, 0x2B),
            );
        }
        if plot.zoomed {
            let track = plot.scroll_rect();
            p.rect_filled(track, 4.0, Color32::from_gray(0xDD));
            let frac = (plot.visible / scale_total).clamp(0.02, 1.0) as f32;
            let start = (plot.scroll / scale_total) as f32;
            let thumb = egui::Rect::from_min_max(
                egui::pos2(
                    track.left() + start * track.width(),
                    track.top() + 1.0,
                ),
                egui::pos2(
                    track.left() + (start + frac) * track.width(),
                    track.bottom() - 1.0,
                ),
            );
            p.rect_filled(thumb, 4.0, Color32::from_gray(0xAA));
        }
        if let Some(d) = drag {
            self.draw_drag_label(ui, &p, plot, d);
        }
    }

    fn draw_ruler(&self, p: &egui::Painter, plot: &Plot, scale_total: f64) {
        let steps = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0];
        let step = steps
            .iter()
            .copied()
            .find(|s| s * plot.px_per_sec() >= 52.0)
            .unwrap_or(60.0);
        let mut t = (plot.scroll / step).floor() * step;
        while t <= plot.scroll + plot.visible + 1e-9 && t <= scale_total + 1e-9 {
            let x = plot.x_of(t);
            if x >= plot.plot_left() {
                p.line_segment(
                    [
                        egui::pos2(x, plot.rect.top() + RULER_H - 6.0),
                        egui::pos2(x, plot.rect.bottom()),
                    ],
                    egui::Stroke::new(1.0, Color32::from_gray(0xDD)),
                );
                let label = if step < 1.0 {
                    format!("{t:.1}")
                } else {
                    format!("{t:.0}")
                };
                p.text(
                    egui::pos2(x + 3.0, plot.rect.top() + 3.0),
                    egui::Align2::LEFT_TOP,
                    label,
                    egui::FontId::proportional(10.0),
                    LIGHT_CAD.muted,
                );
            }
            t += step;
        }
        p.line_segment(
            [
                egui::pos2(plot.plot_left(), plot.rect.top() + RULER_H),
                egui::pos2(plot.rect.right(), plot.rect.top() + RULER_H),
            ],
            egui::Stroke::new(1.0, Color32::from_gray(0xCC)),
        );
    }

    fn draw_lanes(
        &self,
        p: &egui::Painter,
        plot: &Plot,
        segs: &[Seg],
        lanes: &[String],
        drag: Option<&TimelineDrag>,
    ) {
        for (i, label) in lanes.iter().enumerate() {
            let y = plot.lane_y(i);
            if i % 2 == 1 {
                p.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(plot.rect.left(), y),
                        egui::pos2(plot.rect.right(), y + plot.lane_h),
                    ),
                    0.0,
                    Color32::from_gray(0xEC),
                );
            }
            let label_rect = egui::Rect::from_min_max(
                egui::pos2(plot.rect.left() + 4.0, y),
                egui::pos2(plot.plot_left() - 4.0, y + plot.lane_h),
            );
            p.with_clip_rect(label_rect).text(
                egui::pos2(label_rect.left(), y + plot.lane_h / 2.0),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(11.0),
                LIGHT_CAD.muted,
            );
        }
        p.line_segment(
            [
                egui::pos2(plot.plot_left(), plot.rect.top()),
                egui::pos2(plot.plot_left(), plot.rect.bottom()),
            ],
            egui::Stroke::new(1.0, Color32::from_gray(0xCC)),
        );
        for seg in segs {
            self.draw_seg(p, plot, seg, drag);
        }
        // 跨組被擋時標出組原點，彈回位置看得見。
        if let Some(d) = drag.filter(|d| d.blocked) {
            let x = plot.x_of(d.group_origin);
            let mut y = plot.rect.top() + RULER_H;
            while y < plot.rect.bottom() {
                p.line_segment(
                    [egui::pos2(x, y), egui::pos2(x, (y + 5.0).min(plot.rect.bottom()))],
                    egui::Stroke::new(1.5, Color32::from_rgb(0xB4, 0x53, 0x09)),
                );
                y += 9.0;
            }
        }
    }

    fn draw_seg(
        &self,
        p: &egui::Painter,
        plot: &Plot,
        seg: &Seg,
        drag: Option<&TimelineDrag>,
    ) {
        let bar = plot.bar(seg);
        if bar.right() < plot.plot_left() || bar.left() > plot.rect.right() {
            return;
        }
        let selected = self.state.sel.contains(&seg.id);
        let dragging = drag.is_some_and(|d| d.id == seg.id);
        let fill = if seg.is_group {
            Color32::from_rgb(0xC7, 0xD2, 0xFE)
        } else if selected {
            Color32::from_rgb(0x25, 0x63, 0xEB)
        } else if seg.is_sampled {
            Color32::from_rgb(0xFD, 0xD6, 0x8A)
        } else {
            Color32::from_rgb(0x93, 0xC5, 0xFD)
        };
        p.rect_filled(bar, 3.0, fill);
        if seg.is_sampled {
            // 斜紋標示取樣資料，與一般動作一眼分開。
            let clip = p.with_clip_rect(bar);
            let mut x = bar.left() - bar.height();
            while x < bar.right() {
                clip.line_segment(
                    [
                        egui::pos2(x, bar.bottom()),
                        egui::pos2(x + bar.height(), bar.top()),
                    ],
                    egui::Stroke::new(1.0, Color32::from_rgb(0xD9, 0x77, 0x06)),
                );
                x += 7.0;
            }
        }
        if dragging || seg.is_group {
            p.rect_stroke(
                bar,
                egui::CornerRadius::same(3),
                egui::Stroke::new(
                    if dragging { 2.0 } else { 1.0 },
                    if dragging {
                        Color32::from_rgb(0xD9, 0x3A, 0x2B)
                    } else {
                        Color32::from_rgb(0x63, 0x66, 0xF1)
                    },
                ),
                egui::StrokeKind::Inside,
            );
        }
        if !seg.is_group && bar.width() > 14.0 {
            // 右緣把手：拖這裡改時長。
            let grip = egui::Rect::from_min_max(
                egui::pos2(bar.right() - 5.0, bar.top() + 2.0),
                egui::pos2(bar.right() - 1.0, bar.bottom() - 2.0),
            );
            p.rect_filled(grip, 2.0, Color32::from_black_alpha(70));
        }
        if bar.width() > 44.0 {
            let mut label = if seg.name.is_empty() {
                self.tr(seg.kind).to_owned()
            } else {
                seg.name.clone()
            };
            if seg.is_sampled && bar.width() > 120.0 {
                label = format!("{label}（{}）", self.tr("panel.anim.kind_sampled"));
            }
            label = format!("{label} {:.1}s", seg.span.duration());
            if seg.stale {
                label = format!("⚠ {} {label}", self.tr("panel.anim.physics_stale_short"));
            }
            let color = if selected && !seg.is_group {
                Color32::WHITE
            } else {
                Color32::from_gray(0x1F)
            };
            p.with_clip_rect(bar.shrink(3.0)).text(
                egui::pos2(bar.left() + 5.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(11.0),
                color,
            );
        }
    }

    /// 拖曳中在指標旁顯示秒數；物理烘焙加註拉伸取樣。
    fn draw_drag_label(
        &self,
        ui: &Ui,
        p: &egui::Painter,
        plot: &Plot,
        drag: &TimelineDrag,
    ) {
        let text = match drag.mode {
            TimelineDragMode::Duration => {
                let mut s = self.tr_args(
                    "panel.anim.timeline_drag_duration",
                    &[("sec", &format!("{:.1}", drag.cur_duration))],
                );
                if drag.is_sampled {
                    s = format!("{s}\n{}", self.tr("panel.anim.timeline_sampled"));
                }
                s
            }
            TimelineDragMode::Delay => self.tr_args(
                "panel.anim.timeline_drag_start",
                &[
                    ("sec", &format!("{:.1}", drag.group_origin + drag.cur_delay)),
                    ("delay", &format!("{:.1}", drag.cur_delay)),
                ],
            ),
            _ => return,
        };
        let Some(pt) = ui.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let w = text
            .lines()
            .map(|l| l.chars().count() as f32 * 11.0 + 16.0)
            .fold(80.0f32, f32::max);
        let h = if text.contains('\n') { 36.0 } else { 22.0 };
        let x = (pt.x + 14.0).min(plot.rect.right() - w - 4.0);
        let y = (pt.y - h - 10.0).max(plot.rect.top() + 2.0);
        let box_rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
        p.rect_filled(box_rect, 4.0, Color32::WHITE);
        p.rect_stroke(
            box_rect,
            egui::CornerRadius::same(4),
            egui::Stroke::new(1.0, Color32::from_gray(0xAA)),
            egui::StrokeKind::Inside,
        );
        p.text(
            egui::pos2(x + 8.0, y + h / 2.0),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(11.5),
            Color32::from_gray(0x1F),
        );
    }
}

/// 指標命中的片段（後畫的在上層）與是否在右緣把手區。
fn hit_seg<'a>(plot: &Plot, segs: &'a [Seg], pt: egui::Pos2) -> Option<(&'a Seg, bool)> {
    if pt.x < plot.plot_left() || pt.y < plot.rect.top() + RULER_H {
        return None;
    }
    for seg in segs.iter().rev() {
        let bar = plot.bar(seg);
        if bar.contains(pt) {
            let edge_w = if bar.width() < 24.0 { bar.width() / 2.0 } else { 7.0 };
            let right_edge = !seg.is_group && pt.x >= bar.right() - edge_w;
            return Some((seg, right_edge));
        }
    }
    None
}
