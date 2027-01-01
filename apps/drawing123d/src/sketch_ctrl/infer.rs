//! 畫圖時的推斷線與方向鎖定：決定從哪些點、往哪些方向拉線，貼上去的計算在 `geom::sketch::infer`。

use super::{SketchSession, SketchTool};
use geom::SketchEntity;
use geom::sketch::infer::{InferKind, InferLine, infer, same_dir};
use geom::sketch::{dist2, nearest_entity, sub2};
use geom::sketch::SketchSnapKind;
use glam::{DMat4, DVec3, Vec3};
use i18n::I18n;
use viewport::subpick::SketchSnapHit;
use viewport_egui::{DimOverlay, ThickLineSegment};

/// 最多記住幾個碰過的點，再多畫面上到處都是線。
const KEEP: usize = 3;

/// 鎖定的方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirLock {
    /// 世界座標的 X、Y、Z 軸（0、1、2）。
    Axis(u8),
    /// 和最後碰過的線平行。
    Parallel,
    Perpendicular,
}

/// 推斷線的狀態；除了輔助線，其餘只在建築CAD模式啟用。
#[derive(Default)]
pub(crate) struct InferState {
    on: bool,
    lock: Option<DirLock>,
    /// 按住 Shift 時鎖住的那條線。
    held: Option<InferLine>,
    /// 落在這個平面上的輔助線，兩種模式都能吸。
    guides: Vec<InferLine>,
    /// 草圖平面裡的座標軸方向。
    axes: Vec<([f64; 2], InferKind)>,
    /// 碰過的點，新的在後面。
    seen: Vec<[f64; 2]>,
    /// 最後碰過的直線方向。
    along: Option<[f64; 2]>,
    /// 目前貼著的線。
    lines: Vec<InferLine>,
}

/// 草圖平面裡看得到的座標軸；斜的平面不足兩條時補上草圖自己的橫向與縱向。
fn plane_axes(world: DMat4) -> Vec<([f64; 2], InferKind)> {
    let inv = world.inverse();
    let mut out: Vec<([f64; 2], InferKind)> = Vec::new();
    for (k, axis) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
        let d = inv.transform_vector3(axis).normalize_or_zero();
        if d != DVec3::ZERO && d.z.abs() < 1e-4 {
            out.push(([d.x, d.y], InferKind::Axis(k as u8)));
        }
    }
    for d in [[1.0, 0.0], [0.0, 1.0]] {
        if out.len() < 2 && !out.iter().any(|(o, _)| same_dir(*o, d)) {
            out.push((d, InferKind::Plane));
        }
    }
    out
}

/// 落在草圖平面上的輔助線；斜穿過平面的不算。
fn flat_line(inv: DMat4, (p, dir): &([f64; 3], [f64; 3])) -> Option<InferLine> {
    let (p, d) = (inv.transform_point3(DVec3::from_array(*p)), inv.transform_vector3(DVec3::from_array(*dir)));
    let d = d.try_normalize()?;
    (p.z.abs() < 1e-2 && d.z.abs() < 1e-4).then(|| InferLine { from: [p.x, p.y], dir: [d.x, d.y], kind: InferKind::Construct })
}

fn unit(v: [f64; 2]) -> Option<[f64; 2]> {
    let len = v[0].hypot(v[1]);
    (len > 1e-6).then(|| [v[0] / len, v[1] / len])
}

/// 會放點的繪圖工具；選取與編修工具不推斷。
fn draws(tool: SketchTool) -> bool {
    use SketchTool as T;
    matches!(tool, T::Rect | T::Circle | T::Polyline | T::Arc3 | T::ArcCenter | T::Polygon | T::Ellipse | T::Spline)
}

fn color(kind: InferKind) -> [f32; 4] {
    match kind {
        InferKind::Axis(0) => [0.86, 0.15, 0.15, 0.95],
        InferKind::Axis(1) => [0.09, 0.60, 0.25, 0.95],
        InferKind::Axis(_) => [0.15, 0.39, 0.92, 0.95],
        InferKind::Plane => [0.35, 0.40, 0.47, 0.9],
        InferKind::Parallel | InferKind::Perpendicular => [0.80, 0.20, 0.70, 0.95],
        InferKind::Square => [0.90, 0.50, 0.05, 0.95],
        InferKind::Construct => [0.42, 0.36, 0.62, 0.95],
    }
}

