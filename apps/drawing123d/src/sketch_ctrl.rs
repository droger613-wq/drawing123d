//! P3-A 2D 草圖模式狀態機（圖形繪製、智慧吸附、編修、投影面邊緣與草圖工具條）。

use doc::SketchNode;
use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use geom::sketch::{
    add2, ang_of, arc_center, arc_from_3, dist2, dot2, entity_id, extend_entity, fillet_corner,
    nearest_entity, new_entity_id, norm2, offset_entity, polar2, polygon_entities, rect_entities,
    sample_entity, snap_drag_point, snap_points, sub2, trim_entity, SketchSnapKind,
};
use geom::sketch_constraints::{
    auto_coincident, auto_orientation, find_point_near, solve, solve_pinned, stretch_line,
    would_conflict, EndPoint, PointRef, SketchConstraint,
};
use geom::{LengthUnit, SketchEntity};
use i18n::I18n;
use glam::{DMat4, DVec3, Vec3};
use ui_kit::{num_field_length, num_field_unit, toolbar_button, LIGHT_CAD};
use viewport::subpick::{ray_to_sketch_local, sketch_snap, SketchSnapHit};
use viewport_egui::{DimOverlay, PointMarker, ThickLineSegment};

/// 2D 草圖模式可用繪製／編修工具。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchTool {
    Select,
    /// 智慧尺寸（v0.24，快速鍵 D）：點到什麼就量什麼，見 `sketch_dim.rs`。
    Dimension,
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
            Self::Dimension => i18n.t("panel.sketch.tool_dimension"),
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
            Self::Dimension => {
                if step == 0 { i18n.t("panel.sketch.hint_dimension") } else { i18n.t("panel.sketch.hint_dimension_second") }
            }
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
    /// 圖元已更新，並附上自動產生的約束（v0.18 Stage 3）：呼叫端先寫圖元，
    /// 再逐條發 `Command::AddConstraint`（失敗的那條 toast 後跳過）。
    UpdateEntitiesWithConstraints(Vec<SketchEntity>, Vec<SketchConstraint>, String),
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
    /// 手動加一條約束（工具列依選取組合產生，見 `SketchConstraint::applicable`）。
    AddConstraint(SketchConstraint),
    /// 刪除一條約束（點約束清單旁的 ✕）。
    RemoveConstraint(String),
    /// 改驅動尺寸的值（工具列的尺寸欄位；Angle 傳弧度，UI 顯示度）。
    UpdateDimension { constraint_id: String, value: f64 },
    /// 啟用／停用單一約束（約束清單每列的 checkbox）。
    SetConstraintEnabled { constraint_id: String, enabled: bool },
    /// 草圖智慧縮放（v0.21.1）：結束編輯、選取這張草圖、開智慧縮放。
    SmartScale,
    /// 邊長輸入（選取線段後工具列的邊長欄位）：起點固定、終點沿邊移動。
    StretchEdge { entity_id: String, length: f64 },
    /// 尺寸在驅動／參考之間切換（v0.24）。
    SetReference { constraint_id: String, reference: bool },
    /// 過度約束時「改用它」：停用 `disable`，再加 `constraint`（v0.24，單筆 Undo）。
    AddConstraintReplacing { constraint: SketchConstraint, disable: Vec<String> },
}

/// 單次進入 2D 草圖編輯的狀態。
pub struct SketchSession {
    pub sketch_id: String,
    pub tool: SketchTool,
    pub draft_pts: Vec<[f64; 2]>,
    pub hovered_entity_id: Option<String>,
    pub selected_entity_id: Option<String>,
    /// 多選的圖元 id（v0.18 Stage 4 手動約束用；單選時只有一個元素）。
    /// `selected_entity_id` 保留為最後一次選到的圖元（渲染著色沿用它）。
    pub selected_entity_ids: Vec<String>,
    /// 各尺寸約束的輸入框文字（key 是約束 id；Angle 存度，寫入時再轉弧度）。
    pub dim_bufs: std::collections::HashMap<String, String>,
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
    /// 目前顯示單位（0.26.0）：長度 buffer 為此單位字串，數值永遠是 mm。
    pub unit: LengthUnit,
    /// v0.18 Stage 5：進行中的草圖拖曳（端點／本體）。拖曳中間態只存在這裡
    /// （`last_good` 當預覽），不寫 doc、不進 Session，undo 歷史不受影響。
    pub drag: Option<SketchDrag>,
    /// 點草圖上的約束符號後開啟的小窗對應的約束 id（停用／啟用／刪除／改尺寸）。
    pub constraint_popup: Option<String>,
    /// 邊長輸入框文字與它對應的線段 id（選取換線段或邊長被拖曳改掉時，
    /// 未聚焦就同步成目前邊長，見工具列邊長列）。
    pub edge_len_buf: String,
    pub edge_len_id: Option<String>,
    /// 智慧尺寸（v0.24）：點了第一個點、等第二個點。
    pub dim_first: Option<PointRef>,
    /// 智慧尺寸（v0.24）：已決定量什麼、等輸入值的尺寸（圖上的輸入框）。
    pub pending_dim: Option<crate::sketch_dim::PendingDim>,
    /// 約束符號顯示模式（v0.24：只看選取／全部／隱藏）。
    pub symbol_mode: crate::sketch_dim::SymbolMode,
    /// 「進階約束」展開區（全部約束種類＋約束清單）。
    pub show_advanced: bool,
    /// 「推斷的關係 N 條」展開。
    pub show_inferred: bool,
    /// 約束診斷快取（key 是圖元＋約束的雜湊），每幀由 `refresh_diag` 更新。
    pub diag: Option<(u64, geom::sketch_diagnosis::SketchDiagnosis)>,
    id_seq: u64,
}

impl SketchSession {
    /// 進入編輯：已有圖元的草圖預設「選取」工具，進來就能拖端點／拖邊、
    /// 選線段輸入邊長（以前一律矩形工具，使用者找不到端點修改）；
    /// 空草圖預設矩形工具直接畫。
    pub fn enter(sketch_id: String, grid_step_mm: f64, has_entities: bool) -> Self {
        Self {
            sketch_id,
            tool: if has_entities { SketchTool::Select } else { SketchTool::Rect },
            draft_pts: Vec::new(),
            hovered_entity_id: None,
            selected_entity_id: None,
            selected_entity_ids: Vec::new(),
            dim_bufs: std::collections::HashMap::new(),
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
            unit: LengthUnit::Mm,
            drag: None,
            constraint_popup: None,
            edge_len_buf: String::new(),
            edge_len_id: None,
            dim_first: None,
            pending_dim: None,
            symbol_mode: crate::sketch_dim::SymbolMode::default(),
            show_advanced: false,
            show_inferred: false,
            diag: None,
            id_seq: 1,
        }
    }

    pub fn set_tool(&mut self, t: SketchTool) {
        self.tool = t;
        self.draft_pts.clear();
        self.offset_pending_id = None;
        self.dim_first = None;
        self.pending_dim = None;
        // 換工具就清掉圖元選取，免得對舊選取誤加約束。
        self.selected_entity_id = None;
        self.selected_entity_ids.clear();
    }

    /// 單位切換／進入草圖時同步：重填長度 buffer，mm 數值不變。
    pub fn sync_unit(&mut self, unit: LengthUnit) {
        if self.unit == unit {
            return;
        }
        self.unit = unit;
        self.fillet_buf = unit.format_mm(self.fillet_radius);
        self.offset_buf = unit.format_mm(self.offset_dist);
        self.dim_bufs.clear();
        self.edge_len_id = None;
        if let Some(pd) = &mut self.pending_dim {
            let v = crate::sketch_dim::shown_value(&pd.constraint, pd.diameter);
            pd.buf = if matches!(pd.constraint, SketchConstraint::Angle { .. }) {
                format!("{v:.2}")
            } else {
                unit.format_mm(v)
            };
        }
    }

