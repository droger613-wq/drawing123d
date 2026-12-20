//! 矩形／環狀／路徑陣列與鏡射的工具狀態、拾取、預覽與下方面板。
//! 步驟與文字對齊 V16 `appPattern.ts`：實體 → 方向（旋轉軸／路徑／鏡面）→ 輸入數值 → Enter。
//! 邊界同 arrange_ctrl：共用 ArrangeCtx／ArrangeView，跨域效果走出口佇列。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::chrome::floating_frame;
use i18n::I18n;
use doc::pattern::{Pattern, PatternDir};
use doc::SceneNode;
use egui::{vec2, Align2, Color32, Context, Id, Key, Margin, Order, Rect, RichText};
use geom::sketch::{entity_id, line_chain, nearest_entity, sample_entity};
use geom::{geom_key, SketchEntity};
use glam::{DMat4, DVec3, Vec3};
use session::Command;
use ui_kit::icons::Icons;
use ui_kit::{num_field_length, num_field_unit};
use viewport::subpick::{
    edge_circle, edge_points, face_triangle_positions, pick_edge, pick_scene_solid, ray_to_sketch_local, straight_edge_ends,
};
use viewport_egui::{FaceHighlight, ThickLineSegment};

const TITLE: Color32 = Color32::from_rgb(29, 79, 148);
const HOVER_LINE: [f32; 4] = [1.0, 0.56, 0.08, 0.95];
const PICKED_LINE: [f32; 4] = [0.85, 0.22, 0.22, 0.95];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PatKind {
    Rect,
    Circ,
    Path,
    Mirror,
}

impl PatKind {
    /// 面板標題的翻譯 key（與工具列共用同一組文字）。
    pub fn title_key(self) -> &'static str {
        match self {
            Self::Rect => "tool.pat_rect.label",
            Self::Circ => "tool.pat_circ.label",
            Self::Path => "tool.pat_path.label",
            Self::Mirror => "tool.mirror.label",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Rect => "pat-rect",
            Self::Circ => "pat-circ",
            Self::Path => "pat-path",
            Self::Mirror => "pat-mirror",
        }
    }
}

type Point = [f64; 3];

pub(crate) struct PatternTool {
    pub kind: PatKind,
    /// 來源（最上層）物體；空白表示還在「點實體」步驟。
    ids: Vec<String>,
    dirs: Vec<Point>,
    axis: Option<(Point, Point)>,
    path: Option<Vec<Point>>,
    plane: Option<(Point, Point)>,
    /// 欄位值：矩形＝[間距, 數量, 間距 2, 數量 2]；環狀＝[數量, 總角度]；路徑＝[數量, 間距]。
    vals: [f64; 4],
    bufs: [String; 4],
    unit_rev: u64,
    /// 下一幀讓第一個欄位取得焦點；值表示是否全選舊值。
    focus_first: Option<bool>,
    hover_lines: Vec<(Vec3, Vec3)>,
    hover_face: Option<(String, u32)>,
    plane_face: Option<(String, u32)>,
    pub rev: u64,
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn p64(v: Vec3) -> Point {
    v.as_dvec3().to_array()
}

impl PatternTool {
    fn new(kind: PatKind, ids: Vec<String>, rev: u64) -> Self {
        let vals = match kind {
            PatKind::Rect => [30.0, 3.0, 30.0, 3.0],
            PatKind::Circ => [6.0, 360.0, 0.0, 0.0],
            PatKind::Path => [6.0, 0.0, 0.0, 0.0],
            PatKind::Mirror => [0.0; 4],
        };
        Self {
            kind,
            ids,
            dirs: Vec::new(),
            axis: None,
            path: None,
            plane: None,
            vals,
            bufs: vals.map(fmt),
            unit_rev: u64::MAX,
            focus_first: None,
            hover_lines: Vec::new(),
            hover_face: None,
            plane_face: None,
            rev,
        }
    }

    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// 欄位（翻譯 key、單位）；顯示時由呼叫端翻譯，不在每幀配置字串。
    fn fields(&self) -> &'static [(&'static str, &'static str)] {
        match self.kind {
            PatKind::Rect => match self.dirs.len() {
                0 => &[],
                1 => &[("panel.pattern.spacing", "mm"), ("panel.pattern.count", "")],
                _ => &[("panel.pattern.spacing", "mm"), ("panel.pattern.count", ""), ("panel.pattern.spacing2", "mm"), ("panel.pattern.count2", "")],
            },
            PatKind::Circ if self.axis.is_some() => &[("panel.pattern.count", ""), ("panel.pattern.total_angle", "°")],
            PatKind::Path if self.path.is_some() => &[("panel.pattern.count", ""), ("panel.pattern.spacing_even", "mm")],
            _ => &[],
        }
    }

