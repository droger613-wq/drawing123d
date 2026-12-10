//! P3-A 2D 草圖模式狀態機（圖形繪製、智慧吸附、編修、投影面邊緣與草圖工具條）。

use doc::SketchNode;
use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use geom::sketch::{
    add2, ang_of, arc_center, arc_from_3, dist2, entity_id, extend_entity, fillet_corner,
    nearest_entity, new_entity_id, offset_entity, polygon_entities, rect_entities,
    sample_entity, sub2, trim_entity, SketchSnapKind,
};
use geom::SketchEntity;
use i18n::I18n;
use glam::{DMat4, DVec3, Vec3};
use ui_kit::{num_field_unit, toolbar_button, LIGHT_CAD};
use viewport::subpick::{ray_to_sketch_local, sketch_snap, SketchSnapHit};
use viewport_egui::{DimOverlay, PointMarker, ThickLineSegment};

/// 2D 草圖模式可用繪製／編修工具。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchTool {
    Select,
    Rect,
    Circle,
    Polyline,
    Arc3,
    ArcCenter,
    Polygon,
    Ellipse,
    Spline,
    Trim,
    Extend,
    Fillet,
    Offset,
    Project,
}

impl SketchTool {
    pub fn display_name(self, i18n: &I18n) -> &str {
        match self {
            Self::Select => i18n.t("panel.sketch.tool_select"),
            Self::Rect => i18n.t("panel.sketch.tool_rect"),
            Self::Circle => i18n.t("panel.sketch.tool_circle"),
            Self::Polyline => i18n.t("panel.sketch.tool_polyline"),
            Self::Arc3 => i18n.t("panel.sketch.tool_arc3"),
            Self::ArcCenter => i18n.t("panel.sketch.tool_arc_center"),
            Self::Polygon => i18n.t("panel.sketch.tool_polygon"),
            Self::Ellipse => i18n.t("panel.sketch.tool_ellipse"),
            Self::Spline => i18n.t("panel.sketch.tool_spline"),
            Self::Trim => i18n.t("panel.sketch.tool_trim"),
            Self::Extend => i18n.t("panel.sketch.tool_extend"),
            Self::Fillet => i18n.t("panel.sketch.tool_fillet"),
            Self::Offset => i18n.t("panel.sketch.offset"),
            Self::Project => i18n.t("panel.sketch.tool_project"),
        }
    }

    pub fn hint(self, step: usize, i18n: &I18n) -> &str {
        match self {
            Self::Select => i18n.t("panel.sketch.hint_select"),
            Self::Rect => {
                if step == 0 { i18n.t("panel.sketch.hint_rect_first") } else { i18n.t("panel.sketch.hint_rect_second") }
            }
            Self::Circle => {
                if step == 0 { i18n.t("panel.sketch.hint_circle_center") } else { i18n.t("panel.sketch.hint_circle_radius") }
            }
            Self::Polyline => {
                if step == 0 { i18n.t("panel.sketch.hint_polyline_start") } else { i18n.t("panel.sketch.hint_polyline_next") }
            }
            Self::Arc3 => match step {
                0 => i18n.t("panel.sketch.hint_arc3_start"),
                1 => i18n.t("panel.sketch.hint_arc3_mid"),
                _ => i18n.t("panel.sketch.hint_arc3_end"),
            },
            Self::ArcCenter => match step {
                0 => i18n.t("panel.sketch.hint_arcc_center"),
                1 => i18n.t("panel.sketch.hint_arcc_start"),
                _ => i18n.t("panel.sketch.hint_arcc_end"),
            },
            Self::Polygon => {
                if step == 0 { i18n.t("panel.sketch.hint_polygon_center") } else { i18n.t("panel.sketch.hint_polygon_vertex") }
            }
            Self::Ellipse => match step {
                0 => i18n.t("panel.sketch.hint_ellipse_center"),
                1 => i18n.t("panel.sketch.hint_ellipse_axis"),
                _ => i18n.t("panel.sketch.hint_ellipse_minor"),
            },
            Self::Spline => {
                if step == 0 { i18n.t("panel.sketch.hint_spline_start") } else { i18n.t("panel.sketch.hint_spline_next") }
            }
            Self::Trim => i18n.t("panel.sketch.hint_trim"),
            Self::Extend => i18n.t("panel.sketch.hint_extend"),
            Self::Fillet => i18n.t("panel.sketch.hint_fillet"),
            Self::Offset => {
                if step == 0 { i18n.t("panel.sketch.hint_offset_pick") } else { i18n.t("panel.sketch.hint_offset_side") }
            }
            Self::Project => i18n.t("panel.sketch.hint_project"),
        }
    }
}