    pub fn cancel_step(&mut self) -> bool {
        if self.pending_dim.is_some() || self.dim_first.is_some() {
            self.pending_dim = None;
            self.dim_first = None;
            true
        } else if !self.draft_pts.is_empty() || self.offset_pending_id.is_some() {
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
        solid_snaps: &[geom::sketch::SketchSnapPoint],
    ) {
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            self.hover_snap = None;
            self.hovered_entity_id = None;
            return;
        };
        let raw = [lp.x as f64, lp.y as f64];
        if self.snap_enabled && !alt_no_snap && self.tool != SketchTool::Project {
            let mut hit = sketch_snap(entities, world, raw, world_per_px, self.grid_step_mm);
            // 草圖畫在實體面上時，也要能吸到實體的角點、邊中點、圓心與面中心（和打孔一致）
            let pt_tol = (world_per_px as f64 * 12.0).max(1.0);
            let own_d = matches!(hit.kind, SketchSnapKind::End | SketchSnapKind::Mid | SketchSnapKind::Center)
                .then(|| dist2(raw, hit.local));
            if let Some(sp) = solid_snaps
                .iter()
                .filter(|sp| dist2(raw, sp.p) <= pt_tol)
                .min_by(|a, b| dist2(raw, a.p).total_cmp(&dist2(raw, b.p)))
                && own_d.is_none_or(|d| dist2(raw, sp.p) < d)
            {
                let wp = world.transform_point3(DVec3::new(sp.p[0], sp.p[1], 0.0)).as_vec3();
                hit = SketchSnapHit { local: sp.p, world: wp, kind: sp.kind };
            }
            self.hover_snap = Some(hit);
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
        add_select: bool,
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
                let hit = nearest_entity(ents, p, tol).map(|e| entity_id(e).to_owned());
                if add_select {
                    // Shift / Ctrl / Cmd 加選：點已選的就取消選取，否則加入。
                    if let Some(id) = hit {
                        if self.selected_entity_ids.contains(&id) {
                            self.selected_entity_ids.retain(|x| *x != id);
                        } else {
                            self.selected_entity_ids.push(id);
                        }
                        self.selected_entity_id = self.selected_entity_ids.last().cloned();
                    }
                } else {
                    self.selected_entity_id = hit.clone();
                    self.selected_entity_ids = hit.into_iter().collect();
                }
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
                    let new_ids: Vec<String> = rect.iter().map(|e| entity_id(e).to_owned()).collect();
                    out.extend(rect);
                    self.draft_pts.clear();
                    self.finish_with_auto_constraints(ents, out, &new_ids, sketch, tol, i18n.t("msg.sketch.rect_done").into())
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
                    out.push(SketchEntity::Circle { id: id.clone(), c, r });
                    self.draft_pts.clear();
                    self.finish_with_auto_constraints(ents, out, &[id], sketch, tol, i18n.t_args("msg.sketch.circle_done", &[("r", &format!("{r:.2}"))]))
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
                    out.push(SketchEntity::Line { id: id.clone(), a: prev, b: end_p });
                    if close_hit {
                        self.draft_pts.clear();
                        self.finish_with_auto_constraints(ents, out, &[id], sketch, tol, i18n.t("msg.sketch.polyline_closed").into())
                    } else {
                        self.draft_pts.push(end_p);
                        self.finish_with_auto_constraints(ents, out, &[id], sketch, tol, i18n.t("msg.sketch.polyline_added").into())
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
                    let new_ids = vec![id.clone()];
                    let Some(arc) = arc_from_3(p0, p, p1, id) else {
                        self.draft_pts.clear();
                        return SketchClickAction::Err(i18n.t("err.sketch.arc3_collinear").into());
                    };
                    let mut out = ents.to_vec();
                    out.push(arc);
                    self.draft_pts.clear();
                    self.finish_with_auto_constraints(ents, out, &new_ids, sketch, tol, i18n.t("msg.sketch.arc3_done").into())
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
                    let new_ids = vec![id.clone()];
                    let Some(arc) = arc_center(c, s, p, id) else {
                        self.draft_pts.clear();
                        return SketchClickAction::Err(i18n.t("err.sketch.arcc_small").into());
                    };
                    let mut out = ents.to_vec();
                    out.push(arc);
                    self.draft_pts.clear();
                    self.finish_with_auto_constraints(ents, out, &new_ids, sketch, tol, i18n.t("msg.sketch.arcc_done").into())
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
                    let new_ids: Vec<String> = poly.iter().map(|e| entity_id(e).to_owned()).collect();
                    out.extend(poly);
                    self.draft_pts.clear();
                    self.finish_with_auto_constraints(ents, out, &new_ids, sketch, tol, i18n.t_args("msg.sketch.polygon_done", &[("n", &n.to_string())]))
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
            SketchTool::Dimension => self.dim_click(ents, &sketch.constraints, p, tol, i18n),
        }
    }

    /// Stage 3：剛畫好的圖元 commit 前，先對新圖元提議自動約束（見 `collect_auto_constraints`）。
    /// 有提議就回 `UpdateEntitiesWithConstraints`，沒有就回一般的 `UpdateEntities`。
    fn finish_with_auto_constraints(
        &self,
        before: &[SketchEntity],
        after: Vec<SketchEntity>,
        new_ids: &[String],
        sketch: &SketchNode,
        tol: f64,
        msg: String,
    ) -> SketchClickAction {
        let cons = collect_auto_constraints(before, &after, new_ids, &sketch.constraints, tol);
        if cons.is_empty() {
            SketchClickAction::UpdateEntities(after, msg)
        } else {
            SketchClickAction::UpdateEntitiesWithConstraints(after, cons, msg)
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

        self.dim_preview(entities, &to_w, out_lines, out_pts);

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
                        text: format!("{} × {} {}", self.unit.format_mm(w), self.unit.format_mm(h), self.unit.code()),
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
    /// `selected` 是目前選中的圖元（帶型別，供約束按鈕過濾用），`constraints` 是草圖已有的約束。
    pub fn toolbar_ui(
        &mut self,
        ui: &mut Ui,
        entity_count: usize,
        region_count: usize,
        selected: &[SketchEntity],
        constraints: &[SketchConstraint],
        i18n: &I18n,
    ) -> SketchUiAction {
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
                        SketchTool::Dimension,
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
                            let (v, _) = num_field_length(ui, i18n.t("panel.sketch.radius"), &mut self.fillet_buf, 44.0, self.unit);
                            if let Some(r) = v && r > 0.05 {
                                self.fillet_radius = r;
                            }
                        }
                        SketchTool::Offset => {
                            ui.separator();
                            let (v, _) = num_field_length(ui, i18n.t("panel.sketch.offset"), &mut self.offset_buf, 44.0, self.unit);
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
                    if toolbar_button(ui, i18n.t("tool.smartscale.label"), false)
                        .on_hover_text(i18n.t("tool.ctx_smartscale_sketch.tip"))
                        .clicked()
                    {
                        act = SketchUiAction::SmartScale;
                    }
                    if ui.button(i18n.t("panel.sketch.finish")).clicked() {
                        act = SketchUiAction::Finish;
                    }
                });
                // ---- v0.24 約束區（交接文件階段 2）：第二列是約束狀態、符號顯示模式、
                // 推斷的關係與「進階約束」；選取圖元時多一列情境列（可加的關係＋已有的）。
                // 尺寸改用智慧尺寸工具，固定 11 顆約束按鈕收進「進階約束」。 ----
                if let a @ SketchUiAction::SetConstraintEnabled { .. } = self.constraint_status_ui(ui, constraints, i18n) {
                    act = a;
                }
                if self.tool == SketchTool::Select {
                    let a = self.context_row_ui(ui, selected, constraints, i18n);
                    if !matches!(a, SketchUiAction::None) {
                        act = a;
                    }
                }
                if self.show_advanced {
                    let applicable = applicable_for(selected, constraints);
                    ui.horizontal_wrapped(|ui| {
                        for kind in CONSTRAINT_KINDS {
                            let enabled = applicable.contains(&kind);
                            let label = format!("{} {}", constraint_glyph(kind), constraint_label(kind, i18n));
                            let btn = egui::Button::new(egui::RichText::new(label).size(13.0))
                                .min_size(egui::vec2(52.0, 32.0));
                            let resp = ui.add_enabled(enabled, btn).on_hover_text(if enabled {
                                constraint_label(kind, i18n).to_owned()
                            } else {
                                i18n.t("panel.sketch.constraint_pick_hint").to_owned()
                            });
                            if resp.clicked()
                                && let Some(c) = build_manual_constraint(kind, selected)
                            {
                                act = SketchUiAction::AddConstraint(c);
                            }
                        }
                    });
                }
                // ---- 邊長拉伸列（單選一條線段時）：輸入邊長套用
                // （起點固定、終點沿邊移動；有尺寸約束同步改值），
                // 或直接拖端點／拖邊拉伸（見 hint）。 ----
                if let [SketchEntity::Line { id, a, b }] = selected {
                    let cur_len = dist2(*a, *b);
                    if self.edge_len_id.as_deref() != Some(id.as_str()) {
                        self.edge_len_id = Some(id.clone());
                        self.edge_len_buf = self.unit.format_mm(cur_len);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let (v, resp) = num_field_length(
                            ui,
                            i18n.t("panel.sketch.edge_length"),
                            &mut self.edge_len_buf,
                            56.0,
                            self.unit,
                        );
                        if let Some(length) = v {
                            if length > 0.0 {
                                act = SketchUiAction::StretchEdge {
                                    entity_id: id.clone(),
                                    length,
                                };
                            }
                        } else if !resp.has_focus()
                            && geom::units::parse_length(&self.edge_len_buf, self.unit)
                                .is_some_and(|cur| (cur - cur_len).abs() > 1e-9)
                        {
                            self.edge_len_buf = self.unit.format_mm(cur_len);
                        }
                        ui.label(
                            egui::RichText::new(i18n.t("panel.sketch.edge_stretch_hint"))
                                .size(11.5)
                                .color(LIGHT_CAD.muted),
                        );
                    });
                }
                if selected.is_empty() && self.show_advanced {
                    ui.label(
                        egui::RichText::new(i18n.t("panel.sketch.constraint_pick_hint"))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                }
                // ---- 點草圖上約束符號後的小窗：停用／啟用、刪除、改尺寸 ----
                if let Some(popup_id) = self.constraint_popup.clone() {
                    match constraints.iter().find(|c| c.id() == popup_id) {
                        Some(c) => {
                            let c = c.clone();
                            Frame::new()
                                .fill(Color32::WHITE)
                                .stroke(Stroke::new(1.0, LIGHT_CAD.accent))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let mut summary =
                                            egui::RichText::new(constraint_summary(&c, i18n, self.unit)).size(12.5);
                                        if !c.is_enabled() {
                                            summary = summary.strikethrough().weak();
                                        }
                                        ui.label(summary);
                                        if let Some(a) = dim_field_ui(&mut self.dim_bufs, ui, &c, self.unit) {
                                            act = a;
                                        }
                                        if c.is_dimension() {
                                            let (key, reference) = if c.is_reference() {
                                                ("panel.sketch.constraint_to_driving", false)
                                            } else {
                                                ("panel.sketch.constraint_to_reference", true)
                                            };
                                            if ui
                                                .add(egui::Button::new(i18n.t(key)).min_size(egui::vec2(52.0, 32.0)))
                                                .clicked()
                                            {
                                                act = SketchUiAction::SetReference {
                                                    constraint_id: c.id().to_owned(),
                                                    reference,
                                                };
                                            }
                                        }
                                        let toggle_label = if c.is_enabled() {
                                            i18n.t("panel.sketch.constraint_disable")
                                        } else {
                                            i18n.t("panel.sketch.constraint_enable")
                                        };
                                        if ui
                                            .add(egui::Button::new(toggle_label).min_size(egui::vec2(52.0, 32.0)))
                                            .clicked()
                                        {
                                            act = SketchUiAction::SetConstraintEnabled {
                                                constraint_id: c.id().to_owned(),
                                                enabled: !c.is_enabled(),
                                            };
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(i18n.t("panel.sketch.constraint_delete"))
                                                    .min_size(egui::vec2(52.0, 32.0)),
                                            )
                                            .clicked()
                                        {
                                            self.constraint_popup = None;
                                            act = SketchUiAction::RemoveConstraint(c.id().to_owned());
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(i18n.t("panel.sketch.constraint_close"))
                                                    .min_size(egui::vec2(52.0, 32.0)),
                                            )
                                            .clicked()
                                        {
                                            self.constraint_popup = None;
                                        }
                                    });
                                });
                        }
                        // 約束已被刪（或換了草圖）：小窗自己關掉。
                        None => self.constraint_popup = None,
                    }
                }
                // ---- 已有約束清單（備用總覽）：預設收合，展開也限高捲動，
                // 不再像舊版十幾列常駐蓋住整個畫面。 ----
                if self.show_advanced && !constraints.is_empty() {
                    self.dim_bufs.retain(|k, _| constraints.iter().any(|c| c.id() == k));
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for c in constraints {
                            ui.horizontal(|ui| {
                                let mut enabled = c.is_enabled();
                                if ui
                                    .checkbox(&mut enabled, "")
                                    .on_hover_text(i18n.t("panel.sketch.constraint_enabled"))
                                    .changed()
                                {
                                    act = SketchUiAction::SetConstraintEnabled {
                                        constraint_id: c.id().to_owned(),
                                        enabled,
                                    };
                                }
                                let mut summary = egui::RichText::new(constraint_summary(c, i18n, self.unit))
                                    .size(11.5)
                                    .color(LIGHT_CAD.muted);
                                if !c.is_enabled() {
                                    summary = summary.strikethrough().weak();
                                }
                                ui.label(summary);
                                if ui.small_button("✕").clicked() {
                                    if self.constraint_popup.as_deref() == Some(c.id()) {
                                        self.constraint_popup = None;
                                    }
                                    act = SketchUiAction::RemoveConstraint(c.id().to_owned());
                                }
                                if let Some(a) = dim_field_ui(&mut self.dim_bufs, ui, c, self.unit) {
                                    act = a;
                                }
                            });
                        }
                    });
                }
                // 畫圖工具下也常駐一行修改入口提示：端點修改只在「選取」
                // 工具，沒寫出來使用者找不到（邊長欄位也要先選線段）。
                if self.tool != SketchTool::Select && entity_count > 0 {
                    ui.label(
                        egui::RichText::new(i18n.t("panel.sketch.edit_hint"))
                            .size(11.5)
                            .color(LIGHT_CAD.muted),
                    );
                }
                ui.label(
                    egui::RichText::new(self.tool.hint(self.hint_step(), i18n))
                        .size(11.5)
                        .color(LIGHT_CAD.muted),
                );
            });
        act
    }
}