    /// 套用使用者輸入的欄位值；不合理的值忽略。
    fn set_value(&mut self, i: usize, v: f64) {
        if !v.is_finite() {
            return;
        }
        let v = match (self.kind, i) {
            (PatKind::Rect, 0 | 2) if v == 0.0 => return,
            (PatKind::Rect, 1 | 3) => v.round().max(1.0),
            (PatKind::Circ | PatKind::Path, 0) => v.round().max(2.0),
            (PatKind::Circ, 1) if v == 0.0 => return,
            (PatKind::Path, 1) => v.max(0.0),
            _ => v,
        };
        self.vals[i] = v;
    }

    fn spec(&self) -> Option<Pattern> {
        let count = |v: f64| v.clamp(0.0, f64::from(u32::MAX)) as u32;
        Some(match self.kind {
            PatKind::Rect if !self.dirs.is_empty() => Pattern::Rect {
                dirs: self
                    .dirs
                    .iter()
                    .enumerate()
                    .map(|(k, d)| PatternDir { dir: *d, spacing: self.vals[k * 2], count: count(self.vals[k * 2 + 1]) })
                    .collect(),
            },
            PatKind::Circ => {
                let (point, axis) = self.axis?;
                Pattern::Circular { point, axis, count: count(self.vals[0]), angle_deg: self.vals[1] }
            }
            PatKind::Path => Pattern::Path { points: self.path.clone()?, count: count(self.vals[0]), spacing: self.vals[1] },
            PatKind::Mirror => {
                let (point, normal) = self.plane?;
                Pattern::Mirror { point, normal }
            }
            PatKind::Rect => return None,
        })
    }

    /// 預覽用的複本變換；尚未選好或參數不合法時回傳已翻譯的錯誤訊息。
    pub fn matrices(&self, i18n: &I18n) -> Result<Vec<DMat4>, String> {
        if self.ids.is_empty() {
            return Err(i18n.t(self.hint_key()).to_owned());
        }
        self.spec().ok_or_else(|| i18n.t(self.missing_key()).to_owned())?.matrices()
    }

    /// 缺少必要選取時的提示（翻譯 key）。
    fn missing_key(&self) -> &'static str {
        match self.kind {
            _ if self.ids.is_empty() => "panel.pattern.missing_items",
            PatKind::Mirror => "panel.pattern.missing_mirror",
            PatKind::Circ => "panel.pattern.missing_axis",
            PatKind::Path => "panel.pattern.missing_path",
            PatKind::Rect => "panel.pattern.missing_dir",
        }
    }

    /// 目前步驟的操作提示（翻譯 key）。
    pub fn hint_key(&self) -> &'static str {
        if self.ids.is_empty() {
            return "panel.pattern.step1";
        }
        match self.kind {
            PatKind::Rect if self.dirs.is_empty() => "panel.pattern.dir_first",
            PatKind::Rect => "panel.pattern.dir_more",
            PatKind::Circ if self.axis.is_none() => "panel.pattern.axis_pick",
            PatKind::Circ => "panel.pattern.circ_input",
            PatKind::Path if self.path.is_none() => "panel.pattern.path_pick",
            PatKind::Path => "panel.pattern.path_input",
            PatKind::Mirror if self.plane.is_none() => "panel.pattern.mirror_pick",
            PatKind::Mirror => "panel.pattern.mirror_input",
        }
    }
}

