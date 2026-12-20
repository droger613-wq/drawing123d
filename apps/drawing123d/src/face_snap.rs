//! 點面時的特徵點吸附（0.24.1）：打孔、共用孔與面貼齊共用。
//!
//! 游標靠近面的角點（邊與邊相交處）、面中心、邊中點或圓心時，點擊位置會吸到那個點，
//! 並在畫面上畫出標記與文字，讓使用者看得出吸到什麼。遠離這些點時維持原本射線命中的位置，
//! 不影響隨手打孔。吸附點的計算在 `viewport::facesnap`（純邏輯，有單元測試）。

use crate::anim_ctrl::AnimState;
use crate::App;
use doc::Doc;
use eframe::egui::{self, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};
use geom::DisplayMesh;
use glam::Vec3;
use std::collections::HashMap;
use viewport::Camera;
use viewport::facesnap::{FaceSnapKind, FaceSnapPoint, face_snap_points, nearest_face_snap, plane_snap_points, sketch_snap_points};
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

/// 命中面上離游標最近的吸附點；非平面或附近沒有特徵點回 `None`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn face_snap_for_hit(
    doc: &Doc,
    anim: &AnimState,
    explode: f64,
    meshes: &HashMap<String, DisplayMesh>,
    last_mesh_key: &HashMap<String, String>,
    camera: &Camera,
    hit: &PickHit,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Option<FaceSnapPoint> {
    if !hit.planar {
        return None;
    }
    let targets = crate::app::display::solid_pick_targets_fallback(doc, anim, explode, meshes, last_mesh_key);
    let t = targets.iter().find(|t| t.solid_id == hit.solid_id && t.top_id == hit.top_id)?;
    let mut pts = face_snap_points(t.mesh, hit.face_index, t.model);
    // 面上的草圖線條（矩形、對角線等）不是實體的邊，另外算它們的交叉點、端點與中點
    let tol = ((hit.face_max - hit.face_min).length() * 1e-4).max(1e-3);
    for sk in crate::anim_ctrl::display_sketches(doc, anim, explode) {
        pts.extend(sketch_snap_points(&sk.node.entities, sk.world, hit.face_center, hit.normal, tol * 2.0));
    }
    nearest_face_snap(&pts, camera, w, h, [x, y], SNAP_RADIUS_PX)
}

impl App {
    /// 需要在游標移動時算面吸附點的工具：打孔、共用孔、文字定位（待定位與面板開啟中）、草圖待選面。
    pub(crate) fn face_snap_hover_wanted(&self) -> bool {
        self.holes_armed()
            || self.shared_armed()
            || matches!(self.input.armed, Some(crate::input::Armed::Text | crate::input::Armed::SketchPlane(_)))
            || matches!(self.feature_session.as_ref().map(|f| &f.kind), Some(crate::feature_ctrl::FeatureKind::TextExtrude { .. }))
    }

    /// 目前會顯示面吸附標記的工具：打孔、共用孔、文字、草圖待選面、面貼齊。
    pub(crate) fn face_snap_tool_active(&self) -> bool {
        self.face_snap_hover_wanted()
            || matches!(self.arrange, Some(crate::arrange_ctrl::Arrange::Snap { .. }))
            || self.gizmo.drag.as_ref().is_some_and(|d| {
                use viewport::gizmo::GizmoHandle as H;
                matches!(d.handle, H::Pivot | H::Move(_) | H::Plane(_))
            })
    }