fn label(kind: InferKind, i18n: &I18n) -> &str {
    i18n.t(match kind {
        InferKind::Axis(0) => "panel.sketch.infer.x",
        InferKind::Axis(1) => "panel.sketch.infer.y",
        InferKind::Axis(_) => "panel.sketch.infer.z",
        InferKind::Plane => "panel.sketch.infer.plane",
        InferKind::Parallel => "panel.sketch.infer.parallel",
        InferKind::Perpendicular => "panel.sketch.infer.perpendicular",
        InferKind::Square => "panel.sketch.infer.square",
        InferKind::Construct => "tool.construct.label",
    })
}

impl SketchSession {
    /// 下一點從哪裡量：聚合線是前一點，其他是第一點。
    fn infer_anchor(&self) -> Option<[f64; 2]> {
        match self.tool {
            SketchTool::Polyline | SketchTool::Spline | SketchTool::Arc3 => self.draft_pts.last(),
            _ => self.draft_pts.first(),
        }
        .copied()
    }

    /// 每幀更新：`on` 是建築CAD模式，`hold` 是按著 Shift，`guides` 是文件裡的輔助線（點與方向）。
    pub(crate) fn infer_setup(&mut self, on: bool, hold: bool, world: DMat4, guides: &[([f64; 3], [f64; 3])]) {
        let st = &mut self.infer;
        st.on = on;
        st.axes = if on { plane_axes(world) } else { Vec::new() };
        let inv = world.inverse();
        st.guides = guides.iter().filter_map(|g| flat_line(inv, g)).collect();
        if !on {
            st.lock = None;
        }
        st.held = if on && hold { st.held.or(st.lines.first().copied()) } else { None };
    }

    pub(super) fn infer_hide(&mut self) {
        self.infer.lines.clear();
    }

    /// 可以鎖定的方向；不在畫圖、或矩形這種兩個方向一起長的工具沒有。
    pub(crate) fn lockable(&self) -> Vec<DirLock> {
        if !self.infer.on || !draws(self.tool) || self.tool == SketchTool::Rect {
            return Vec::new();
        }
        let axis = |(_, k): &([f64; 2], InferKind)| if let InferKind::Axis(a) = k { Some(DirLock::Axis(*a)) } else { None };
        let mut out: Vec<DirLock> = self.infer.axes.iter().filter_map(axis).collect();
        if self.infer.along.is_some() {
            out.extend([DirLock::Parallel, DirLock::Perpendicular]);
        }
        out
    }

    pub(crate) fn dir_lock(&self) -> Option<DirLock> {
        self.infer.lock
    }

    /// 鎖定方向，再按一次放開。這張草圖沒有那個方向時回 `false`。
    pub(crate) fn toggle_lock(&mut self, lock: DirLock) -> bool {
        if !self.lockable().contains(&lock) {
            return false;
        }
        self.infer.lock = (self.infer.lock != Some(lock)).then_some(lock);
        true
    }

    /// 平行、垂直、放開輪流切換（下方向鍵）。
    pub(crate) fn cycle_lock(&mut self) -> bool {
        match self.infer.lock {
            Some(DirLock::Parallel) => self.toggle_lock(DirLock::Perpendicular),
            Some(DirLock::Perpendicular) => self.toggle_lock(DirLock::Perpendicular),
            _ => self.toggle_lock(DirLock::Parallel),
        }
    }

    /// 放下一點：鎖定只管一段，和 SketchUp 相同；這一點之後也能拿來對齊。
    pub(super) fn infer_placed(&mut self, p: [f64; 2]) {
        if !draws(self.tool) {
            return;
        }
        if self.infer_anchor().is_some() {
            self.infer.lock = None;
            self.infer.held = None;
        }
        self.remember(p);
    }