/// 滑鼠下可用的邊或路徑。
struct LineHit {
    /// 世界座標折線頂點。
    points: Vec<Vec3>,
    /// 實體邊時附帶（實體 id、邊序號）。
    edge: Option<(String, u32)>,
}

impl ArrangeView<'_> {
    fn pattern_tool(&self) -> Option<&PatternTool> {
        match &self.arrange {
            Some(Arrange::Pattern(t)) => Some(t),
            _ => None,
        }
    }

}

impl ArrangeCtx<'_> {
    fn pattern_tool_mut(&mut self) -> Option<&mut PatternTool> {
        match &mut *self.arrange {
            Some(Arrange::Pattern(t)) => Some(t),
            _ => None,
        }
    }

    /// 開始陣列／鏡射；已有選取時直接進入第 2 步。
    pub(crate) fn toggle_pattern(&mut self, kind: PatKind) {
        if matches!(&*self.arrange, Some(Arrange::Pattern(t)) if t.kind == kind) {
            *self.arrange = None;
            return;
        }
        if self.core.doc.flatten(false).is_empty() {
            *self.arrange = None;
            self.set_err(self.core.i18n.t("err.pattern.need_items").to_owned());
            return;
        }
        let ids: Vec<String> = self.core.selection.iter().filter(|id| self.core.doc.get(id).is_some()).cloned().collect();
        let tool = PatternTool::new(kind, ids, self.core.doc_rev);
        self.exits.push(ArrangeExit::Enter(Arrange::Pattern(Box::new(tool))));
    }

}

impl ArrangeView<'_> {
    /// 滑鼠下的直線／曲線：路徑模式先找草圖圖元，其餘只找實體邊。
    #[allow(clippy::too_many_arguments)]
    fn pattern_line_under(&self, sketches: bool, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) -> Option<LineHit> {
        if sketches {
            let mut best: Option<(f32, Vec<Vec3>)> = None;
            for sk in self.core.doc.sketches(false) {
                let Some(local) = ray_to_sketch_local(orig, dir, sk.world) else { continue };
                let at = sk.world.transform_point3(DVec3::new(f64::from(local.x), f64::from(local.y), 0.0)).as_vec3();
                let tol = f64::from(self.core.camera.world_per_px(at, h) * 8.0).max(0.5);
                let ents = &sk.node.entities;
                let Some(ent) = nearest_entity(ents, [f64::from(local.x), f64::from(local.y)], tol) else { continue };
                let local_pts = match ent {
                    SketchEntity::Line { .. } => line_chain(ents, entity_id(ent)).unwrap_or_default(),
                    _ => sample_entity(ent, 96),
                };
                let dist = (at - orig).length();
                if best.as_ref().is_none_or(|b| dist < b.0) {
                    let points = local_pts.iter().map(|p| sk.world.transform_point3(DVec3::new(p[0], p[1], 0.0)).as_vec3()).collect();
                    best = Some((dist, points));
                }
            }
            if let Some((_, points)) = best {
                return Some(LineHit { points, edge: None });
            }
        }
        let targets = self.core.solid_pick_targets();
        let edge = pick_edge(&self.core.camera, w, h, x, y, &targets, 7.5)?;
        let target = targets.iter().find(|t| t.solid_id == edge.solid_id)?;
        let points = edge_points(target.mesh, edge.edge_index, target.model);
        Some(LineHit { points, edge: Some((edge.solid_id, edge.edge_index)) })
    }

}