/// 滑鼠點擊草圖後的動作結果。
pub enum SketchClickAction {
    None,
    UpdateEntities(Vec<SketchEntity>, String),
    RequestProjectFace,
    Msg(String),
    Err(String),
}

/// 草圖浮動工具列回傳動作。
pub enum SketchUiAction {
    None,
    AlignView,
    Finish,
    StartExtrude,
    StartRevolve,
}

/// 單次進入 2D 草圖編輯的狀態。
pub struct SketchSession {
    pub sketch_id: String,
    pub tool: SketchTool,
    pub draft_pts: Vec<[f64; 2]>,
    pub hovered_entity_id: Option<String>,
    pub selected_entity_id: Option<String>,
    pub hover_snap: Option<SketchSnapHit>,
    pub polygon_sides: usize,
    pub poly_buf: String,
    pub fillet_radius: f64,
    pub fillet_buf: String,
    pub offset_dist: f64,
    pub offset_buf: String,
    pub offset_pending_id: Option<String>,
    pub snap_enabled: bool,
    pub grid_step_mm: f64,
    id_seq: u64,
}

impl SketchSession {
    pub fn enter(sketch_id: String, grid_step_mm: f64) -> Self {
        Self {
            sketch_id,
            tool: SketchTool::Rect,
            draft_pts: Vec::new(),
            hovered_entity_id: None,
            selected_entity_id: None,
            hover_snap: None,
            polygon_sides: 6,
            poly_buf: "6".into(),
            fillet_radius: 4.0,
            fillet_buf: "4".into(),
            offset_dist: 3.0,
            offset_buf: "3".into(),
            offset_pending_id: None,
            snap_enabled: true,
            grid_step_mm: grid_step_mm.max(0.5),
            id_seq: 1,
        }
    }

    pub fn set_tool(&mut self, t: SketchTool) {
        self.tool = t;
        self.draft_pts.clear();
        self.offset_pending_id = None;
    }

    pub fn cancel_step(&mut self) -> bool {
        if !self.draft_pts.is_empty() || self.offset_pending_id.is_some() {
            self.draft_pts.clear();
            self.offset_pending_id = None;
            true
        } else if self.tool != SketchTool::Select {
            self.tool = SketchTool::Select;
            true
        } else {
            false
        }
    }

    fn alloc_id(&mut self, ents: &[SketchEntity]) -> String {
        loop {
            let cand = new_entity_id(&mut self.id_seq);
            if !ents.iter().any(|e| entity_id(e) == cand) {
                return cand;
            }
        }
    }