// ---------------------------------------------------------------------------
// Stage 5 拖動求解（v0.18）：拖端點即時求解（選 2）＋拖本體放開時求解（選 3）
// ---------------------------------------------------------------------------

/// 拖曳的三種手勢：抓端點（即時求解）、抓線段邊拉伸、抓其他圖元本體平移。
#[derive(Clone, Debug)]
pub enum SketchDragKind {
    /// 拖某個可參照點（Line 端點、Circle／Arc 圓心、Arc 端點）。
    Endpoint(PointRef),
    /// 拖線段本體沿邊方向拉伸：抓取點較近的那端移動、另一端固定，
    /// 邊長隨拖曳的沿邊位移增減（垂直位移不移動線段）。
    Edge { entity_id: String, moving: EndPoint },
    /// 拖某個圖元本體（非端點、非線段），整顆平移。
    Body { entity_id: String },
}

/// 一次草圖拖曳的狀態。`backup` 是拖動前的圖元（undo 一次回到這裡）；
/// `last_good` 是目前預覽／上一個求解收斂的狀態（端點拖曳每步都解過，
/// 本體拖曳放開前只是平移後的預覽、還沒解過）。
#[derive(Clone, Debug)]
pub struct SketchDrag {
    pub kind: SketchDragKind,
    pub backup: Vec<SketchEntity>,
    pub last_good: Vec<SketchEntity>,
    pub start_local: [f64; 2],
    /// 本體拖曳的吸附錨點（拖動起點對應的參考點）：抓到被拖圖元的端點／
    /// 圓心／中點就用那個點，否則就是抓取點本身（`start_local`）。拖曳中錨點
    /// 的當前位置（`body_anchor + 總位移`）過吸附，位移量以吸附後的差值為準。
    /// 端點拖曳不用這個欄位（填 `start_local` 佔位）。
    pub body_anchor: [f64; 2],
    /// 同一次拖曳內求解失敗的 toast 只跳一次（成功一步後重置，可再跳）。
    pub failed_toast_shown: bool,
}

/// 拖曳放開時的結果：只有 `Commit` 需要寫一個 Command。
#[derive(Clone, Debug)]
pub enum SketchDragEnd {
    /// 沒動（或拖回原位），什麼都不寫。
    NoChange,
    /// 寫這一組圖元（一個 `Command::SetSketchEntities`，undo 一次回到拖動前）。
    Commit(Vec<SketchEntity>),
    /// 邊拉伸放開：寫一個 `Command::StretchSketchEdge`（圖元＋尺寸約束
    /// 同步一起寫、undo 一次回到拖動前），邊長以預覽的最終長度為準。
    CommitEdge { entity_id: String, length: f64, moving: EndPoint },
    /// 放開時求解失敗：已還原拖動前狀態，附 toast 文字。
    Failed(String),
}

impl SketchSession {
    /// 拖曳中有沒有正在顯示的預覽圖元（`build_overlays` 用它取代 doc 圖元顯示）。
    pub fn drag_preview(&self) -> Option<&[SketchEntity]> {
        self.drag.as_ref().map(|d| d.last_good.as_slice())
    }

    /// 是否正在拖曳草圖圖元。
    pub fn drag_active(&self) -> bool {
        self.drag.is_some()
    }