impl ArrangeCtx<'_> {
    pub(crate) fn pattern_hover(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let (kind, solid_stage) = match &*self.arrange {
            Some(Arrange::Pattern(t)) => (t.kind, t.ids.is_empty()),
            _ => return,
        };
        let (mut top, mut face, mut lines) = (None, None, Vec::new());
        if solid_stage || kind == PatKind::Mirror {
            if let Some(hit) = pick_scene_solid(orig, dir, &self.core.solid_pick_targets()) {
                if solid_stage {
                    top = Some(hit.top_id);
                } else if hit.planar {
                    face = Some((hit.solid_id, hit.face_index));
                }
            }
        } else if let Some(hit) = self.view().pattern_line_under(kind == PatKind::Path, orig, dir, x, y, w, h) {
            lines = hit.points.windows(2).map(|s| (s[0], s[1])).collect();
        }
        self.exits.push(ArrangeExit::HoverTop(top));
        self.exits.push(ArrangeExit::ClearHoverSub);
        if let Some(t) = self.pattern_tool_mut() {
            t.hover_face = face;
            t.hover_lines = lines;
        }
    }

}

impl ArrangeView<'_> {
    /// 即時預覽：各來源物體要多畫的複本變換。
    pub(crate) fn pattern_preview(&self) -> Vec<(String, Vec<DMat4>)> {
        let Some(t) = self.pattern_tool() else { return Vec::new() };
        let Ok(matrices) = t.matrices(self.core.i18n) else { return Vec::new() };
        t.ids.iter().map(|id| (id.clone(), matrices.clone())).collect()
    }

}

impl ArrangeCtx<'_> {
    pub(crate) fn pattern_leave(&mut self) {
        self.exits.push(ArrangeExit::HoverTop(None));
        if let Some(t) = self.pattern_tool_mut() {
            t.hover_face = None;
            t.hover_lines.clear();
        }
    }

    pub(crate) fn pattern_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let (kind, ids_empty) = match &*self.arrange {
            Some(Arrange::Pattern(t)) => (t.kind, t.ids.is_empty()),
            _ => return,
        };
        if ids_empty {
            if let Some(hit) = pick_scene_solid(orig, dir, &self.core.solid_pick_targets()) {
                self.exits.push(ArrangeExit::SetSelection(vec![hit.top_id.clone()]));
                self.exits.push(ArrangeExit::HoverTop(None));
                if let Some(t) = self.pattern_tool_mut() {
                    t.ids = vec![hit.top_id];
                }
            }
            return;
        }
        if kind == PatKind::Mirror {
            let hit = pick_scene_solid(orig, dir, &self.core.solid_pick_targets());
            let Some(hit) = hit.filter(|h| h.planar) else {
                self.set_err(self.core.i18n.t("err.pattern.need_plane").to_owned());
                return;
            };
            if let Some(t) = self.pattern_tool_mut() {
                t.plane = Some((p64(hit.face_center), p64(hit.normal)));
                t.plane_face = Some((hit.solid_id, hit.face_index));
                t.hover_face = None;
            }
            return;
        }
        let Some(hit) = self.view().pattern_line_under(kind == PatKind::Path, orig, dir, x, y, w, h) else {
            if kind == PatKind::Path {
                self.set_err(self.core.i18n.t("err.pattern.need_path").to_owned());
            }
            return;
        };
        if kind == PatKind::Path {
            self.pattern_set_path(hit.points);
            return;
        }
        let Some((solid_id, edge_index)) = hit.edge else { return };
        let (straight, circle) = {
            let targets = self.core.solid_pick_targets();
            let Some(target) = targets.iter().find(|t| t.solid_id == solid_id) else { return };
            (
                straight_edge_ends(target.mesh, edge_index, target.model),
                edge_circle(target.mesh, edge_index, target.model),
            )
        };
        let Some(t) = self.pattern_tool_mut() else { return };
        if kind == PatKind::Circ {
            let axis = circle.map(|(c, n)| (p64(c), p64(n))).or_else(|| straight.map(|(a, b)| (p64(a), p64(b - a))));
            let Some(axis) = axis else {
                self.set_err(self.core.i18n.t("err.pattern.need_axis").to_owned());
                return;
            };
            t.axis = Some(axis);
        } else {
            let Some((a, b)) = straight else {
                self.set_err(self.core.i18n.t("err.pattern.need_line").to_owned());
                return;
            };
            let d = (b - a).normalize().as_dvec3();
            match t.dirs.len() {
                1 if d.dot(DVec3::from_array(t.dirs[0])).abs() > 0.999 => {
                    self.set_err(self.core.i18n.t("err.pattern.dir_same").to_owned());
                    return;
                }
                1 => t.dirs.push(d.to_array()),
                _ => t.dirs = vec![d.to_array()],
            }
        }
        t.focus_first = Some(true);
        t.hover_lines.clear();
    }

    /// 路徑起點取離來源物體較近的那一端。
    fn pattern_set_path(&mut self, mut points: Vec<Vec3>) {
        if points.len() < 2 {
            self.set_err(self.core.i18n.t("err.pattern.path_short").to_owned());
            return;
        }
        let ids = match &*self.arrange {
            Some(Arrange::Pattern(t)) => t.ids.clone(),
            _ => return,
        };
        if let Some(b) = self.core.bbox_for_ids(Some(&ids)) {
            let c = ((DVec3::from_array(b.min) + DVec3::from_array(b.max)) * 0.5).as_vec3();
            if points[points.len() - 1].distance(c) < points[0].distance(c) {
                points.reverse();
            }
        }
        if let Some(t) = self.pattern_tool_mut() {
            t.path = Some(points.into_iter().map(p64).collect());
            t.focus_first = Some(true);
            t.hover_lines.clear();
        }
    }

    /// 沒有欄位在輸入時直接打數字：寫入第一個欄位並接手焦點。
    pub(crate) fn pattern_type(&mut self, text: &str) {
        let Some(t) = self.pattern_tool_mut() else { return };
        if t.fields().is_empty() {
            return;
        }
        t.bufs[0] = text.to_owned();
        if let Ok(v) = text.trim().parse() {
            t.set_value(0, v);
        }
        t.focus_first = Some(false);
    }

    pub(crate) fn pattern_commit(&mut self) {
        // 先把需要的 owned 值一次萃取完，後面排出口／清工具時
        // 不再借 arrange 狀態；spec 是純函式，提前算無副作用。
        let (result, ids, spec, missing) = match &*self.arrange {
            Some(Arrange::Pattern(t)) => (t.matrices(self.core.i18n), t.ids.clone(), t.spec(), t.missing_key()),
            _ => return,
        };
        match result {
            Ok(m) if m.is_empty() => self.set_err(self.core.i18n.t("err.pattern.count_min").to_owned()),
            Ok(_) => {
                let Some(pattern) = spec else { return };
                *self.arrange = None;
                self.exec(Command::Pattern { ids, pattern });
            }
            Err(_) if spec.is_none() || ids.is_empty() => {
                let msg = self.core.i18n.t(missing).to_owned();
                self.set_err(msg);
            }
            Err(e) => self.set_err(e),
        }
    }

}