    pub fn update_hover(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        world: DMat4,
        entities: &[SketchEntity],
        world_per_px: f32,
        alt_no_snap: bool,
    ) {
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            self.hover_snap = None;
            self.hovered_entity_id = None;
            return;
        };
        let raw = [lp.x as f64, lp.y as f64];
        if self.snap_enabled && !alt_no_snap && self.tool != SketchTool::Project {
            self.hover_snap = Some(sketch_snap(entities, world, raw, world_per_px, self.grid_step_mm));
        } else {
            let wp = world.transform_point3(DVec3::new(raw[0], raw[1], 0.0)).as_vec3();
            self.hover_snap = Some(SketchSnapHit { local: raw, world: wp, kind: SketchSnapKind::Free });
        }
        let tol = (world_per_px as f64 * 8.0).max(0.8);
        self.hovered_entity_id = nearest_entity(entities, raw, tol).map(|e| entity_id(e).to_owned());
    }

    pub fn on_click(
        &mut self,
        sketch: &SketchNode,
        world_per_px: f32,
        i18n: &I18n,
    ) -> SketchClickAction {
        if self.tool == SketchTool::Project {
            return SketchClickAction::RequestProjectFace;
        }
        let Some(snap) = self.hover_snap.as_ref() else {
            return SketchClickAction::None;
        };
        let p = snap.local;
        let ents = &sketch.entities;
        let tol = (world_per_px as f64 * 10.0).max(1.0);

        match self.tool {
            SketchTool::Select => {
                self.selected_entity_id = nearest_entity(ents, p, tol).map(|e| entity_id(e).to_owned());
                SketchClickAction::None
            }
            SketchTool::Rect => {
                if let Some(p0) = self.draft_pts.first().copied() {
                    let mut out = ents.to_vec();
                    let mut seq = self.id_seq;
                    let rect = rect_entities(p0, p, &mut || loop {
                        let cand = new_entity_id(&mut seq);
                        if !ents.iter().chain(out.iter()).any(|e| entity_id(e) == cand) {
                            return cand;
                        }
                    });
                    self.id_seq = seq;
                    if rect.is_empty() {
                        return SketchClickAction::Err(i18n.t("err.sketch.rect_zero").into());
                    }
                    out.extend(rect);
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.rect_done").into())
                } else {
                    self.draft_pts.push(p);
                    SketchClickAction::Msg(i18n.t("msg.sketch.rect_corner").into())
                }
            }
            SketchTool::Circle => {
                if let Some(c) = self.draft_pts.first().copied() {
                    let r = dist2(c, p);
                    if r <= 0.05 {
                        return SketchClickAction::Err(i18n.t("err.sketch.circle_small").into());
                    }
                    let id = self.alloc_id(ents);
                    let mut out = ents.to_vec();
                    out.push(SketchEntity::Circle { id, c, r });
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t_args("msg.sketch.circle_done", &[("r", &format!("{r:.2}"))]))
                } else {
                    self.draft_pts.push(p);
                    SketchClickAction::Msg(i18n.t("msg.sketch.circle_radius").into())
                }
            }
            SketchTool::Polyline => {
                if let Some(&first) = self.draft_pts.first() {
                    let prev = *self.draft_pts.last().unwrap();
                    let close_hit = self.draft_pts.len() >= 3 && dist2(first, p) <= tol;
                    let end_p = if close_hit { first } else { p };
                    if dist2(prev, end_p) <= 0.05 {
                        if close_hit {
                            self.draft_pts.clear();
                            return SketchClickAction::Msg(i18n.t("msg.sketch.polyline_closed").into());
                        }
                        return SketchClickAction::None;
                    }
                    let id = self.alloc_id(ents);
                    let mut out = ents.to_vec();
                    out.push(SketchEntity::Line { id, a: prev, b: end_p });
                    if close_hit {
                        self.draft_pts.clear();
                        SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.polyline_closed").into())
                    } else {
                        self.draft_pts.push(end_p);
                        SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.polyline_added").into())
                    }
                } else {
                    self.draft_pts.push(p);
                    SketchClickAction::Msg(i18n.t("msg.sketch.polyline_next").into())
                }
            }
            SketchTool::Arc3 => {
                if self.draft_pts.len() < 2 {
                    self.draft_pts.push(p);
                    let msg = if self.draft_pts.len() == 1 {
                        i18n.t("msg.sketch.arc3_second")
                    } else {
                        i18n.t("msg.sketch.arc3_end")
                    };
                    SketchClickAction::Msg(msg.into())
                } else {
                    let p0 = self.draft_pts[0];
                    let p1 = self.draft_pts[1];
                    let id = self.alloc_id(ents);
                    let Some(arc) = arc_from_3(p0, p, p1, id) else {
                        self.draft_pts.clear();
                        return SketchClickAction::Err(i18n.t("err.sketch.arc3_collinear").into());
                    };
                    let mut out = ents.to_vec();
                    out.push(arc);
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.arc3_done").into())
                }
            }
            SketchTool::ArcCenter => {
                if self.draft_pts.len() < 2 {
                    self.draft_pts.push(p);
                    let msg = if self.draft_pts.len() == 1 {
                        i18n.t("msg.sketch.arcc_start")
                    } else {
                        i18n.t("msg.sketch.arcc_end")
                    };
                    SketchClickAction::Msg(msg.into())
                } else {
                    let c = self.draft_pts[0];
                    let s = self.draft_pts[1];
                    let id = self.alloc_id(ents);
                    let Some(arc) = arc_center(c, s, p, id) else {
                        self.draft_pts.clear();
                        return SketchClickAction::Err(i18n.t("err.sketch.arcc_small").into());
                    };
                    let mut out = ents.to_vec();
                    out.push(arc);
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.arcc_done").into())
                }
            }
            SketchTool::Polygon => {
                if let Some(c) = self.draft_pts.first().copied() {
                    let mut out = ents.to_vec();
                    let mut seq = self.id_seq;
                    let n = self.polygon_sides.clamp(3, 24);
                    let poly = polygon_entities(c, p, n, &mut || loop {
                        let cand = new_entity_id(&mut seq);
                        if !ents.iter().chain(out.iter()).any(|e| entity_id(e) == cand) {
                            return cand;
                        }
                    });
                    self.id_seq = seq;
                    if poly.is_empty() {
                        return SketchClickAction::Err(i18n.t("err.sketch.polygon_small").into());
                    }
                    out.extend(poly);
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t_args("msg.sketch.polygon_done", &[("n", &n.to_string())]))
                } else {
                    self.draft_pts.push(p);
                    SketchClickAction::Msg(i18n.t("msg.sketch.polygon_vertex").into())
                }
            }
            SketchTool::Ellipse => {
                if self.draft_pts.len() < 2 {
                    self.draft_pts.push(p);
                    let msg = if self.draft_pts.len() == 1 {
                        i18n.t("msg.sketch.ellipse_axis")
                    } else {
                        i18n.t("msg.sketch.ellipse_minor")
                    };
                    SketchClickAction::Msg(msg.into())
                } else {
                    let c = self.draft_pts[0];
                    let p1 = self.draft_pts[1];
                    let rx = dist2(c, p1);
                    let rot = ang_of(c, p1);
                    let v = sub2(p, c);
                    let ry = (-v[0] * rot.sin() + v[1] * rot.cos()).abs().max(0.1);
                    if rx <= 0.1 {
                        self.draft_pts.clear();
                        return SketchClickAction::Err(i18n.t("err.sketch.ellipse_small").into());
                    }
                    let id = self.alloc_id(ents);
                    let mut out = ents.to_vec();
                    out.push(SketchEntity::Ellipse { id, c, rx, ry, rot });
                    self.draft_pts.clear();
                    SketchClickAction::UpdateEntities(out, i18n.t_args("msg.sketch.ellipse_done", &[("rx", &format!("{rx:.1}")), ("ry", &format!("{ry:.1}"))]))
                }
            }
            SketchTool::Spline => {
                if self.draft_pts.len() >= 3 && dist2(self.draft_pts[0], p) <= tol {
                    let pts = std::mem::take(&mut self.draft_pts);
                    let id = self.alloc_id(ents);
                    let mut out = ents.to_vec();
                    out.push(SketchEntity::Spline { id, pts, closed: true });
                    SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.spline_closed").into())
                } else {
                    self.draft_pts.push(p);
                    SketchClickAction::Msg(i18n.t("msg.sketch.spline_next").into())
                }
            }
            SketchTool::Trim => {
                let Some(target) = nearest_entity(ents, p, tol) else {
                    return SketchClickAction::Err(i18n.t("err.sketch.trim_pick").into());
                };
                let target_id = entity_id(target).to_owned();
                let mut seq = self.id_seq;
                let res = trim_entity(ents, &target_id, p, &mut || loop {
                    let cand = new_entity_id(&mut seq);
                    if !ents.iter().any(|e| entity_id(e) == cand) {
                        return cand;
                    }
                });
                self.id_seq = seq;
                match res {
                    Ok(next) => SketchClickAction::UpdateEntities(next, i18n.t("msg.sketch.trim_done").into()),
                    Err(e) => SketchClickAction::Err(e),
                }
            }
            SketchTool::Extend => {
                let Some(target) = nearest_entity(ents, p, tol) else {
                    return SketchClickAction::Err(i18n.t("err.sketch.extend_pick").into());
                };
                match extend_entity(ents, entity_id(target), p) {
                    Ok(next) => SketchClickAction::UpdateEntities(next, i18n.t("msg.sketch.extend_done").into()),
                    Err(e) => SketchClickAction::Err(e),
                }
            }
            SketchTool::Fillet => {
                let mut seq = self.id_seq;
                let res = fillet_corner(ents, p, self.fillet_radius.max(0.1), tol * 1.5, &mut || loop {
                    let cand = new_entity_id(&mut seq);
                    if !ents.iter().any(|e| entity_id(e) == cand) {
                        return cand;
                    }
                });
                self.id_seq = seq;
                match res {
                    Ok(next) => SketchClickAction::UpdateEntities(next, i18n.t_args("msg.sketch.fillet_done", &[("r", &self.fillet_radius.to_string())])),
                    Err(e) => SketchClickAction::Err(e),
                }
            }
            SketchTool::Offset => {
                if let Some(tid) = self.offset_pending_id.take() {
                    let mut seq = self.id_seq;
                    let res = offset_entity(ents, &tid, self.offset_dist.max(0.1), p, &mut || loop {
                        let cand = new_entity_id(&mut seq);
                        if !ents.iter().any(|e| entity_id(e) == cand) {
                            return cand;
                        }
                    });
                    self.id_seq = seq;
                    match res {
                        Ok(next) => SketchClickAction::UpdateEntities(next, i18n.t_args("msg.sketch.offset_done", &[("d", &self.offset_dist.to_string())])),
                        Err(e) => SketchClickAction::Err(e),
                    }
                } else {
                    let Some(target) = nearest_entity(ents, p, tol) else {
                        return SketchClickAction::Err(i18n.t("err.sketch.offset_pick").into());
                    };
                    self.offset_pending_id = Some(entity_id(target).to_owned());
                    SketchClickAction::Msg(i18n.t("msg.sketch.offset_side").into())
                }
            }
            SketchTool::Project => SketchClickAction::RequestProjectFace,
        }
    }

    pub fn finish_open_chain(&mut self, sketch: &SketchNode, i18n: &I18n) -> SketchClickAction {
        match self.tool {
            SketchTool::Polyline => {
                if !self.draft_pts.is_empty() {
                    self.draft_pts.clear();
                    return SketchClickAction::Msg(i18n.t("msg.sketch.polyline_finished").into());
                }
                SketchClickAction::None
            }
            SketchTool::Spline => {
                if self.draft_pts.len() >= 2 {
                    let pts = std::mem::take(&mut self.draft_pts);
                    let id = self.alloc_id(&sketch.entities);
                    let mut out = sketch.entities.clone();
                    out.push(SketchEntity::Spline { id, pts, closed: false });
                    return SketchClickAction::UpdateEntities(out, i18n.t("msg.sketch.spline_finished").into());
                }
                self.draft_pts.clear();
                SketchClickAction::None
            }
            _ => SketchClickAction::None,
        }
    }

    /// 產生繪製中的草圖橡皮筋預覽線、控制點與即時尺寸標籤。
    pub fn build_preview(
        &self,
        world: DMat4,
        out_lines: &mut Vec<ThickLineSegment>,
        out_pts: &mut Vec<PointMarker>,
        out_dims: &mut Vec<DimOverlay>,
        i18n: &I18n,
    ) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_draft = [0.05, 0.45, 0.92, 0.92];
        let col_pt = [0.95, 0.45, 0.10, 1.0];

        for p in &self.draft_pts {
            out_pts.push(PointMarker {
                pos: to_w(*p),
                color: col_pt,
                size_px: 7.0,
                depth_test: false,
            });
        }

        let Some(cur) = self.hover_snap.as_ref().map(|h| h.local) else {
            return;
        };

        let push_ent = |e: &SketchEntity, lines: &mut Vec<ThickLineSegment>| {
            let pts = sample_entity(e, 48);
            for w in pts.windows(2) {
                lines.push(ThickLineSegment {
                    a: to_w(w[0]),
                    b: to_w(w[1]),
                    color: col_draft,
                    width_px: 2.2,
                    depth_test: false,
                });
            }
        };

        match self.tool {
            SketchTool::Rect => {
                if let Some(p0) = self.draft_pts.first().copied() {
                    let mut dummy = 0u64;
                    for e in rect_entities(p0, cur, &mut || new_entity_id(&mut dummy)) {
                        push_ent(&e, out_lines);
                    }
                    let w = (cur[0] - p0[0]).abs();
                    let h = (cur[1] - p0[1]).abs();
                    out_dims.push(DimOverlay {
                        from: to_w(p0),
                        to: to_w(cur),
                        anchor: to_w([(p0[0] + cur[0]) * 0.5, cur[1]]),
                        text: format!("{w:.1} × {h:.1} mm"),
                    });
                }
            }
            SketchTool::Circle => {
                if let Some(c) = self.draft_pts.first().copied() {
                    let r = dist2(c, cur);
                    if r > 0.05 {
                        push_ent(&SketchEntity::Circle { id: "_p".into(), c, r }, out_lines);
                        out_lines.push(ThickLineSegment {
                            a: to_w(c),
                            b: to_w(cur),
                            color: [0.35, 0.52, 0.72, 0.7],
                            width_px: 1.4,
                            depth_test: false,
                        });
                        out_dims.push(DimOverlay {
                            from: to_w(c),
                            to: to_w(cur),
                            anchor: to_w(add2(c, mul_half(sub2(cur, c)))),
                            text: format!("R {r:.2} mm (Ø {:.2})", r * 2.0),
                        });
                    }
                }
            }
            SketchTool::Polyline => {
                if let Some(&prev) = self.draft_pts.last() {
                    out_lines.push(ThickLineSegment {
                        a: to_w(prev),
                        b: to_w(cur),
                        color: col_draft,
                        width_px: 2.2,
                        depth_test: false,
                    });
                    let d = dist2(prev, cur);
                    if d > 0.1 {
                        out_dims.push(DimOverlay {
                            from: to_w(prev),
                            to: to_w(cur),
                            anchor: to_w(add2(prev, mul_half(sub2(cur, prev)))),
                            text: format!("{d:.2} mm"),
                        });
                    }
                }
            }
            SketchTool::Arc3 => {
                if self.draft_pts.len() == 1 {
                    out_lines.push(ThickLineSegment {
                        a: to_w(self.draft_pts[0]),
                        b: to_w(cur),
                        color: col_draft,
                        width_px: 1.8,
                        depth_test: false,
                    });
                } else if self.draft_pts.len() >= 2 {
                    if let Some(arc) = arc_from_3(self.draft_pts[0], cur, self.draft_pts[1], "_p".into()) {
                        push_ent(&arc, out_lines);
                        if let SketchEntity::Arc { r, .. } = arc {
                            out_dims.push(DimOverlay {
                                from: to_w(self.draft_pts[0]),
                                to: to_w(cur),
                                anchor: to_w(cur),
                                text: format!("R {r:.2} mm"),
                            });
                        }
                    }
                }
            }
            SketchTool::ArcCenter => {
                if self.draft_pts.len() == 1 {
                    out_lines.push(ThickLineSegment {
                        a: to_w(self.draft_pts[0]),
                        b: to_w(cur),
                        color: [0.35, 0.52, 0.72, 0.7],
                        width_px: 1.5,
                        depth_test: false,
                    });
                } else if self.draft_pts.len() >= 2 {
                    if let Some(arc) = arc_center(self.draft_pts[0], self.draft_pts[1], cur, "_p".into()) {
                        push_ent(&arc, out_lines);
                        if let SketchEntity::Arc { r, a0, a1, .. } = arc {
                            let deg = (a1 - a0).to_degrees();
                            out_dims.push(DimOverlay {
                                from: to_w(self.draft_pts[0]),
                                to: to_w(cur),
                                anchor: to_w(cur),
                                text: format!("R {r:.1}mm / {deg:.1}°"),
                            });
                        }
                    }
                }
            }
            SketchTool::Polygon => {
                if let Some(c) = self.draft_pts.first().copied() {
                    let mut dummy = 0u64;
                    for e in polygon_entities(c, cur, self.polygon_sides.clamp(3, 24), &mut || new_entity_id(&mut dummy)) {
                        push_ent(&e, out_lines);
                    }
                    let r = dist2(c, cur);
                    out_dims.push(DimOverlay {
                        from: to_w(c),
                        to: to_w(cur),
                        anchor: to_w(cur),
                        text: i18n.t_args("panel.sketch.dim_polygon", &[("n", &self.polygon_sides.clamp(3, 24).to_string()), ("r", &format!("{r:.1}"))]),
                    });
                }
            }
            SketchTool::Ellipse => {
                if self.draft_pts.len() == 1 {
                    out_lines.push(ThickLineSegment {
                        a: to_w(self.draft_pts[0]),
                        b: to_w(cur),
                        color: col_draft,
                        width_px: 1.8,
                        depth_test: false,
                    });
                } else if self.draft_pts.len() >= 2 {
                    let c = self.draft_pts[0];
                    let p1 = self.draft_pts[1];
                    let rx = dist2(c, p1);
                    let rot = ang_of(c, p1);
                    let v = sub2(cur, c);
                    let ry = (-v[0] * rot.sin() + v[1] * rot.cos()).abs().max(0.1);
                    if rx > 0.1 {
                        push_ent(&SketchEntity::Ellipse { id: "_p".into(), c, rx, ry, rot }, out_lines);
                        out_dims.push(DimOverlay {
                            from: to_w(c),
                            to: to_w(cur),
                            anchor: to_w(cur),
                            text: i18n.t_args("panel.sketch.dim_semi_axes", &[("rx", &format!("{rx:.1}")), ("ry", &format!("{ry:.1}"))]),
                        });
                    }
                }
            }
            SketchTool::Spline => {
                if !self.draft_pts.is_empty() {
                    let mut pts = self.draft_pts.clone();
                    pts.push(cur);
                    for w in pts.windows(2) {
                        out_lines.push(ThickLineSegment {
                            a: to_w(w[0]),
                            b: to_w(w[1]),
                            color: [0.45, 0.55, 0.70, 0.6],
                            width_px: 1.3,
                            depth_test: false,
                        });
                    }
                    push_ent(&SketchEntity::Spline { id: "_p".into(), pts, closed: false }, out_lines);
                }
            }
            _ => {}
        }
    }

    /// 繪製 2D 草圖模式浮動工具條。
    pub fn toolbar_ui(&mut self, ui: &mut Ui, entity_count: usize, region_count: usize, i18n: &I18n) -> SketchUiAction {
        let mut act = SketchUiAction::None;
        Frame::new()
            .fill(Color32::from_rgba_unmultiplied(248, 250, 253, 245))
            .stroke(Stroke::new(1.0, LIGHT_CAD.panel_stroke))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(i18n.t("panel.sketch.title"));
                    ui.label(
                        egui::RichText::new(i18n.t_args("panel.sketch.info", &[("entities", &entity_count.to_string()), ("regions", &region_count.to_string())]))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                    ui.separator();

                    let tools = [
                        SketchTool::Select,
                        SketchTool::Rect,
                        SketchTool::Circle,
                        SketchTool::Polyline,
                        SketchTool::Arc3,
                        SketchTool::ArcCenter,
                        SketchTool::Polygon,
                        SketchTool::Ellipse,
                        SketchTool::Spline,
                        SketchTool::Trim,
                        SketchTool::Extend,
                        SketchTool::Fillet,
                        SketchTool::Offset,
                        SketchTool::Project,
                    ];
                    for t in tools {
                        if toolbar_button(ui, t.display_name(i18n), self.tool == t).clicked() {
                            self.set_tool(t);
                        }
                    }

                    match self.tool {
                        SketchTool::Polygon => {
                            ui.separator();
                            let (v, _) = num_field_unit(ui, i18n.t("panel.sketch.sides"), &mut self.poly_buf, 36.0, i18n.t("panel.sketch.sides_unit"));
                            if let Some(n) = v {
                                self.polygon_sides = (n.round() as usize).clamp(3, 24);
                            }
                        }
                        SketchTool::Fillet => {
                            ui.separator();
                            let (v, _) = num_field_unit(ui, i18n.t("panel.sketch.radius"), &mut self.fillet_buf, 44.0, "mm");
                            if let Some(r) = v && r > 0.05 {
                                self.fillet_radius = r;
                            }
                        }
                        SketchTool::Offset => {
                            ui.separator();
                            let (v, _) = num_field_unit(ui, i18n.t("panel.sketch.offset"), &mut self.offset_buf, 44.0, "mm");
                            if let Some(d) = v && d > 0.05 {
                                self.offset_dist = d;
                            }
                        }
                        _ => {}
                    }

                    ui.separator();
                    ui.checkbox(&mut self.snap_enabled, i18n.t("panel.sketch.snap"));
                    if ui.button(i18n.t("panel.sketch.align_view")).clicked() {
                        act = SketchUiAction::AlignView;
                    }
                    if region_count > 0 {
                        if toolbar_button(ui, i18n.t("tool.extrude.label"), false).clicked() {
                            act = SketchUiAction::StartExtrude;
                        }
                        if toolbar_button(ui, i18n.t("panel.sketch.revolve"), false).clicked() {
                            act = SketchUiAction::StartRevolve;
                        }
                    }
                    if ui.button(i18n.t("panel.sketch.finish")).clicked() {
                        act = SketchUiAction::Finish;
                    }
                });
                ui.label(
                    egui::RichText::new(self.tool.hint(self.draft_pts.len(), i18n))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            });
        act
    }
}

fn mul_half(v: [f64; 2]) -> [f64; 2] {
    [v[0] * 0.5, v[1] * 0.5]
}