    /// 拖曳開始：端點優先於本體（`find_point_near` 位置反查，容差與
    /// `on_click` 的 Select 判定一致）。命中才回傳 true；沒命中、或已有
    /// 拖曳進行中，回傳 false（呼叫端照常走點擊流程）。
    /// 命中時把被拖圖元設為選取，拖曳高亮才跟得上。
    pub fn drag_start(&mut self, entities: &[SketchEntity], local: [f64; 2], tol: f64) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if let Some(pr) = find_point_near(entities, local, tol) {
            let id = pr.entity.clone();
            self.selected_entity_id = Some(id.clone());
            self.selected_entity_ids = vec![id];
            self.drag = Some(SketchDrag {
                kind: SketchDragKind::Endpoint(pr),
                backup: entities.to_vec(),
                last_good: entities.to_vec(),
                start_local: local,
                body_anchor: local,
                failed_toast_shown: false,
            });
            return true;
        }
        if let Some(e) = nearest_entity(entities, local, tol) {
            let id = entity_id(e).to_owned();
            self.selected_entity_id = Some(id.clone());
            self.selected_entity_ids = vec![id.clone()];
            // 線段本體：邊拉伸（抓取點較近的那端移動、另一端固定）。
            if let SketchEntity::Line { a, b, .. } = e {
                let moving = if dist2(local, *a) <= dist2(local, *b) {
                    EndPoint::Start
                } else {
                    EndPoint::End
                };
                self.drag = Some(SketchDrag {
                    kind: SketchDragKind::Edge { entity_id: id, moving },
                    backup: entities.to_vec(),
                    last_good: entities.to_vec(),
                    start_local: local,
                    body_anchor: local,
                    failed_toast_shown: false,
                });
                return true;
            }
            // 本體拖曳的吸附錨點：抓取點附近（tol 內）的端點／圓心／中點，
            // 抓不到就用抓取點本身（見 `SketchDrag::body_anchor`）。
            let mut body_anchor = local;
            let mut best_d = tol;
            for sp in snap_points(std::slice::from_ref(e)) {
                let d = dist2(local, sp.p);
                if d <= best_d {
                    best_d = d;
                    body_anchor = sp.p;
                }
            }
            self.drag = Some(SketchDrag {
                kind: SketchDragKind::Body { entity_id: id },
                backup: entities.to_vec(),
                last_good: entities.to_vec(),
                start_local: local,
                body_anchor,
                failed_toast_shown: false,
            });
            return true;
        }
        false
    }

    /// 拖曳中的 pointer move。回傳 `Some` 時呼叫端 toast 一次（已節流）。
    /// 端點：目標點先過吸附（`snap_drag_point`，與畫圖 `sketch_snap` 同一
    /// 優先順序：端點／圓心／中點 → 格點，不吸原點、不吸邊線），再改點後在
    /// 工作副本上跑一次 `solve()`，收斂才接受為新的 `last_good`，不收斂就
    /// 留在 `last_good`（rollback 到上一個好的狀態），不寫 Command。
    /// 本體：錨點（`body_anchor`）的當前位置過吸附，整顆圖元按吸附後的總
    /// 位移平移預覽，不跑 solve（放開時才解一次）。
    /// 吸附開關沿用 `snap_enabled`；Alt 按住時暫停吸附（與畫圖 `update_hover`
    /// 的 `alt_no_snap` 一致）。吸附到的點寫進 `hover_snap`，走畫圖同一套
    /// 顯示（viewport 讀它畫 marker 與標籤）；求解失敗時 marker 仍顯示
    /// 瞄準的吸附點，預覽圖元則留在 `last_good`。
    pub fn drag_move(
        &mut self,
        constraints: &[SketchConstraint],
        local: [f64; 2],
        world: DMat4,
        world_per_px: f32,
        alt_no_snap: bool,
        i18n: &I18n,
    ) -> Option<String> {
        let Some(drag) = self.drag.as_ref() else {
            return None;
        };
        // 1. 先吸附（只讀）：吸附來源是目前的 `last_good`（解過的最新位置），
        //    被拖圖元自己排除。回傳吸附後餵給移動邏輯的座標 `eff_local`，
        //    以及要顯示的吸附點 `hit_local`／種類。
        let snap_on = self.snap_enabled && !alt_no_snap;
        let pt_tol = (world_per_px as f64 * 12.0).max(1.0);
        let (eff_local, hit_local, hit_kind) = match &drag.kind {
            SketchDragKind::Endpoint(pr) => {
                let (t, k) = if snap_on {
                    snap_drag_point(&drag.last_good, &pr.entity, local, pt_tol, self.grid_step_mm)
                } else {
                    (local, SketchSnapKind::Free)
                };
                (t, t, k)
            }
            SketchDragKind::Edge { entity_id, moving } => {
                // 先算未吸附的目標端點（固定端 + 沿邊方向 × 新邊長），
                // 再用同一套吸附（端點／圓心／中點 → 格點，排除自己）
                // 吸目標端點，吸附後在移動邏輯裡投影回邊方向算邊長。
                match edge_drag_target(&drag.backup, entity_id, *moving, drag.start_local, local) {
                    Some(target) if snap_on => {
                        let (t, k) = snap_drag_point(
                            &drag.last_good,
                            entity_id,
                            target,
                            pt_tol,
                            self.grid_step_mm,
                        );
                        (t, t, k)
                    }
                    Some(target) => (target, target, SketchSnapKind::Free),
                    None => (local, local, SketchSnapKind::Free),
                }
            }
            SketchDragKind::Body { entity_id } => {
                if snap_on {
                    let cur_anchor = add2(drag.body_anchor, sub2(local, drag.start_local));
                    let (snapped, k) =
                        snap_drag_point(&drag.last_good, entity_id, cur_anchor, pt_tol, self.grid_step_mm);
                    (
                        add2(drag.start_local, sub2(snapped, drag.body_anchor)),
                        snapped,
                        k,
                    )
                } else {
                    (local, local, SketchSnapKind::Free)
                }
            }
        };
        // 2. 顯示：拖曳中 main.rs 不呼叫 `update_hover`，這裡是 `hover_snap`
        //    的唯一寫入者。
        let hit_world =
            world.transform_point3(DVec3::new(hit_local[0], hit_local[1], 0.0)).as_vec3();
        self.hover_snap = Some(SketchSnapHit { local: hit_local, world: hit_world, kind: hit_kind });
        // 3. 沿用既有的移動＋求解邏輯，只是餵吸附後的座標。
        let Some(drag) = self.drag.as_mut() else {
            return None;
        };
        match &drag.kind {
            SketchDragKind::Endpoint(pr) => {
                let mut cand = drag.last_good.clone();
                if !move_point(&mut cand, pr, eff_local) {
                    return None;
                }
                // pin 被拖點：角落要真的跟到游標位置，不要 lag 在目標後面。
                let r = solve_pinned(&mut cand, constraints, Some(pr));
                if r.converged && r.failed.is_empty() {
                    drag.last_good = cand;
                    drag.failed_toast_shown = false;
                    None
                } else if drag.failed_toast_shown {
                    None
                } else {
                    drag.failed_toast_shown = true;
                    Some(i18n.t("msg.sketch.drag_solve_failed").to_owned())
                }
            }
            SketchDragKind::Edge { entity_id, moving } => {
                // 吸附後的目標端點投影回邊方向，得到新邊長；太短就不動。
                let Some(length) =
                    edge_drag_length(&drag.backup, entity_id, *moving, eff_local)
                else {
                    return None;
                };
                if length < 0.1 {
                    return None;
                }
                let mut cand = drag.last_good.clone();
                let mut cons = constraints.to_vec();
                match stretch_line(&mut cand, &mut cons, entity_id, length, *moving) {
                    Ok(()) => {
                        drag.last_good = cand;
                        drag.failed_toast_shown = false;
                        None
                    }
                    Err(_) if drag.failed_toast_shown => None,
                    Err(_) => {
                        drag.failed_toast_shown = true;
                        Some(i18n.t("msg.sketch.drag_solve_failed").to_owned())
                    }
                }
            }
            SketchDragKind::Body { entity_id } => {
                let d = sub2(eff_local, drag.start_local);
                let mut preview = drag.backup.clone();
                if !translate_entity(&mut preview, entity_id, d) {
                    return None;
                }
                drag.last_good = preview;
                drag.failed_toast_shown = false;
                None
            }
        }
    }

    /// 拖曳放開：端點拖曳的 `last_good` 已逐歩解過，直接 commit；
    /// 本體拖曳在這裡跑一次 `solve()`，收斂才 commit，失敗還原＋toast。
    /// 沒變化（或拖回原位）回傳 `NoChange`，不寫 Command。
    pub fn drag_end(&mut self, constraints: &[SketchConstraint], i18n: &I18n) -> SketchDragEnd {
        let Some(drag) = self.drag.take() else {
            return SketchDragEnd::NoChange;
        };
        // 拖曳結束：拖曳中的吸附 marker 清掉，交還給 `update_hover`
        // （下次 hover 移動時重算）；commit／undo 語意不變。
        self.hover_snap = None;
        match drag.kind {
            SketchDragKind::Endpoint(_) => {
                if drag.last_good == drag.backup {
                    SketchDragEnd::NoChange
                } else {
                    SketchDragEnd::Commit(drag.last_good)
                }
            }
            SketchDragKind::Edge { entity_id: edge_id, moving } => {
                if drag.last_good == drag.backup {
                    return SketchDragEnd::NoChange;
                }
                // 以預覽最終邊長 commit（session 會同步尺寸約束一起寫）。
                let length = drag
                    .last_good
                    .iter()
                    .find(|e| entity_id(e) == edge_id)
                    .and_then(|e| match e {
                        SketchEntity::Line { a, b, .. } => Some(dist2(*a, *b)),
                        _ => None,
                    });
                match length {
                    Some(length) if length > 0.0 => SketchDragEnd::CommitEdge {
                        entity_id: edge_id,
                        length,
                        moving,
                    },
                    _ => SketchDragEnd::NoChange,
                }
            }
            SketchDragKind::Body { .. } => {
                if drag.last_good == drag.backup {
                    return SketchDragEnd::NoChange;
                }
                let mut ents = drag.last_good;
                let r = solve(&mut ents, constraints);
                if r.converged && r.failed.is_empty() {
                    SketchDragEnd::Commit(ents)
                } else {
                    SketchDragEnd::Failed(i18n.t("msg.sketch.drag_body_solve_failed").to_owned())
                }
            }
        }
    }

    /// Esc 取消拖曳：丟掉預覽、回到拖動前（doc 本來就沒動過，不用還原寫入），
    /// 拖曳中的吸附 marker 一併清掉。
    pub fn drag_cancel(&mut self) -> bool {
        if self.drag.take().is_some() {
            self.hover_snap = None;
            true
        } else {
            false
        }
    }
}

/// 邊拉伸的幾何：從 `backup` 讀線段，固定端與沿邊方向（固定端→移動端）。
fn edge_drag_frame(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
) -> Option<([f64; 2], [f64; 2], f64)> {
    let (a, b) = backup.iter().find(|e| entity_id_of(e) == entity_id).and_then(|e| match e {
        SketchEntity::Line { a, b, .. } => Some((*a, *b)),
        _ => None,
    })?;
    let (fixed, cur) = match moving {
        EndPoint::Start => (b, a),
        _ => (a, b),
    };
    let dir = sub2(cur, fixed);
    let len = dist2(fixed, cur);
    if len < 1e-12 {
        return None;
    }
    Some((fixed, [dir[0] / len, dir[1] / len], len))
}

/// 邊拉伸未吸附的目標端點：邊長 = 原邊長 + 拖曳位移的沿邊分量。
fn edge_drag_target(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
    start_local: [f64; 2],
    local: [f64; 2],
) -> Option<[f64; 2]> {
    let (fixed, dir, len) = edge_drag_frame(backup, entity_id, moving)?;
    let delta = sub2(local, start_local);
    let new_len = len + dot2(delta, dir);
    Some(add2(fixed, [dir[0] * new_len, dir[1] * new_len]))
}

/// 吸附後的目標端點投影回邊方向，得到新邊長。
fn edge_drag_length(
    backup: &[SketchEntity],
    entity_id: &str,
    moving: EndPoint,
    snapped_target: [f64; 2],
) -> Option<f64> {
    let (fixed, dir, _) = edge_drag_frame(backup, entity_id, moving)?;
    Some(dot2(sub2(snapped_target, fixed), dir))
}

/// 圖元 id（`entity_id` 名稱已被參數遮蔽時用這個）。
fn entity_id_of(e: &SketchEntity) -> &str {
    entity_id(e)
}