impl ArrangeView<'_> {
    pub(crate) fn pattern_overlays(&self, faces: &mut Vec<FaceHighlight>, lines: &mut Vec<ThickLineSegment>) {
        let Some(t) = self.pattern_tool() else { return };
        let mut face = |pick: &Option<(String, u32)>, color: [f32; 4]| {
            if let Some((id, f)) = pick
                && let Some(SceneNode::Solid(sol)) = self.core.doc.find(id)
                && let Some(dm) = self.core.meshes.get(&geom_key(&sol.geom))
                && let Some(world) = self.core.doc.world_of(id)
            {
                let tris = face_triangle_positions(dm, &[*f], world.as_mat4());
                if !tris.is_empty() {
                    faces.push(FaceHighlight { tris, color });
                }
            }
        };
        face(&t.plane_face, [0.23, 0.63, 1.0, 0.62]);
        face(&t.hover_face, [1.0, 0.62, 0.15, 0.45]);
        let mut line = |a, b, color, width_px| lines.push(ThickLineSegment { a, b, color, width_px, depth_test: false });
        let v = |p: Point| DVec3::from_array(p).as_vec3();
        if let Some((p, d)) = t.axis {
            let d = v(d).normalize_or(Vec3::Z) * 60.0;
            line(v(p) - d, v(p) + d, PICKED_LINE, 2.4);
        }
        if let Some(path) = &t.path {
            for s in path.windows(2) {
                line(v(s[0]), v(s[1]), PICKED_LINE, 2.4);
            }
        }
        // 方向箭桿：自來源中心沿各方向畫出一個間距
        if let Some(b) = self.core.bbox_for_ids(Some(&t.ids)) {
            let c = ((DVec3::from_array(b.min) + DVec3::from_array(b.max)) * 0.5).as_vec3();
            for (k, d) in t.dirs.iter().enumerate() {
                line(c, c + v(*d) * t.vals[k * 2] as f32, PICKED_LINE, 2.4);
            }
        }
        for (a, b) in &t.hover_lines {
            line(*a, *b, HOVER_LINE, 4.0);
        }
    }

}