    /// 移動 Gizmo 拖拉用的特徵點：被拖物體自己的（實體端點與直線邊中點、草圖線端點與中點），
    /// 以及其他物體的（其他實體端點與直線邊中點、其他草圖線的交叉點、端點、線中點、圓心）。
    pub(crate) fn gizmo_snap_sets(&self, ids: &[String]) -> (Vec<Vec3>, Vec<FaceSnapPoint>) {
        let dragged = |id: &str| ids.iter().any(|i| i == id);
        let mut src: Vec<Vec3> = Vec::new();
        let mut dst: Vec<FaceSnapPoint> = Vec::new();
        for t in self.collect_solid_pick_targets() {
            let verts = viewport::subpick::solid_vertices(t.mesh, t.model);
            let mids = viewport::subpick::solid_edge_midpoints(t.mesh, t.model);
            if dragged(t.top_id) {
                src.extend(verts);
                src.extend(mids);
            } else {
                dst.extend(verts.into_iter().map(|point| FaceSnapPoint { kind: FaceSnapKind::Corner, point }));
                dst.extend(mids.into_iter().map(|point| FaceSnapPoint { kind: FaceSnapKind::Midpoint, point }));
            }
        }
        for sk in crate::anim_ctrl::display_sketches(self.doc(), &self.anim, self.explode_percent()) {
            let origin = sk.world.transform_point3(glam::DVec3::ZERO).as_vec3();
            let normal = sk.world.transform_vector3(glam::DVec3::Z).normalize_or_zero().as_vec3();
            let pts = sketch_snap_points(&sk.node.entities, sk.world, origin, normal, 1e-3);
            if dragged(sk.top_id) {
                src.extend(pts.into_iter().map(|p| p.point));
            } else {
                dst.extend(pts);
            }
        }
        // 點太多時，像素比對會拖慢拖拉；來源點取一部分就夠
        if src.len() > 1500 {
            let step = src.len() / 1500 + 1;
            src = src.into_iter().step_by(step).collect();
        }
        (src, dst)
    }