    pub(super) fn infer_reset(&mut self) {
        let st = &mut self.infer;
        st.lock = None;
        st.held = None;
        st.seen.clear();
        st.along = None;
        st.lines.clear();
    }

    fn locked_line(&self, from: [f64; 2]) -> Option<InferLine> {
        let along = self.infer.along;
        let (dir, kind) = match self.infer.lock? {
            DirLock::Axis(a) => *self.infer.axes.iter().find(|(_, k)| *k == InferKind::Axis(a))?,
            DirLock::Parallel => (along?, InferKind::Parallel),
            DirLock::Perpendicular => along.map(|d| ([-d[1], d[0]], InferKind::Perpendicular))?,
        };
        Some(InferLine { from, dir, kind })
    }

    /// 值得拉的線，重要的在前。
    fn candidates(&self, anchor: Option<[f64; 2]>) -> Vec<InferLine> {
        let st = &self.infer;
        let mut out = st.guides.clone();
        if !st.on {
            return out;
        }
        let rect = self.tool == SketchTool::Rect;
        if let Some(from) = anchor {
            if rect {
                // 矩形沿軸會變成一條線，改成提示正方形
                let h = std::f64::consts::FRAC_1_SQRT_2;
                out.extend([[h, h], [h, -h]].map(|dir| InferLine { from, dir, kind: InferKind::Square }));
            } else {
                out.extend(st.axes.iter().map(|&(dir, kind)| InferLine { from, dir, kind }));
                let last = (self.tool == SketchTool::Polyline && self.draft_pts.len() >= 2)
                    .then(|| unit(sub2(from, self.draft_pts[self.draft_pts.len() - 2])))
                    .flatten();
                for d in last.into_iter().chain(st.along) {
                    for (dir, kind) in [(d, InferKind::Parallel), ([-d[1], d[0]], InferKind::Perpendicular)] {
                        if !out.iter().any(|l| l.from == from && same_dir(l.dir, dir)) {
                            out.push(InferLine { from, dir, kind });
                        }
                    }
                }
            }
        }
        let first = self.draft_pts.first().filter(|_| !rect);
        let others = first.into_iter().chain(st.seen.iter().rev()).copied().filter(|p| anchor != Some(*p));
        for from in others {
            out.extend(st.axes.iter().map(|&(dir, kind)| InferLine { from, dir, kind }));
        }
        out
    }

    /// 在原本的吸附結果上加推斷線；游標碰到點時仍以點為準，鎖定方向時才取它在線上的位置。
    pub(super) fn infer_hover(
        &mut self,
        hit: SketchSnapHit,
        raw: [f64; 2],
        world: DMat4,
        entities: &[SketchEntity],
        world_per_px: f32,
    ) -> SketchSnapHit {
        self.infer.lines.clear();
        if !draws(self.tool) || (!self.infer.on && self.infer.guides.is_empty()) {
            return hit;
        }
        let tol = f64::from(world_per_px) * 9.0;
        let place = |p: [f64; 2], kind| SketchSnapHit {
            local: p,
            world: world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3(),
            kind,
        };
        let edge = nearest_entity(entities, raw, tol);
        if let Some(SketchEntity::Line { a, b, .. }) = edge {
            self.infer.along = unit(sub2(*b, *a)).or(self.infer.along);
        }
        let on_point = matches!(hit.kind, SketchSnapKind::End | SketchSnapKind::Mid | SketchSnapKind::Center);
        let anchor = self.infer_anchor();
        if let Some(first) = self.draft_pts.first().filter(|p| dist2(**p, raw) <= tol)
            && self.tool == SketchTool::Polyline
            && self.draft_pts.len() >= 3
        {
            return place(*first, SketchSnapKind::End);
        }
        let locked = self.infer.held.or_else(|| self.locked_line(anchor?));
        if let Some(line) = locked {
            self.infer.lines = vec![line];
            let crossing = edge.filter(|_| !on_point).and_then(|e| line.crossing(e, raw, tol * 2.0));
            let p = match crossing {
                Some(p) => p,
                None if on_point => line.nearest(hit.local),
                None => line.nearest_stepped(raw, self.grid_step_mm, tol),
            };
            return place(p, if crossing.is_some() { SketchSnapKind::Edge } else { SketchSnapKind::Free });
        }
        if on_point {
            self.remember(hit.local);
            return hit;
        }
        let Some(mut found) = infer(&self.candidates(anchor), raw, tol, self.grid_step_mm) else { return hit };
        let mut kind = SketchSnapKind::Free;
        if let (Some(e), [line]) = (edge, found.lines.as_slice()) {
            // 貼著別的線時，取推斷線和它的交點；沒有交點就照原本貼在線上
            let Some(p) = line.crossing(e, raw, tol) else { return hit };
            found.p = p;
            kind = SketchSnapKind::Edge;
        }
        self.infer.lines = found.lines;
        place(found.p, kind)
    }

