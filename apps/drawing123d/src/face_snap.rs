//! 點面時的特徵點吸附（0.24.1）：打孔、共用孔與面貼齊共用。
//!
//! 游標靠近面的角點（邊與邊相交處）、面中心、邊中點或圓心時，點擊位置會吸到那個點，
//! 並在畫面上畫出標記與文字，讓使用者看得出吸到什麼。遠離這些點時維持原本射線命中的位置，
//! 不影響隨手打孔。吸附點的計算在 `viewport::facesnap`（純邏輯，有單元測試）。

use crate::App;
use eframe::egui::{self, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};
use glam::Vec3;
use viewport::facesnap::{FaceSnapKind, FaceSnapPoint, face_snap_points, nearest_face_snap, sketch_snap_points};
use viewport::subpick::pick_scene_solid;
use viewport::PickHit;
use viewport_gpu::PointMarker;

/// 吸附半徑（畫面像素）。比一般拾取寬一些，讓使用者不必精準對準。
const SNAP_RADIUS_PX: f32 = 16.0;

fn kind_color(kind: FaceSnapKind) -> [f32; 4] {
    match kind {
        FaceSnapKind::Corner => [1.0, 0.35, 0.10, 1.0],
        FaceSnapKind::Center => [0.10, 0.80, 0.30, 1.0],
        FaceSnapKind::ArcCenter => [0.85, 0.20, 0.95, 1.0],
        FaceSnapKind::Midpoint => [0.05, 0.75, 0.95, 1.0],
        FaceSnapKind::Crossing => [0.95, 0.10, 0.30, 1.0],
    }
}

fn kind_key(kind: FaceSnapKind) -> &'static str {
    match kind {
        FaceSnapKind::Corner => "panel.face_snap.corner",
        FaceSnapKind::Center => "panel.face_snap.center",
        FaceSnapKind::ArcCenter => "panel.face_snap.arc_center",
        FaceSnapKind::Midpoint => "panel.face_snap.midpoint",
        FaceSnapKind::Crossing => "panel.face_snap.crossing",
    }
}

impl App {
    /// 目前會顯示面吸附標記的工具：打孔、共用孔、面貼齊。
    pub(crate) fn face_snap_tool_active(&self) -> bool {
        self.holes.armed || self.shared.armed || matches!(self.arrange, Some(crate::arrange_ctrl::Arrange::Snap { .. }))
    }

    /// 命中面上離游標最近的吸附點；非平面或附近沒有特徵點回 `None`。
    pub(crate) fn face_snap_for_hit(&self, hit: &PickHit, x: f32, y: f32, w: f32, h: f32) -> Option<FaceSnapPoint> {
        if !hit.planar {
            return None;
        }
        let targets = self.collect_solid_pick_targets_fallback(true);
        let t = targets.iter().find(|t| t.solid_id == hit.solid_id && t.top_id == hit.top_id)?;
        let mut pts = face_snap_points(t.mesh, hit.face_index, t.model);
        // 面上的草圖線條（矩形、對角線等）不是實體的邊，另外算它們的交叉點、端點與中點
        let tol = ((hit.face_max - hit.face_min).length() * 1e-4).max(1e-3);
        for sk in self.session.doc.sketches_display_at(false, self.explode_percent()) {
            pts.extend(sketch_snap_points(&sk.node.entities, sk.world, hit.face_center, hit.normal, tol * 2.0));
        }
        nearest_face_snap(&pts, &self.camera, w, h, [x, y], SNAP_RADIUS_PX)
    }

    /// 命中點換成最近的吸附點（沒有就維持原點）。打孔與共用孔點擊時使用。
    pub(crate) fn snap_hit_to_face(&self, mut hit: PickHit, x: f32, y: f32, w: f32, h: f32) -> PickHit {
        if let Some(s) = self.face_snap_for_hit(&hit, x, y, w, h) {
            hit.point = s.point;
        }
        hit
    }

    /// 打孔／共用孔待挖時游標移動：更新吸附標記，並讓游標下的面亮起。
    pub(crate) fn face_snap_hover_update(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let hit = {
            let targets = self.collect_solid_pick_targets_fallback(true);
            pick_scene_solid(orig, dir, &targets)
        };
        self.hovered_top_id = None;
        match hit {
            Some(hit) => {
                self.face_snap_hover = self.face_snap_for_hit(&hit, x, y, w, h);
                self.hover_sub = Some(crate::HoverSub::Face { solid_id: hit.solid_id, face: hit.face_index });
            }
            None => {
                self.face_snap_hover = None;
                self.hover_sub = None;
            }
        }
    }

    /// 懸停中的吸附標記（加進 3D 疊圖）。
    pub(crate) fn face_snap_marker(&self) -> Option<PointMarker> {
        if !self.face_snap_tool_active() {
            return None;
        }
        let s = self.face_snap_hover?;
        Some(PointMarker { pos: s.point, color: kind_color(s.kind), size_px: 14.0, depth_test: false })
    }

    /// 在標記旁寫出吸附種類。畫在 egui 圖層上，`rect` 是視口範圍。
    pub(crate) fn draw_face_snap_label(&self, ui: &Ui, rect: Rect) {
        if !self.face_snap_tool_active() {
            return;
        }
        let Some(s) = self.face_snap_hover else { return };
        let Some(p) = self.camera.world_to_screen(s.point, rect.width(), rect.height()) else { return };
        let anchor = rect.min + vec2(p[0], p[1]);
        let c = kind_color(s.kind);
        let color = Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        let painter = ui.painter();
        painter.circle_stroke(anchor, 9.0, Stroke::new(2.0, color));
        let text = self.i18n.t(kind_key(s.kind)).to_owned();
        let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
        let pos = pos2(anchor.x + 14.0, anchor.y - 8.0 - galley.size().y);
        let bg = Rect::from_min_size(pos, galley.size()).expand2(vec2(5.0, 2.0));
        painter.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
        painter.rect_stroke(bg, 4.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
        painter.galley(pos, galley, Color32::WHITE);
    }
}