/// 移動一個可參照點（拖端點用）。與 `sketch_constraints` 內部的 `set_point`
/// 同語意：Line 端點直接改；Circle／Arc 圓心是整顆平移；Arc 端點是整顆平移
/// （圓心跟著端點走，角度、半徑不變——§5(d)，繞圓心轉永遠到不了目標點）。
/// Ellipse／Spline 沒有可參照點，回傳 false。
fn move_point(ents: &mut [SketchEntity], r: &PointRef, v: [f64; 2]) -> bool {
    let Some(e) = ents.iter_mut().find(|e| entity_id(e) == r.entity) else {
        return false;
    };
    match (e, r.point) {
        (SketchEntity::Line { a, .. }, EndPoint::Start) => *a = v,
        (SketchEntity::Line { b, .. }, EndPoint::End) => *b = v,
        (SketchEntity::Circle { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, .. }, EndPoint::Center) => *c = v,
        (SketchEntity::Arc { c, r, a0, .. }, EndPoint::Start) => {
            let cur = polar2(*c, *r, *a0);
            *c = add2(*c, sub2(v, cur));
        }
        (SketchEntity::Arc { c, r, a1, .. }, EndPoint::End) => {
            let cur = polar2(*c, *r, *a1);
            *c = add2(*c, sub2(v, cur));
        }
        _ => return false,
    }
    true
}

/// 整顆平移一個圖元（拖本體用；Ellipse／Spline 也允許平移預覽，
/// 但它們不參與求解，放開時的 `solve()` 會跳過它們）。
fn translate_entity(ents: &mut [SketchEntity], id: &str, d: [f64; 2]) -> bool {
    let Some(e) = ents.iter_mut().find(|e| entity_id(e) == id) else {
        return false;
    };
    match e {
        SketchEntity::Line { a, b, .. } => {
            *a = add2(*a, d);
            *b = add2(*b, d);
        }
        SketchEntity::Circle { c, .. } => *c = add2(*c, d),
        SketchEntity::Arc { c, .. } => *c = add2(*c, d),
        SketchEntity::Ellipse { c, .. } => *c = add2(*c, d),
        SketchEntity::Spline { pts, .. } => {
            for p in pts.iter_mut() {
                *p = add2(*p, d);
            }
        }
    }
    true
}

fn mul_half(v: [f64; 2]) -> [f64; 2] {
    [v[0] * 0.5, v[1] * 0.5]
}

// ---------------------------------------------------------------------------
// Stage 3 自動約束（v0.18）：畫圖時吸附到什麼，就自動生什麼約束
// ---------------------------------------------------------------------------

/// 某個圖元上能被約束參照的點（Line 起／終點、Circle 圓心、Arc 圓心／起／終點）。
/// Ellipse／Spline 不參與求解，回傳空。
pub(crate) fn entity_points(e: &SketchEntity) -> Vec<(EndPoint, [f64; 2])> {
    match e {
        SketchEntity::Line { a, b, .. } => vec![(EndPoint::Start, *a), (EndPoint::End, *b)],
        SketchEntity::Circle { c, .. } => vec![(EndPoint::Center, *c)],
        SketchEntity::Arc { c, r, a0, a1, .. } => vec![
            (EndPoint::Center, *c),
            (EndPoint::Start, polar2(*c, *r, *a0)),
            (EndPoint::End, polar2(*c, *r, *a1)),
        ],
        _ => vec![],
    }
}

pub(crate) fn point_str(p: EndPoint) -> &'static str {
    match p {
        EndPoint::Start => "start",
        EndPoint::End => "end",
        EndPoint::Center => "center",
    }
}

/// 對剛畫好的圖元提議自動約束（呼叫端再走 `Command::AddConstraint` 寫入）。
/// `before` 是畫之前的圖元（找吸附來源用，排除新圖元自己），`after` 是含新圖元的
/// 完整清單，`new_ids` 是剛畫好的圖元 id，`existing` 是草圖已有的約束。
/// 規則：
/// - 新端點吸到舊端點／圓心 → Coincident（`find_point_near` 位置反查，查不到不生；
///   原點假 End 沒有對應圖元，自然不生——§5(l)）。
/// - 新圖元之間端點重合 → Coincident（矩形封閉、聚合線接頭用）。
/// - 新線接近水平／垂直（角度容差 2°，§5(j)）→ Horizontal／Vertical。
/// 每條候選先在副本上 `would_conflict` 過一遍，打架的不要；id 重複的也不要。
fn collect_auto_constraints(
    before: &[SketchEntity],
    after: &[SketchEntity],
    new_ids: &[String],
    existing: &[SketchConstraint],
    tol: f64,
) -> Vec<SketchConstraint> {
    let mut accepted: Vec<SketchConstraint> = Vec::new();
    // 1. 新端點吸到舊圖元 → Coincident；新圓心吸到舊端點／圓心 → Coincident。
    for id in new_ids {
        let Some(e) = after.iter().find(|e| entity_id(e) == id) else { continue };
        for (end, p) in entity_points(e) {
            if let Some(snapped) = find_point_near(before, p, tol)
                && snapped.entity != *id
            {
                let c = auto_coincident(id, end, snapped);
                if !accepted.iter().any(|x| x.id() == c.id()) {
                    let mut cons = existing.to_vec();
                    cons.extend(accepted.iter().cloned());
                    if !would_conflict(after, &cons, &c) {
                        accepted.push(c);
                    }
                }
            }
        }
    }
    // 2. 新圖元之間端點重合 → Coincident（矩形四角、聚合線接頭）。
    for (i, a) in new_ids.iter().enumerate() {
        for b in new_ids.iter().skip(i + 1) {
            let (Some(ea), Some(eb)) = (
                after.iter().find(|e| entity_id(e) == a),
                after.iter().find(|e| entity_id(e) == b),
            ) else { continue };
            for (pa, qa) in entity_points(ea) {
                for (pb, qb) in entity_points(eb) {
                    if dist2(qa, qb) <= tol {
                        let c = SketchConstraint::Coincident {
                            enabled: true,
                            id: format!("c_auto_{a}_{}_{b}_{}", point_str(pa), point_str(pb)),
                            a: PointRef { entity: a.clone(), point: pa },
                            b: PointRef { entity: b.clone(), point: pb },
                        };
                        if !accepted.iter().any(|x| x.id() == c.id()) {
                            let mut cons = existing.to_vec();
                            cons.extend(accepted.iter().cloned());
                            if !would_conflict(after, &cons, &c) {
                                accepted.push(c);
                            }
                        }
                    }
                }
            }
        }
    }
    // 3. 新線接近水平／垂直 → Horizontal／Vertical（角度容差 2°）。
    for id in new_ids {
        if let Some(SketchEntity::Line { a, b, .. }) = after.iter().find(|e| entity_id(e) == id)
            && let Some(c) = auto_orientation(id, *a, *b, 2f64.to_radians())
            && !accepted.iter().any(|x| x.id() == c.id())
        {
            let mut cons = existing.to_vec();
            cons.extend(accepted.iter().cloned());
            if !would_conflict(after, &cons, &c) {
                accepted.push(c);
            }
        }
    }
    accepted
}

// ---------------------------------------------------------------------------
// Stage 4 手動約束（v0.18）：工具列只顯示當前選取能用的約束
// ---------------------------------------------------------------------------


/// 約束圖示列的固定順序（IronCAD 式：位置不隨選取變動，不能用的灰掉）。
pub const CONSTRAINT_KINDS: [&str; 11] = [
    "coincident",
    "horizontal",
    "vertical",
    "parallel",
    "perpendicular",
    "tangent",
    "equal",
    "point_on_line",
    "distance",
    "angle",
    "radius",
];

/// 每種約束的符號（圖示列按鈕與草圖上的小符號共用，停用時由呼叫端灰掉＋刪除線）。
/// 圖示圖集（ui-kit icons）沒有約束圖示、加圖要改二進位圖集，所以用字元符號；
/// 既有約束摘要本來就用 ∥／⊥／∈／↔，字型覆蓋一致。
pub fn constraint_glyph(kind: &str) -> &'static str {
    match kind {
        "coincident" => "⊙",
        "horizontal" => "━",
        "vertical" => "┃",
        "parallel" => "∥",
        "perpendicular" => "⊥",
        "tangent" => "◯",
        "equal" => "＝",
        "point_on_line" => "∈",
        "distance" => "↔",
        "angle" => "∠",
        "radius" => "R",
        _ => "？",
    }
}

pub(crate) fn constraint_kind(c: &SketchConstraint) -> &'static str {
    match c {
        SketchConstraint::Coincident { .. } => "coincident",
        SketchConstraint::Horizontal { .. } => "horizontal",
        SketchConstraint::Vertical { .. } => "vertical",
        SketchConstraint::Parallel { .. } => "parallel",
        SketchConstraint::Perpendicular { .. } => "perpendicular",
        SketchConstraint::Tangent { .. } => "tangent",
        SketchConstraint::Equal { .. } => "equal",
        SketchConstraint::PointOnLine { .. } => "point_on_line",
        SketchConstraint::Distance { .. } => "distance",
        SketchConstraint::Angle { .. } => "angle",
        SketchConstraint::Radius { .. } => "radius",
    }
}