impl ArrangeCtx<'_> {
    pub(crate) fn pattern_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let preview = match &*self.arrange {
            Some(Arrange::Pattern(t)) => Some(t.matrices(self.core.i18n)),
            _ => None,
        };
        let unit = self.core.unit;
        let unit_rev = self.core.unit_rev;
        let mut t = match self.arrange.take() {
            Some(Arrange::Pattern(t)) => t,
            other => {
                *self.arrange = other;
                return;
            }
        };
        let i18n = self.core.i18n;
        if t.unit_rev != unit_rev {
            t.unit_rev = unit_rev;
            for (i, (_, u)) in t.fields().iter().enumerate() {
                if *u == "mm" {
                    t.bufs[i] = unit.format_mm(t.vals[i]);
                }
            }
        }
        let (mut commit, mut close) = (false, false);
        egui::Area::new(Id::unique("pattern_panel"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(stage.center().x, stage.bottom() - 14.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                        icons.paint(ui, r, t.kind.icon(), 1.0);
                        ui.label(RichText::new(i18n.t(t.kind.title_key())).strong().color(TITLE));
                        for (i, (label, field_unit)) in t.fields().iter().enumerate() {
                            let is_length = *field_unit == "mm";
                            let (committed, r) = if is_length {
                                num_field_length(ui, i18n.t(label), &mut t.bufs[i], 56.0, unit)
                            } else {
                                num_field_unit(ui, i18n.t(label), &mut t.bufs[i], 56.0, field_unit)
                            };
                            // 打字中就更新預覽
                            let typed = r.changed().then(|| {
                                if is_length {
                                    geom::units::parse_length(&t.bufs[i], unit)
                                } else {
                                    t.bufs[i].trim().parse::<f64>().ok()
                                }
                            }).flatten();
                            if let Some(v) = typed.or(committed) {
                                t.set_value(i, v);
                            }
                            if i == 0 && let Some(select_all) = t.focus_first.take() {
                                ui_kit::focus_field(ui.ctx(), &r, t.bufs[0].chars().count(), select_all);
                            }
                            if r.lost_focus() {
                                t.bufs[i] = if is_length { unit.format_mm(t.vals[i]) } else { fmt(t.vals[i]) };
                                commit |= ui.input(|inp| inp.key_pressed(Key::Enter));
                            }
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(i18n.t(t.hint_key())).size(12.0).weak());
                        match &preview {
                            Some(Err(e)) if !t.fields().is_empty() => {
                                let e = crate::core_msg::localize_all(i18n, e);
                                ui.label(RichText::new(e).size(12.0).color(Color32::from_rgb(176, 42, 35)));
                            }
                            Some(Ok(m)) => {
                                ui.label(RichText::new(i18n.t_args("panel.pattern.copies", &[("count", &(m.len() * t.ids.len()).to_string())])).size(12.0));
                            }
                            _ => {}
                        }
                        commit |= ui.add_enabled(matches!(&preview, Some(Ok(m)) if !m.is_empty()), egui::Button::new(i18n.t("dialog.confirm.ok"))).clicked();
                        close = ui.button(i18n.t("panel.button.cancel")).clicked();
                    });
                });
            });
        if close {
            // 工具已 take 出來，丟棄即關閉
        } else {
            *self.arrange = Some(Arrange::Pattern(t));
            if commit {
                self.pattern_commit();
            }
        }
    }
}
