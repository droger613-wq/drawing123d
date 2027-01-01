//! SketchSession 核心：進入編輯、工具切換、hover、點擊繪製狀態機。//!
//! 為什麼點擊只回傳 `SketchClickAction` 不直接改文件：繪製中途的草稿點
//! 不是文件內容，只有圖元完成那一刻才值得寫一筆 Command（單筆 Undo）；
//! 狀態機因此與 Doc 解耦，也能在測試裡直接驅動。
//!
//! SketchSession 結構與 SketchTool/action enum 定義在本檔：
//! 狀態形狀和推進它的點擊狀態機同處，id_seq 私有欄位因此不用放寬。

use doc::SketchNode;
use geom::sketch::{ang_of, arc_center, arc_from_3, dist2, entity_id, extend_entity, fillet_corner, nearest_entity, new_entity_id, offset_entity, polygon_entities, rect_entities, sub2, trim_entity, SketchSnapKind};
use geom::sketch_constraints::{PointRef, SketchConstraint};
use geom::{LengthUnit, SketchEntity};
use i18n::I18n;
use glam::{DMat4, DVec3, Vec3};
use viewport::subpick::{ray_to_sketch_local, sketch_snap, SketchSnapHit};
use super::drag::SketchDrag;
use super::drag::collect_auto_constraints;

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
    /// 自動加上圖形看得出來的約束。
    AutoConstrain,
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
    /// 推斷線與方向鎖定。
    pub(crate) infer: super::infer::InferState,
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
            infer: Default::default(),
            id_seq: 1,
        }
    }

    /// 切換工具並清掉進行中的草稿/選取：半成品草稿點屬於舊工具的
    /// 狀態機，留著會讓新工具的第一下點擊接到舊點上。
    pub fn set_tool(&mut self, t: SketchTool) {
        self.tool = t;
        self.draft_pts.clear();
        self.infer_reset();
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

    /// Esc 的分層取消：先取消進行中的尺寸/草稿，再退回選取工具；
    /// 回傳 false 表示沒東西可取消，呼叫端才繼續處理（例如離開草圖）。
    pub fn cancel_step(&mut self) -> bool {
        if self.pending_dim.is_some() || self.dim_first.is_some() {
            self.pending_dim = None;
            self.dim_first = None;
            true
        } else if !self.draft_pts.is_empty() || self.offset_pending_id.is_some() {
            self.draft_pts.clear();
            self.infer_reset();
            self.offset_pending_id = None;
            true
        } else if self.tool != SketchTool::Select {
            self.tool = SketchTool::Select;
            true
        } else {
            false
        }
    }

    /// 配一個不與既有圖元撞號的 id：id_seq 只在 session 內遞增，
    /// 重進草圖會重置，所以要對現有圖元逐一檢查跳過已用號碼。
    fn alloc_id(&mut self, ents: &[SketchEntity]) -> String {
        loop {
            let cand = new_entity_id(&mut self.id_seq);
            if !ents.iter().any(|e| entity_id(e) == cand) {
                return cand;
            }
        }
    }

    /// 更新 hover 吸附與高亮（不寫文件）：吸附結果同時餵預覽 marker
    /// 與下一次點擊的落點，兩者必須用同一份判定才不會點下去位置跳掉。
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
            self.hover_snap = Some(self.infer_hover(hit, raw, world, entities, world_per_px));
        } else {
            self.infer_hide();
            let wp = world.transform_point3(DVec3::new(raw[0], raw[1], 0.0)).as_vec3();
            self.hover_snap = Some(SketchSnapHit { local: raw, world: wp, kind: SketchSnapKind::Free });
        }
        let tol = (world_per_px as f64 * 8.0).max(0.8);
        self.hovered_entity_id = nearest_entity(entities, raw, tol).map(|e| entity_id(e).to_owned());
    }

    /// 點擊狀態機入口：依目前工具推進草稿點，圖元完成時回傳
    /// UpdateEntities（附自動約束）讓呼叫端寫 Command；未完成只更新
    /// 草稿狀態回傳 None。選取工具的點擊在這裡做選取/多選切換。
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
        self.infer_placed(p);

        match self.tool {
            SketchTool::Select => self.click_select(sketch, p, tol, add_select),
            SketchTool::Rect | SketchTool::Circle | SketchTool::Polyline => {
                self.click_shapes_a(sketch, p, tol, i18n)
            }
            SketchTool::Arc3 | SketchTool::ArcCenter | SketchTool::Polygon => {
                self.click_shapes_b(sketch, p, tol, i18n)
            }
            SketchTool::Ellipse | SketchTool::Spline | SketchTool::Trim => {
                self.click_shapes_c(sketch, p, tol, i18n)
            }
            SketchTool::Extend | SketchTool::Fillet | SketchTool::Offset => {
                self.click_edit(sketch, p, tol, i18n)
            }
            SketchTool::Project => SketchClickAction::RequestProjectFace,
            SketchTool::Dimension => self.dim_click(ents, &sketch.constraints, p, tol, i18n),
        }
    }

    /// 選取工具點擊：單選取代、加選切換，結果只改 session 選取狀態。
    fn click_select(&mut self, sketch: &SketchNode, p: [f64; 2], tol: f64, add_select: bool) -> SketchClickAction {
        let ents = &sketch.entities;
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

    /// Rect/Circle/Polyline 點擊狀態機：草稿點推進，圖元完成才回傳 commit 動作。
    fn click_shapes_a(&mut self, sketch: &SketchNode, p: [f64; 2], tol: f64, i18n: &I18n) -> SketchClickAction {
        let ents = &sketch.entities;
        match self.tool {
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
            _ => unreachable!("click_shapes_a 只處理 Rect/Circle/Polyline"),
        }
    }

    /// Arc3/ArcCenter/Polygon 點擊狀態機（草稿未滿只回提示訊息）。
    fn click_shapes_b(&mut self, sketch: &SketchNode, p: [f64; 2], tol: f64, i18n: &I18n) -> SketchClickAction {
        let ents = &sketch.entities;
        match self.tool {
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
            _ => unreachable!("click_shapes_b 只處理 Arc3/ArcCenter/Polygon"),
        }
    }

    /// Ellipse/Spline/Trim 點擊狀態機；Trim 直接回傳修剪後圖元集。
    fn click_shapes_c(&mut self, sketch: &SketchNode, p: [f64; 2], tol: f64, i18n: &I18n) -> SketchClickAction {
        let ents = &sketch.entities;
        match self.tool {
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
            _ => unreachable!("click_shapes_c 只處理 Ellipse/Spline/Trim"),
        }
    }

    /// Extend/Fillet/Offset 編修工具點擊；Offset 兩段式（先選邊再點側）。
    fn click_edit(&mut self, sketch: &SketchNode, p: [f64; 2], tol: f64, i18n: &I18n) -> SketchClickAction {
        let ents = &sketch.entities;
        match self.tool {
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
            _ => unreachable!("click_edit 只處理 Extend/Fillet/Offset"),
        }
    }


    /// Stage 3：剛畫好的圖元 commit 前，先對新圖元提議自動約束（見 `collect_auto_constraints`）。
    /// 有提議就回 `UpdateEntitiesWithConstraints`，沒有就回一般的 `UpdateEntities`。
    /// 圖元完成時順手收集自動約束（重合/水平/垂直等）：在落點當下
    /// 判定最準，事後從幾何反推會分不清使用者是有意對齊還是剛好接近。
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

    /// 結束未封閉的折線/雲形線鏈：鏈還沒閉合就離開時，已畫的段落
    /// 仍是有效圖元，照樣 commit，不要整條丟掉。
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
}