/// 尺寸約束的數字欄位（清單與點符號小窗共用；Angle 顯示度，寫入時轉弧度）。
/// 不是尺寸約束、或值沒改時回傳 `None`。
pub(crate) fn dim_field_ui(
    bufs: &mut std::collections::HashMap<String, String>,
    ui: &mut Ui,
    c: &SketchConstraint,
    unit: LengthUnit,
) -> Option<SketchUiAction> {
    let (display, _) = dim_display(c)?;
    let is_angle = matches!(c, SketchConstraint::Angle { .. });
    let buf = bufs.entry(c.id().to_owned()).or_insert_with(|| {
        if is_angle { format!("{display:.2}") } else { unit.format_mm(display) }
    });
    let (v, resp) = ui
        .add_enabled_ui(c.is_driving(), |ui| {
            if is_angle {
                num_field_unit(ui, "", buf, 44.0, "°")
            } else {
                num_field_length(ui, "", buf, 44.0, unit)
            }
        })
        .inner;
    if let Some(v) = v {
        let value = if is_angle { v.to_radians() } else { v };
        return Some(SketchUiAction::UpdateDimension { constraint_id: c.id().to_owned(), value });
    }
    if !resp.has_focus() {
        let cur = if is_angle {
            buf.trim().parse::<f64>().ok()
        } else {
            geom::units::parse_length(buf, unit)
        };
        if cur.is_some_and(|cur| (cur - display).abs() > 1e-9) {
            *buf = if is_angle { format!("{display:.2}") } else { unit.format_mm(display) };
        }
    }
    None
}

/// 草圖畫面上的一個約束小符號（v0.20.5）：錨在相關圖元旁，點了開小窗
/// （停用／啟用／刪除／改尺寸）。`stack` 是同錨點符號的序號，呼叫端用它
/// 把符號錯開排，避免重合約束在同一角落疊成一團點不到。
#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintBadge {
    pub constraint_id: String,
    /// 草圖局部座標的錨點。
    pub local: [f64; 2],
    /// 符號文字；尺寸約束直接顯示數值（如 `↔20.00`、`∠30.0°`、`R10.00`）。
    pub text: String,
    pub enabled: bool,
    pub stack: usize,
    /// hover 提示（約束摘要）。
    pub summary: String,
    /// 尺寸約束（數字一律顯示，不受符號顯示模式影響）。
    pub dimension: bool,
    /// 參考尺寸（灰色、括號）。
    pub reference: bool,
    /// 參照到的圖元（「只看選取」模式過濾用）。
    pub entities: Vec<String>,
}

pub(crate) fn entity_by_id<'a>(entities: &'a [SketchEntity], id: &str) -> Option<&'a SketchEntity> {
    entities.iter().find(|e| entity_id(e) == id)
}

pub(crate) fn point_ref_pos(entities: &[SketchEntity], pr: &PointRef) -> Option<[f64; 2]> {
    let e = entity_by_id(entities, &pr.entity)?;
    entity_points(e).into_iter().find(|(p, _)| *p == pr.point).map(|(_, pos)| pos)
}

/// 圖元的代表點（線取中點、圓／弧取圓心），符號錨點用。
pub(crate) fn entity_anchor(entities: &[SketchEntity], id: &str) -> Option<[f64; 2]> {
    match entity_by_id(entities, id)? {
        SketchEntity::Line { a, b, .. } => Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]),
        SketchEntity::Circle { c, .. } | SketchEntity::Arc { c, .. } => Some(*c),
        _ => None,
    }
}

pub(crate) fn mid2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// 全部約束的畫面符號。成對約束（平行／垂直／相切／相等）在兩個圖元旁各放
/// 一個，同 id、點哪個都開同一條的小窗；參照圖元已不存在的約束不放符號
/// （清單裡仍看得到、刪得掉）。自動約束行為不變，這裡只算呈現位置。
pub fn constraint_badges(
    entities: &[SketchEntity],
    constraints: &[SketchConstraint],
    i18n: &I18n,
    unit: LengthUnit,
) -> Vec<ConstraintBadge> {
    let mut out: Vec<ConstraintBadge> = Vec::new();
    for c in constraints {
        let glyph = constraint_glyph(constraint_kind(c));
        // 參考尺寸不驅動，存的值可能已經過時：顯示目前量到的值，加括號。
        let shown = if c.is_reference() { geom::sketch_constraints::measure(entities, c) } else { c.dimension_value() };
        let is_circle = |id: &str| matches!(entity_by_id(entities, id), Some(SketchEntity::Circle { .. }));
        let text = match (c, shown) {
            (SketchConstraint::Distance { axis, .. }, Some(v)) => {
                let g = if *axis == geom::DimAxis::Vertical { "↕" } else { glyph };
                if c.is_reference() { format!("({})", unit.format_mm(v)) } else { format!("{g}{}", unit.format_mm(v)) }
            }
            (SketchConstraint::Angle { .. }, Some(v)) => {
                if c.is_reference() { format!("({:.1}°)", v.to_degrees()) } else { format!("{glyph}{:.1}°", v.to_degrees()) }
            }
            (SketchConstraint::Radius { circle, .. }, Some(v)) => {
                let t = if is_circle(circle) { format!("Ø{}", unit.format_mm(v * 2.0)) } else { format!("{glyph}{}", unit.format_mm(v)) };
                if c.is_reference() { format!("({t})") } else { t }
            }
            _ => glyph.to_owned(),
        };
        let anchors: Vec<[f64; 2]> = match c {
            SketchConstraint::Coincident { a, .. } => point_ref_pos(entities, a).into_iter().collect(),
            SketchConstraint::Horizontal { line, .. } | SketchConstraint::Vertical { line, .. } => {
                entity_anchor(entities, line).into_iter().collect()
            }
            SketchConstraint::Parallel { a, b, .. }
            | SketchConstraint::Perpendicular { a, b, .. }
            | SketchConstraint::Tangent { a, b, .. }
            | SketchConstraint::Equal { a, b, .. } => {
                [entity_anchor(entities, a), entity_anchor(entities, b)].into_iter().flatten().collect()
            }
            SketchConstraint::PointOnLine { point, .. } => {
                point_ref_pos(entities, point).into_iter().collect()
            }
            SketchConstraint::Distance { a, b, .. } => match (point_ref_pos(entities, a), point_ref_pos(entities, b)) {
                (Some(pa), Some(pb)) => vec![mid2(pa, pb)],
                _ => vec![],
            },
            SketchConstraint::Angle { a, b, .. } => match (entity_anchor(entities, a), entity_anchor(entities, b)) {
                (Some(pa), Some(pb)) => vec![mid2(pa, pb)],
                _ => vec![],
            },
            SketchConstraint::Radius { circle, .. } => match entity_by_id(entities, circle) {
                // 錨在圓周 45° 處，不跟圓心的重合符號疊在一起。
                Some(SketchEntity::Circle { c: ctr, r, .. }) | Some(SketchEntity::Arc { c: ctr, r, .. }) => {
                    vec![polar2(*ctr, *r, std::f64::consts::FRAC_PI_4)]
                }
                _ => vec![],
            },
        };
        for local in anchors {
            let stack = out.iter().filter(|b: &&ConstraintBadge| dist2(b.local, local) < 0.01).count();
            out.push(ConstraintBadge {
                constraint_id: c.id().to_owned(),
                local,
                text: text.clone(),
                enabled: c.is_enabled(),
                stack,
                summary: constraint_summary(c, i18n, unit),
                dimension: c.is_dimension(),
                reference: c.is_reference(),
                entities: c.entity_ids().into_iter().map(str::to_owned).collect(),
            });
        }
    }
    out
}

pub(crate) fn constraint_label<'a>(kind: &str, i18n: &'a I18n) -> &'a str {
    i18n.t(match kind {
        "coincident" => "panel.sketch.constraint_coincident",
        "horizontal" => "panel.sketch.constraint_horizontal",
        "vertical" => "panel.sketch.constraint_vertical",
        "parallel" => "panel.sketch.constraint_parallel",
        "perpendicular" => "panel.sketch.constraint_perpendicular",
        "tangent" => "panel.sketch.constraint_tangent",
        "equal" => "panel.sketch.constraint_equal",
        "point_on_line" => "panel.sketch.constraint_point_on_line",
        "distance" => "panel.sketch.constraint_distance",
        "angle" => "panel.sketch.constraint_angle",
        "radius" => "panel.sketch.constraint_radius",
        _ => "panel.sketch.constraints",
    })
}

/// 約束清單上的一行摘要（種類＋參照＋尺寸值；Angle 顯示度；參考尺寸加註）。
pub(crate) fn constraint_summary(c: &SketchConstraint, i18n: &I18n, unit: LengthUnit) -> String {
    let base = constraint_summary_base(c, i18n, unit);
    if c.is_reference() { format!("{base} {}", i18n.t("panel.sketch.reference_suffix")) } else { base }
}

fn constraint_summary_base(c: &SketchConstraint, i18n: &I18n, unit: LengthUnit) -> String {
    match c {
        SketchConstraint::Coincident { a, b, .. } => format!(
            "{} {}.{} ↔ {}.{}",
            i18n.t("panel.sketch.constraint_coincident"),
            a.entity,
            point_str(a.point),
            b.entity,
            point_str(b.point)
        ),
        SketchConstraint::Horizontal { line, .. } => {
            format!("{} {line}", i18n.t("panel.sketch.constraint_horizontal"))
        }
        SketchConstraint::Vertical { line, .. } => {
            format!("{} {line}", i18n.t("panel.sketch.constraint_vertical"))
        }
        SketchConstraint::Parallel { a, b, .. } => {
            format!("{} {a} ∥ {b}", i18n.t("panel.sketch.constraint_parallel"))
        }
        SketchConstraint::Perpendicular { a, b, .. } => {
            format!("{} {a} ⊥ {b}", i18n.t("panel.sketch.constraint_perpendicular"))
        }
        SketchConstraint::Tangent { a, b, .. } => {
            format!("{} {a}–{b}", i18n.t("panel.sketch.constraint_tangent"))
        }
        SketchConstraint::Equal { a, b, .. } => {
            format!("{} {a}＝{b}", i18n.t("panel.sketch.constraint_equal"))
        }
        SketchConstraint::PointOnLine { point, line, .. } => format!(
            "{} {}.{} ∈ {line}",
            i18n.t("panel.sketch.constraint_point_on_line"),
            point.entity,
            point_str(point.point)
        ),
        SketchConstraint::Distance { a, b, value, .. } => format!(
            "{} {}.{}–{}.{} = {} {}",
            i18n.t("panel.sketch.constraint_distance"),
            a.entity,
            point_str(a.point),
            b.entity,
            point_str(b.point),
            unit.format_mm(*value),
            unit.code()
        ),
        SketchConstraint::Angle { a, b, value, .. } => format!(
            "{} {a}–{b} = {:.1}°",
            i18n.t("panel.sketch.constraint_angle"),
            value.to_degrees()
        ),
        SketchConstraint::Radius { circle, value, .. } => format!(
            "{} {circle} = {} {}",
            i18n.t("panel.sketch.constraint_radius"),
            unit.format_mm(*value),
            unit.code()
        ),
    }
}

