//! SketchSession 繪製中預覽：橡皮筋線、控制點與即時尺寸標籤。//!
//! 預覽只讀 session 狀態、往 overlay 緩衝寫線段，不碰 Doc：拖曳與繪製
//! 中途的每一幀都不該產生文件寫入，放開/完成時才由 action 一次 commit。

use geom::sketch::{add2, ang_of, arc_center, arc_from_3, dist2, entity_id, new_entity_id, polar2, polygon_entities, rect_entities, sample_entity, sub2};
use geom::{SketchEntity};
use i18n::I18n;
use glam::{DMat4, DVec3, Vec3};
use viewport_egui::{DimOverlay, PointMarker, ThickLineSegment};
use super::{SketchTool, SketchSession};
use super::drag::mul_half;

impl SketchSession {
    /// 產生繪製中的草圖橡皮筋預覽線、控制點與即時尺寸標籤。
    pub fn build_preview(
        &self,
        world: DMat4,
        entities: &[SketchEntity],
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

        self.preview_select_pts(world, entities, out_pts);

        self.dim_preview(entities, &to_w, out_lines, out_pts);

        let Some(cur) = self.hover_snap.as_ref().map(|h| h.local) else {
            return;
        };

        self.preview_infer(cur, &to_w, out_lines, out_dims, i18n);
        self.preview_shapes_a(world, cur, out_lines, out_dims);
        self.preview_shapes_b(world, cur, out_lines, out_dims, i18n);
        self.preview_shapes_c(world, cur, out_lines, out_dims, i18n);
    }

    /// 選取工具下標出可拖端點/圓心，選中圖元的點放大（與 drag 判定同組點）。
    fn preview_select_pts(&self, world: DMat4, entities: &[SketchEntity], out_pts: &mut Vec<PointMarker>) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_pt = [0.95, 0.45, 0.10, 1.0];

        // 選取工具：把可拖的端點／圓心標出來（與 drag_start 的
        // find_point_near 同一組點），不然畫面上看不出哪裡能拖。
        // 選中圖元的點放大，讓邊長欄位對應哪條邊一目了然。
        if self.tool == SketchTool::Select {
            for e in entities {
                let pts: Vec<[f64; 2]> = match e {
                    SketchEntity::Line { a, b, .. } => vec![*a, *b],
                    SketchEntity::Circle { c, .. } => vec![*c],
                    SketchEntity::Arc { c, r, a0, a1, .. } => {
                        vec![*c, polar2(*c, *r, *a0), polar2(*c, *r, *a1)]
                    }
                    _ => Vec::new(),
                };
                let sel = self.selected_entity_ids.iter().any(|id| id == entity_id(e));
                for q in pts {
                    out_pts.push(PointMarker {
                        pos: to_w(q),
                        color: if sel { [0.08, 0.72, 0.34, 1.0] } else { col_pt },
                        size_px: if sel { 10.0 } else { 8.0 },
                        depth_test: false,
                    });
                }
            }
        }
    }

    /// 把預覽圖元取樣成橡皮筋線段寫入 overlay 緩衝，不碰文件。
    fn preview_push_ent(&self, world: DMat4, e: &SketchEntity, lines: &mut Vec<ThickLineSegment>) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_draft = [0.05, 0.45, 0.92, 0.92];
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
    }

    /// 繪製中預覽（Rect/Circle/Polyline）：橡皮筋與即時尺寸標籤。
    fn preview_shapes_a(&self, world: DMat4, cur: [f64; 2], out_lines: &mut Vec<ThickLineSegment>, out_dims: &mut Vec<DimOverlay>) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_draft = [0.05, 0.45, 0.92, 0.92];
        match self.tool {
            SketchTool::Rect => {
                if let Some(p0) = self.draft_pts.first().copied() {
                    let mut dummy = 0u64;
                    for e in rect_entities(p0, cur, &mut || new_entity_id(&mut dummy)) {
                        self.preview_push_ent(world, &e, out_lines);
                    }
                    let w = (cur[0] - p0[0]).abs();
                    let h = (cur[1] - p0[1]).abs();
                    out_dims.push(DimOverlay {
                        from: to_w(p0),
                        to: to_w(cur),
                        anchor: to_w([(p0[0] + cur[0]) * 0.5, cur[1]]),
                        text: format!("{} × {} {}", self.unit.format_mm(w), self.unit.format_mm(h), self.unit.code()),
                    });
                }
            }
            SketchTool::Circle => {
                if let Some(c) = self.draft_pts.first().copied() {
                    let r = dist2(c, cur);
                    if r > 0.05 {
                        self.preview_push_ent(world, &SketchEntity::Circle { id: "_p".into(), c, r }, out_lines);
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
                            text: format!("R {} {} (Ø {})", self.unit.format_mm(r), self.unit.code(), self.unit.format_mm(r * 2.0)),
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
                            text: format!("{} {}", self.unit.format_mm(d), self.unit.code()),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// 繪製中預覽（Arc3/ArcCenter/Polygon）：橡皮筋與即時尺寸標籤。
    fn preview_shapes_b(&self, world: DMat4, cur: [f64; 2], out_lines: &mut Vec<ThickLineSegment>, out_dims: &mut Vec<DimOverlay>, i18n: &I18n) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_draft = [0.05, 0.45, 0.92, 0.92];
        match self.tool {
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
                        self.preview_push_ent(world, &arc, out_lines);
                        if let SketchEntity::Arc { r, .. } = arc {
                            out_dims.push(DimOverlay {
                                from: to_w(self.draft_pts[0]),
                                to: to_w(cur),
                                anchor: to_w(cur),
                                text: format!("R {} {}", self.unit.format_mm(r), self.unit.code()),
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
                        self.preview_push_ent(world, &arc, out_lines);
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
                        self.preview_push_ent(world, &e, out_lines);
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
            _ => {}
        }
    }

    /// 繪製中預覽（Ellipse/Spline）：橡皮筋與即時尺寸標籤。
    fn preview_shapes_c(&self, world: DMat4, cur: [f64; 2], out_lines: &mut Vec<ThickLineSegment>, out_dims: &mut Vec<DimOverlay>, i18n: &I18n) {
        let to_w = |p: [f64; 2]| -> Vec3 {
            world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()
        };
        let col_draft = [0.05, 0.45, 0.92, 0.92];
        match self.tool {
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
                        self.preview_push_ent(world, &SketchEntity::Ellipse { id: "_p".into(), c, rx, ry, rot }, out_lines);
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
                    self.preview_push_ent(world, &SketchEntity::Spline { id: "_p".into(), pts, closed: false }, out_lines);
                }
            }
            _ => {}
        }
    }
}