    /// 拖 Gizmo 中心球時，游標下的新中心位置，同時設好吸附標記（讓使用者看得出吸到什麼）。
    /// 優先序：端點（含圓錐尖端）> 面上的特徵點（面中心、圓心、邊中點）> 表面上的點；
    /// 按住 Alt 不吸附，直接取表面上的點。碰不到任何東西時回 `None`，中心維持原位。
    pub(crate) fn pivot_drag_point(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32, alt: bool) -> Option<Vec3> {
        self.face_snap_hover = None;
        let dir = dir.normalize_or_zero();
        let targets = self.collect_solid_pick_targets();
        let hit = pick_scene_solid(orig, dir, &targets);
        let mut cands: Vec<FaceSnapPoint> = Vec::new();
        if !alt {
            // 草圖線條的交叉點、端點、線中點與圓心（草圖不論在不在實體面上都算）
            let mut sketch_pts: Vec<FaceSnapPoint> = Vec::new();
            for sk in crate::anim_ctrl::display_sketches(self.doc(), &self.anim, self.explode_percent()) {
                let origin = sk.world.transform_point3(glam::DVec3::ZERO).as_vec3();
                let normal = sk.world.transform_vector3(glam::DVec3::Z).normalize_or_zero().as_vec3();
                sketch_pts.extend(sketch_snap_points(&sk.node.entities, sk.world, origin, normal, 1e-3));
            }
            cands.extend(nearest_face_snap(&sketch_pts, &self.camera, w, h, [x, y], SNAP_RADIUS_PX));
            let front = hit.as_ref().map(|p| (p.point - orig).dot(dir));
            if let Some(v) = viewport::subpick::pick_vertex(&self.camera, w, h, x, y, &targets, 10.0)
                && front.is_none_or(|f| (v.point - orig).dot(dir) <= f + (0.02 * f.abs()).max(0.5))
            {
                cands.push(FaceSnapPoint { kind: FaceSnapKind::Corner, point: v.point });
            }
        }
        drop(targets);
        if !alt && let Some(hit) = &hit {
            cands.extend(self.face_snap_for_hit(hit, x, y, w, h));
        }
        // 取離游標最近的；一樣近時，先放進來的（草圖點、端點）優先
        let cursor = [x, y];
        let best = cands
            .iter()
            .filter_map(|p| {
                let s = self.camera.world_to_screen(p.point, w, h)?;
                Some((((s[0] - cursor[0]).hypot(s[1] - cursor[1]) * 4.0).round(), *p))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| p);
        if let Some(p) = best {
            self.face_snap_hover = Some(p);
            return Some(p.point);
        }
        hit.map(|p| p.point)
    }

    /// 命中面上離游標最近的吸附點；非平面或附近沒有特徵點回 `None`。
    pub(crate) fn face_snap_for_hit(&self, hit: &PickHit, x: f32, y: f32, w: f32, h: f32) -> Option<FaceSnapPoint> {
        face_snap_for_hit(
            self.doc(),
            &self.anim,
            self.explode_percent(),
            &self.meshes,
            &self.last_mesh_key,
            &self.camera,
            hit,
            x,
            y,
            w,
            h,
        )
    }

    /// 命中點換成最近的吸附點（沒有就維持原點）。打孔與共用孔點擊時使用。
    pub(crate) fn snap_hit_to_face(&self, mut hit: PickHit, x: f32, y: f32, w: f32, h: f32) -> PickHit {
        if let Some(s) = self.face_snap_for_hit(&hit, x, y, w, h) {
            hit.point = s.point;
        }
        hit
    }

    /// 草圖所在平面上的實體特徵點（角點、邊中點、圓心、面中心），換成草圖局部座標。
    ///
    /// 草圖畫在實體的面上時，游標要能吸到這些點，和打孔一致。其他草圖的線條不在這裡算：
    /// 它們本來就由草圖自己的吸附處理。只在文件、網格或爆炸量改變時重算。
    pub(crate) fn sketch_solid_snaps(&mut self, sketch_id: &str) -> Vec<geom::sketch::SketchSnapPoint> {
        let key = (sketch_id.to_owned(), self.doc_rev, self.meshes.len(), self.explode_percent().to_bits());
        if let Some((k, v)) = &self.sketch_solid_snap_cache
            && *k == key
        {
            return v.clone();
        }
        let Some(world) = self.doc().world_of(sketch_id) else { return Vec::new() };
        let inv = world.inverse();
        if !inv.is_finite() {
            return Vec::new();
        }
        let plane_point = world.transform_point3(glam::DVec3::ZERO).as_vec3();
        let plane_normal = world.transform_vector3(glam::DVec3::Z).normalize_or_zero().as_vec3();
        let mut out: Vec<geom::sketch::SketchSnapPoint> = Vec::new();
        for t in self.collect_solid_pick_targets_fallback(true) {
            let bb = t.mesh.bbox;
            let size = (glam::DVec3::from(bb.max) - glam::DVec3::from(bb.min)).length().max(1.0) as f32;
            for p in plane_snap_points(t.mesh, t.model, plane_point, plane_normal, (size * 1e-4).max(1e-3)) {
                let l = inv.transform_point3(glam::DVec3::new(p.point.x as f64, p.point.y as f64, p.point.z as f64));
                let kind = match p.kind {
                    FaceSnapKind::Corner | FaceSnapKind::Crossing => geom::sketch::SketchSnapKind::End,
                    FaceSnapKind::Midpoint => geom::sketch::SketchSnapKind::Mid,
                    FaceSnapKind::Center | FaceSnapKind::ArcCenter => geom::sketch::SketchSnapKind::Center,
                };
                out.push(geom::sketch::SketchSnapPoint { p: [l.x, l.y], kind });
            }
        }
        self.sketch_solid_snap_cache = Some((key, out.clone()));
        out
    }

    /// 草圖待選面時，視口上方的預設平面選擇（水平面／正面／側面）：點空白處就用選到的那個。
    pub(crate) fn draw_sketch_plane_chooser(&mut self, ui: &Ui, rect: Rect) {
        use crate::input::{Armed, SketchPlaneChoice};
        if !matches!(self.input.armed, Some(Armed::SketchPlane(_))) {
            return;
        }
        let labels = [
            (SketchPlaneChoice::Ground, self.tr("panel.sketch_plane.ground").to_owned()),
            (SketchPlaneChoice::Front, self.tr("panel.sketch_plane.front").to_owned()),
            (SketchPlaneChoice::Side, self.tr("panel.sketch_plane.side").to_owned()),
        ];
        let title = self.tr("panel.sketch_plane.title").to_owned();
        egui::Area::new(egui::Id::unique("sketch_plane_chooser"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(rect.center().x, rect.top() + 14.0))
            .pivot(egui::Align2::CENTER_TOP)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(title);
                        for (choice, text) in labels {
                            if ui.selectable_label(self.input.sketch_plane == choice, text).clicked() {
                                self.input.sketch_plane = choice;
                            }
                        }
                    });
                });
            });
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
        let text = self.tr(kind_key(s.kind)).to_owned();
        let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
        let pos = pos2(anchor.x + 14.0, anchor.y - 8.0 - galley.size().y);
        let bg = Rect::from_min_size(pos, galley.size()).expand2(vec2(5.0, 2.0));
        painter.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
        painter.rect_stroke(bg, 4.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
        painter.galley(pos, galley, Color32::WHITE);
    }
}