/// 尺寸約束在工具列顯示的值（Angle 顯示度，其餘顯示 mm）與單位。
pub(crate) fn dim_display(c: &SketchConstraint) -> Option<(f64, &'static str)> {
    match c {
        SketchConstraint::Distance { value, .. } => Some((*value, "mm")),
        SketchConstraint::Angle { value, .. } => Some((value.to_degrees(), "°")),
        SketchConstraint::Radius { value, .. } => Some((*value, "mm")),
        _ => None,
    }
}

/// 這個選取組合能加哪些約束（依圖元型別過濾，且同一組圖元已有的不重複顯示）。
pub(crate) fn applicable_for(selected: &[SketchEntity], existing: &[SketchConstraint]) -> Vec<&'static str> {
    let ids: Vec<String> = selected.iter().map(|e| entity_id(e).to_owned()).collect();
    SketchConstraint::applicable(&ids)
        .into_iter()
        .filter(|kind| kind_applies(kind, selected) && !has_same_constraint(kind, selected, existing))
        .collect()
}

fn kind_applies(kind: &str, selected: &[SketchEntity]) -> bool {
    let is_line = |e: &SketchEntity| matches!(e, SketchEntity::Line { .. });
    let is_circle = |e: &SketchEntity| matches!(e, SketchEntity::Circle { .. } | SketchEntity::Arc { .. });
    let has_point =
        |e: &SketchEntity| matches!(e, SketchEntity::Line { .. } | SketchEntity::Circle { .. } | SketchEntity::Arc { .. });
    match (kind, selected) {
        ("horizontal", [e]) | ("vertical", [e]) => is_line(e),
        ("radius", [e]) => is_circle(e),
        ("coincident", [a, b]) => has_point(a) && has_point(b),
        ("parallel", [a, b]) | ("perpendicular", [a, b]) | ("angle", [a, b]) => is_line(a) && is_line(b),
        ("tangent", [a, b]) => {
            (is_line(a) && is_circle(b)) || (is_circle(a) && is_line(b)) || (is_circle(a) && is_circle(b))
        }
        ("equal", [a, b]) => (is_line(a) && is_line(b)) || (is_circle(a) && is_circle(b)),
        ("point_on_line", [a, b]) => (is_line(a) && has_point(b)) || (is_line(b) && has_point(a)),
        ("distance", [a, b]) => has_point(a) && has_point(b),
        _ => false,
    }
}

/// 同一組圖元、同一種約束已經有了，就不要在工具列重複顯示。
fn has_same_constraint(kind: &str, selected: &[SketchEntity], existing: &[SketchConstraint]) -> bool {
    let ids: Vec<&str> = selected.iter().map(|e| entity_id(e)).collect();
    existing.iter().any(|c| match (kind, c) {
        ("coincident", SketchConstraint::Coincident { a, b, .. }) => {
            ids.contains(&a.entity.as_str()) && ids.contains(&b.entity.as_str())
        }
        ("horizontal", SketchConstraint::Horizontal { line, .. }) => ids.contains(&line.as_str()),
        ("vertical", SketchConstraint::Vertical { line, .. }) => ids.contains(&line.as_str()),
        ("parallel", SketchConstraint::Parallel { a, b, .. })
        | ("perpendicular", SketchConstraint::Perpendicular { a, b, .. })
        | ("tangent", SketchConstraint::Tangent { a, b, .. })
        | ("equal", SketchConstraint::Equal { a, b, .. }) => {
            ids.contains(&a.as_str()) && ids.contains(&b.as_str())
        }
        ("point_on_line", SketchConstraint::PointOnLine { point, line, .. }) => {
            ids.contains(&point.entity.as_str()) && ids.contains(&line.as_str())
        }
        ("distance", SketchConstraint::Distance { a, b, .. }) => {
            ids.contains(&a.entity.as_str()) && ids.contains(&b.entity.as_str())
        }
        ("angle", SketchConstraint::Angle { a, b, .. }) => {
            ids.contains(&a.as_str()) && ids.contains(&b.as_str())
        }
        ("radius", SketchConstraint::Radius { circle, .. }) => ids.contains(&circle.as_str()),
        _ => false,
    })
}

/// 兩圖元之間最近的一對可參照點（Coincident／Distance 用），附距離。
fn nearest_points(a: &SketchEntity, b: &SketchEntity) -> Option<(PointRef, PointRef, f64)> {
    let mut best: Option<(f64, PointRef, PointRef)> = None;
    for (pa, qa) in entity_points(a) {
        for (pb, qb) in entity_points(b) {
            let d = dist2(qa, qb);
            if best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                best = Some((
                    d,
                    PointRef { entity: entity_id(a).to_owned(), point: pa },
                    PointRef { entity: entity_id(b).to_owned(), point: pb },
                ));
            }
        }
    }
    best.map(|(d, x, y)| (x, y, d))
}

/// 依工具列按下的約束種類與目前選取，造出一條約束（id 帶圖元，不會撞）。
/// 距離／角度／半徑的初值取目前幾何值，之後在尺寸欄位改。
pub(crate) fn build_manual_constraint(kind: &str, selected: &[SketchEntity]) -> Option<SketchConstraint> {
    match (kind, selected) {
        ("horizontal", [e]) => {
            let id = entity_id(e).to_owned();
            Some(SketchConstraint::Horizontal { enabled: true, id: format!("c_manual_{id}_h"), line: id })
        }
        ("vertical", [e]) => {
            let id = entity_id(e).to_owned();
            Some(SketchConstraint::Vertical { enabled: true, id: format!("c_manual_{id}_v"), line: id })
        }
        ("radius", [e]) => {
            let id = entity_id(e).to_owned();
            let r = match e {
                SketchEntity::Circle { r, .. } | SketchEntity::Arc { r, .. } => *r,
                _ => return None,
            };
            Some(SketchConstraint::Radius { enabled: true, id: format!("c_manual_{id}_r"), circle: id, value: r, reference: false })
        }
        ("coincident", [a, b]) => {
            let (pa, pb, _) = nearest_points(a, b)?;
            Some(SketchConstraint::Coincident {
                enabled: true,
                id: format!("c_manual_{}_{}_{}_{}", pa.entity, point_str(pa.point), pb.entity, point_str(pb.point)),
                a: pa,
                b: pb,
            })
        }
        ("parallel", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Parallel { enabled: true, id: format!("c_manual_{ia}_{ib}_par"), a: ia, b: ib })
        }
        ("perpendicular", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Perpendicular { enabled: true, id: format!("c_manual_{ia}_{ib}_perp"), a: ia, b: ib })
        }
        ("tangent", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Tangent { enabled: true, id: format!("c_manual_{ia}_{ib}_tan"), a: ia, b: ib })
        }
        ("equal", [a, b]) => {
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Equal { enabled: true, id: format!("c_manual_{ia}_{ib}_eq"), a: ia, b: ib })
        }
        ("point_on_line", [a, b]) => {
            let (point_ent, line_id) = if matches!(a, SketchEntity::Line { .. }) {
                (b, entity_id(a).to_owned())
            } else {
                (a, entity_id(b).to_owned())
            };
            let point = match point_ent {
                SketchEntity::Circle { .. } | SketchEntity::Arc { .. } => PointRef {
                    entity: entity_id(point_ent).to_owned(),
                    point: EndPoint::Center,
                },
                SketchEntity::Line { .. } => PointRef {
                    entity: entity_id(point_ent).to_owned(),
                    point: EndPoint::Start,
                },
                _ => return None,
            };
            Some(SketchConstraint::PointOnLine {
                enabled: true,
                id: format!("c_manual_{}_{}_pol", point.entity, line_id),
                point,
                line: line_id,
            })
        }
        ("distance", [a, b]) => {
            let (pa, pb, d) = nearest_points(a, b)?;
            Some(SketchConstraint::Distance {
                enabled: true,
                id: format!("c_manual_{}_{}_{}_{}_dist", pa.entity, point_str(pa.point), pb.entity, point_str(pb.point)),
                a: pa,
                b: pb,
                value: d,
                reference: false,
                axis: geom::DimAxis::Aligned,
            })
        }
        ("angle", [a, b]) => {
            let (SketchEntity::Line { a: a1, b: b1, .. }, SketchEntity::Line { a: a2, b: b2, .. }) = (a, b) else {
                return None;
            };
            let d1 = norm2(sub2(*b1, *a1));
            let d2 = norm2(sub2(*b2, *a2));
            let ang = dot2(d1, d2).clamp(-1.0, 1.0).acos();
            let (ia, ib) = (entity_id(a).to_owned(), entity_id(b).to_owned());
            Some(SketchConstraint::Angle { enabled: true, id: format!("c_manual_{ia}_{ib}_ang"), a: ia, b: ib, value: ang, reference: false })
        }
        _ => None,
    }
}

#[cfg(test)]
mod constraint_ui_tests {
    use super::*;

    fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> SketchEntity {
        SketchEntity::Line { id: id.into(), a, b }
    }