    fn remember(&mut self, p: [f64; 2]) {
        let seen = &mut self.infer.seen;
        seen.retain(|q| dist2(*q, p) > 1e-6);
        seen.push(p);
        if seen.len() > KEEP {
            seen.remove(0);
        }
    }

    /// 畫出目前貼著的推斷線：從拉線的點畫到落點，旁邊寫是哪一種。
    pub(super) fn preview_infer(
        &self,
        cur: [f64; 2],
        to_w: &impl Fn([f64; 2]) -> Vec3,
        lines: &mut Vec<ThickLineSegment>,
        dims: &mut Vec<DimOverlay>,
        i18n: &I18n,
    ) {
        for l in &self.infer.lines {
            dashed(to_w(l.from), to_w(cur), color(l.kind), lines);
        }
        if !self.infer.lines.is_empty() {
            let text: Vec<&str> = self.infer.lines.iter().map(|l| label(l.kind, i18n)).collect();
            let at = to_w(cur);
            dims.push(DimOverlay { from: at, to: at, anchor: at, text: text.join("＋") });
        }
    }
}

/// 虛線，固定分成十幾段，拉遠拉近看起來一樣。
fn dashed(a: Vec3, b: Vec3, color: [f32; 4], lines: &mut Vec<ThickLineSegment>) {
    const DASHES: u32 = 14;
    for i in 0..DASHES {
        let t = |k: f32| a.lerp(b, (i as f32 + k) / DASHES as f32);
        lines.push(ThickLineSegment { a: t(0.0), b: t(0.55), color, width_px: 1.8, depth_test: false });
    }
}

/// 工具條上的方向鎖定鈕，給沒有鍵盤的觸控裝置；滑鼠移上顯示方向鍵。
pub(super) fn lock_buttons(ss: &mut SketchSession, ui: &mut egui::Ui, i18n: &I18n) {
    let locks = ss.lockable();
    if locks.is_empty() {
        return;
    }
    ui.separator();
    for lock in locks {
        let (key, arrow, kind) = match lock {
            DirLock::Axis(0) => ("panel.sketch.lock.x", "→", InferKind::Axis(0)),
            DirLock::Axis(1) => ("panel.sketch.lock.y", "←", InferKind::Axis(1)),
            DirLock::Axis(_) => ("panel.sketch.lock.z", "↑", InferKind::Axis(2)),
            DirLock::Parallel => ("panel.sketch.lock.parallel", "↓", InferKind::Parallel),
            DirLock::Perpendicular => ("panel.sketch.lock.perpendicular", "↓", InferKind::Perpendicular),
        };
        let [r, g, b, _] = color(kind).map(|c| (c * 255.0) as u8);
        let text = egui::RichText::new(i18n.t(key)).size(13.0).strong().color(egui::Color32::from_rgb(r, g, b));
        let button = egui::Button::selectable(ss.dir_lock() == Some(lock), text).min_size(egui::vec2(34.0, 28.0));
        if ui.add(button).on_hover_text(i18n.t_args("panel.sketch.lock.tip", &[("key", arrow)])).clicked() {
            ss.toggle_lock(lock);
        }
    }
}

#[cfg(test)]
#[path = "infer_tests.rs"]
mod tests;