    fn i18n() -> I18n {
        I18n::with_external_dir("zh-TW", None)
    }

    #[test]
    fn badges_anchor_and_stack_at_shared_corner() {
        // 矩形一角：兩條重合＋一條水平，符號錨點與 stack 序號要錯得開。
        let ents = vec![
            line("e_1", [0.0, 0.0], [20.0, 0.0]),
            line("e_2", [20.0, 0.0], [20.0, 10.0]),
            line("e_3", [20.0, 10.0], [0.0, 10.0]),
        ];
        let cons = vec![
            SketchConstraint::Coincident {
                id: "c1".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::End },
                b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
                enabled: true,
            },
            SketchConstraint::Coincident {
                id: "c2".into(),
                a: PointRef { entity: "e_2".into(), point: EndPoint::End },
                b: PointRef { entity: "e_3".into(), point: EndPoint::Start },
                enabled: true,
            },
            SketchConstraint::Horizontal { id: "c3".into(), line: "e_1".into(), enabled: false },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges.len(), 3);
        assert_eq!(badges[0].local, [20.0, 0.0]);
        assert_eq!(badges[0].text, "⊙");
        assert_eq!(badges[0].stack, 0);
        assert_eq!(badges[1].local, [20.0, 10.0]);
        // 水平符號在線中點，停用狀態要帶出來給畫面灰掉。
        assert_eq!(badges[2].local, [10.0, 0.0]);
        assert!(!badges[2].enabled);
    }

    #[test]
    fn badges_stack_same_anchor_and_skip_missing_entity() {
        let ents = vec![line("e_1", [0.0, 0.0], [10.0, 0.0]), line("e_2", [0.0, 5.0], [10.0, 5.0])];
        let cons = vec![
            SketchConstraint::Parallel { id: "p1".into(), a: "e_1".into(), b: "e_2".into(), enabled: true },
            SketchConstraint::Equal { id: "q1".into(), a: "e_1".into(), b: "e_2".into(), enabled: true },
            SketchConstraint::Horizontal { id: "gone".into(), line: "e_99".into(), enabled: true },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        // 成對約束兩個圖元旁各一個；參照遺失的不放。
        assert_eq!(badges.len(), 4);
        assert_eq!(badges.iter().filter(|b| b.constraint_id == "p1").count(), 2);
        // 同錨點（e_1 中點）的第二個符號 stack=1，畫面才錯得開。
        let at_mid: Vec<usize> = badges.iter().filter(|b| b.local == [5.0, 0.0]).map(|b| b.stack).collect();
        assert_eq!(at_mid, vec![0, 1]);
    }

    #[test]
    fn dimension_badges_show_value() {
        let ents = vec![
            line("e_1", [0.0, 0.0], [20.0, 0.0]),
            SketchEntity::Circle { id: "e_2".into(), c: [30.0, 0.0], r: 5.0 },
        ];
        let cons = vec![
            SketchConstraint::Distance {
                id: "d1".into(),
                a: PointRef { entity: "e_1".into(), point: EndPoint::Start },
                b: PointRef { entity: "e_1".into(), point: EndPoint::End },
                value: 20.0,
                enabled: true,
                reference: false,
                axis: geom::DimAxis::Aligned,
            },
            SketchConstraint::Radius { id: "r1".into(), circle: "e_2".into(), value: 5.0, enabled: true, reference: false },
        ];
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges[0].text, "↔20.00");
        assert_eq!(badges[0].local, [10.0, 0.0]);
        // v0.24：圓顯示直徑。
        assert_eq!(badges[1].text, "Ø10.00");
        assert!(badges.iter().all(|b| b.dimension && !b.reference));
        // 參考尺寸顯示目前量到的值、加括號。
        let mut cons = cons;
        cons[0].set_reference(true);
        if let SketchConstraint::Distance { value, .. } = &mut cons[0] {
            *value = 99.0;
        }
        let badges = constraint_badges(&ents, &cons, &i18n(), LengthUnit::Mm);
        assert_eq!(badges[0].text, "(20.00)");
        assert!(badges[0].reference);
        assert!(constraint_summary(&cons[0], &i18n(), LengthUnit::Mm).ends_with(i18n().t("panel.sketch.reference_suffix")));
    }

    #[test]
    fn drag_edge_stretches_nearer_end_and_drag_endpoint_moves_it() {
        // 兩條相連線段（重合角落）：拖第一條邊的右半段往右 6mm，
        // 終點（較近端）移動、起點固定，邊長 10 -> 16，相鄰邊起點跟著。
        let ents = vec![
            line("e_1", [0.0, 0.0], [10.0, 0.0]),
            line("e_2", [10.0, 0.0], [10.0, 5.0]),
        ];
        let cons = vec![SketchConstraint::Coincident {
            id: "c_1".into(),
            a: PointRef { entity: "e_1".into(), point: EndPoint::End },
            b: PointRef { entity: "e_2".into(), point: EndPoint::Start },
            enabled: true,
        }];
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.snap_enabled = false;
        assert!(ss.drag_start(&ents, [8.0, 0.0], 1.0));
        assert!(matches!(
            ss.drag.as_ref().map(|d| &d.kind),
            Some(SketchDragKind::Edge { moving: EndPoint::End, .. })
        ));
        let toast = ss.drag_move(&cons, [14.0, 3.0], DMat4::IDENTITY, 0.1, false, &i18n());
        assert!(toast.is_none(), "{toast:?}");
        // 預覽：垂直位移不移動線段，邊長只看沿邊分量。
        let preview = ss.drag_preview().unwrap();
        assert!(matches!(&preview[0], SketchEntity::Line { a, b, .. }
            if *a == [0.0, 0.0] && (b[0] - 16.0).abs() < 1e-6 && b[1].abs() < 1e-6));
        assert!(matches!(&preview[1], SketchEntity::Line { a, .. }
            if (a[0] - 16.0).abs() < 1e-6 && a[1].abs() < 1e-6));
        match ss.drag_end(&cons, &i18n()) {
            SketchDragEnd::CommitEdge { entity_id, length, moving } => {
                assert_eq!(entity_id, "e_1");
                assert!((length - 16.0).abs() < 1e-6, "{length}");
                assert_eq!(moving, EndPoint::End);
            }
            other => panic!("應是 CommitEdge，實際 {other:?}"),
        }

        // 拖端點本身：端點到目標、重合夥伴跟著（既有行為回歸）。
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.snap_enabled = false;
        assert!(ss.drag_start(&ents, [10.0, 0.0], 1.0));
        assert!(matches!(
            ss.drag.as_ref().map(|d| &d.kind),
            Some(SketchDragKind::Endpoint(_))
        ));
        assert!(ss.drag_move(&cons, [13.0, 2.0], DMat4::IDENTITY, 0.1, false, &i18n()).is_none());
        match ss.drag_end(&cons, &i18n()) {
            SketchDragEnd::Commit(out) => {
                assert!(matches!(&out[0], SketchEntity::Line { b, .. }
                    if (b[0] - 13.0).abs() < 1e-6 && (b[1] - 2.0).abs() < 1e-6));
                assert!(matches!(&out[1], SketchEntity::Line { a, .. }
                    if (a[0] - 13.0).abs() < 1e-6 && (a[1] - 2.0).abs() < 1e-6));
            }
            other => panic!("應是 Commit，實際 {other:?}"),
        }
    }

    #[test]
    fn enter_existing_sketch_defaults_to_select_with_endpoint_markers() {
        // 回歸：以前進編輯一律矩形工具，端點拖曳／邊長欄位（只在選取
        // 工具）使用者找不到；既有草圖現在預設選取、端點有標記，
        // 空草圖仍預設矩形直接畫。
        assert_eq!(SketchSession::enter("sk1".into(), 1.0, true).tool, SketchTool::Select);
        assert_eq!(SketchSession::enter("sk1".into(), 1.0, false).tool, SketchTool::Rect);
        let ents = vec![
            line("e_1", [0.0, 0.0], [77.0, 0.0]),
            line("e_2", [77.0, 0.0], [77.0, 35.0]),
            SketchEntity::Circle { id: "e_3".into(), c: [10.0, 10.0], r: 5.0 },
        ];
        let ss = SketchSession::enter("sk1".into(), 1.0, true);
        let (mut lines, mut pts, mut dims) = (Vec::new(), Vec::new(), Vec::new());
        ss.build_preview(DMat4::IDENTITY, &ents, &mut lines, &mut pts, &mut dims, &i18n());
        // 兩條線各 2 端點＋圓心 1 點；沒有 hover 也要顯示。
        assert_eq!(pts.len(), 5);
        assert!(pts.iter().any(|m| m.pos == Vec3::new(77.0, 35.0, 0.0)));
        // 畫圖工具不標端點（免得干擾下一個放置點）。
        let mut ss = SketchSession::enter("sk1".into(), 1.0, true);
        ss.set_tool(SketchTool::Rect);
        let (mut lines, mut pts, mut dims) = (Vec::new(), Vec::new(), Vec::new());
        ss.build_preview(DMat4::IDENTITY, &ents, &mut lines, &mut pts, &mut dims, &i18n());
        assert!(pts.is_empty());
    }

    #[test]
    fn constraint_list_defaults_collapsed_and_glyphs_cover_kinds() {
        let ss = SketchSession::enter("sk1".into(), 5.0, false);
        assert!(!ss.show_advanced && !ss.show_inferred);
        assert_eq!(ss.symbol_mode, crate::sketch_dim::SymbolMode::Selected);
        assert!(ss.constraint_popup.is_none());
        for kind in CONSTRAINT_KINDS {
            assert_ne!(constraint_glyph(kind), "？", "kind {kind} 缺符號");
        }
    }
}
