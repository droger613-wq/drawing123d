//! V16 樣式的操作方式：快速鍵、框選與沿格面拖移、先選工具再點目標、直接打數字、
//! 游標旁提示與 F1 操作說明。行為與文字對齊 V16 `app.ts`、`appSketch.ts`、`chrome.ts`。

use crate::arrange_ctrl::Arrange;
use crate::chrome::Act;
use crate::feature_ctrl::{FeatureKind, FeatureSession, RevolveAxisMode, face_text_span};
use crate::gizmo_ctrl::GizmoNumericPrompt;
use crate::measure_ctrl::MeasureMode;
use crate::sketch_ctrl::{SketchClickAction, SketchDragEnd, SketchTool};
use crate::{App, PickFilter, SubSelection};
use doc::{SceneNode, mat_to_t};
use egui::{
    Align2, Color32, Context, Event, Id, Key, LayerId, Margin, Order, Rect, RichText, Stroke, pos2,
    vec2,
};
use geom::sketch::{SketchSnapKind, nearest_entity, sample_entity, sorted_unique_u32};
use geom::{Axis3D, SketchEntity, sketch_entities_sig};
use glam::{DMat4, DVec3, Vec3};
use i18n::I18n;
use session::Command;
use std::borrow::Cow;
use ui_kit::normalize_ime_digits;
use viewport::gizmo::GizmoHandle;
use viewport::subpick::{
    SketchSnapHit, frame_from_face, pick_edge, pick_scene_solid, pick_sketch, pick_vertex,
    ray_to_sketch_local, straight_edge_ends,
};

/// 已選工具、等待使用者點選目標。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Armed {
    Extrude,
    PushPull,
    Revolve,
    EdgeTweak,
    Fillet,
    Chamfer,
    Shell,
    /// 文字：等待使用者點平面（或地面）決定錨點，點了才開面板。
    Text,
    /// 草圖：先選要畫在哪個面（實體的平面，或點空白處用水平面），選好才進入草圖並套用這支工具。
    SketchPlane(SketchTool),
}

impl Armed {
    /// 已翻譯的操作提示（狀態列與游標提示共用），顯示時才翻譯。
    pub(crate) fn prompt(self, i18n: &I18n) -> &str {
        i18n.t(match self {
            Self::Extrude => "panel.hint.armed_extrude",
            Self::PushPull => "panel.hint.armed_pushpull",
            Self::Revolve => "panel.hint.armed_revolve",
            Self::EdgeTweak => "panel.hint.armed_edgetweak",
            Self::Fillet => "panel.hint.armed_fillet",
            Self::Chamfer => "panel.hint.armed_chamfer",
            Self::Shell => "panel.hint.armed_shell",
            Self::Text => "panel.hint.armed_text",
            Self::SketchPlane(_) => "panel.hint.armed_sketch_plane",
        })
    }
}

enum SceneDrag {
    /// 空白處拖拉：由左往右只選完全框住的物體，由右往左碰到就選。
    Box {
        from: [f32; 2],
        to: [f32; 2],
        size: [f32; 2],
        additive: bool,
    },
    /// 拖拉物體：沿按下點高度的水平面移動。
    Free {
        ids: Vec<String>,
        plane_z: f32,
        start: Vec3,
        delta: [f64; 3],
    },
}

/// 草圖繪製中的尺寸輸入欄。
struct SketchDim {
    key: (SketchTool, usize),
    bufs: [String; 2],
    typed: [bool; 2],
    focused: [bool; 2],
    take_focus: bool,
}

/// 上一次單軸 Gizmo 操作；之後直接打數字可修改它的數值。
struct LastOp {
    handle: GizmoHandle,
    pivot: DVec3,
    ids: Vec<String>,
    rev: u64,
}

/// 草圖待選面時，點空白處要用的預設平面。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SketchPlaneChoice {
    /// 水平面（XY，法向朝上）。
    #[default]
    Ground,
    /// 正面（XZ，法向朝向前方使用者）。
    Front,
    /// 側面（YZ，法向朝右）。
    Side,
}

#[derive(Default)]
pub struct InputState {
    pub(crate) armed: Option<Armed>,
    /// 草圖待選面時目前選的預設平面；點空白處就用它。
    pub(crate) sketch_plane: SketchPlaneChoice,
    pub(crate) pointer_on_stage: bool,
    drag: Option<SceneDrag>,
    dim: Option<SketchDim>,
    last_op: Option<LastOp>,
    /// 上一幀結束時是否有文字欄位取得焦點（egui 會在幀首就因 Esc 清掉焦點）。
    field_focused: bool,
}

impl InputState {
    pub(crate) fn moving_objects(&self) -> bool {
        matches!(self.drag, Some(SceneDrag::Free { delta, .. }) if delta != [0.0; 3])
    }

    pub(crate) fn drag_delta(&self, top_id: &str) -> Option<DVec3> {
        match &self.drag {
            Some(SceneDrag::Free { ids, delta, .. })
                if *delta != [0.0; 3] && ids.iter().any(|i| i == top_id) =>
            {
                Some(DVec3::from_array(*delta))
            }
            _ => None,
        }
    }

    pub(crate) fn drag_status(&self, i18n: &I18n) -> Option<String> {
        match &self.drag {
            Some(SceneDrag::Free { delta, .. }) => Some(i18n.t_args(
                "panel.hint.dragging",
                &[("x", &num(delta[0])), ("y", &num(delta[1]))],
            )),
            Some(SceneDrag::Box { from, to, .. }) => Some(if to[0] < from[0] {
                i18n.t("panel.hint.box_crossing").to_owned()
            } else {
                i18n.t("panel.hint.box_enclosing").to_owned()
            }),
            None => None,
        }
    }
}

fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// 取走本幀「直接打的數字」文字事件（含全形數字）。
fn take_typed_number(ctx: &Context) -> Option<String> {
    ctx.input_mut(|i| {
        let mut out = String::new();
        i.events.retain(|e| match e {
            Event::Text(t)
                if !t.is_empty()
                    && t.chars().all(|c| {
                        c.is_ascii_digit() || "０１２３４５６７８９.．-－".contains(c)
                    }) =>
            {
                out.push_str(&normalize_ime_digits(t));
                false
            }
            _ => true,
        });
        (!out.is_empty()).then_some(out)
    })
}

/// 世界座標線段換算成草圖局部座標的旋轉軸（輪廓位於 Z=0 平面，與平面垂直的線不可用）。
fn axis_in_sketch(sketch_world: DMat4, a: Vec3, b: Vec3) -> Option<Axis3D> {
    let inv = sketch_world.inverse();
    let clean = |v: DVec3| v.to_array().map(|c| if c.abs() < 1e-5 { 0.0 } else { c });
    let p = inv.transform_point3(a.as_dvec3());
    let d = inv.transform_point3(b.as_dvec3()) - p;
    (d.truncate().length() > 1e-4).then(|| Axis3D {
        p: clean(p),
        d: clean(d),
    })
}

// ---------- 草圖尺寸輸入的幾何 ----------

/// 尺寸欄的標籤 key 與單位：標籤在畫面上顯示時才翻譯，單位（mm、°）不翻譯。
fn dim_labels(tool: SketchTool, step: usize) -> &'static [(&'static str, &'static str)] {
    match (tool, step) {
        (SketchTool::Rect, 1) => &[
            ("panel.sketch.dim_width", "mm"),
            ("panel.sketch.dim_height", "mm"),
        ],
        (SketchTool::Circle, 1) | (SketchTool::Polygon, 1) | (SketchTool::ArcCenter, 1) => {
            &[("panel.sketch.dim_radius", "mm")]
        }
        (SketchTool::Ellipse, 1) => &[
            ("panel.sketch.dim_major_radius", "mm"),
            ("panel.sketch.dim_angle", "°"),
        ],
        (SketchTool::Ellipse, 2) => &[("panel.sketch.dim_minor_radius", "mm")],
        (SketchTool::ArcCenter, 2) => &[("panel.sketch.dim_angle", "°")],
        (SketchTool::Polyline, n) if n >= 1 => &[
            ("panel.sketch.dim_length", "mm"),
            ("panel.sketch.dim_angle", "°"),
        ],
        _ => &[],
    }
}

fn polar(c: [f64; 2], r: f64, a: f64) -> [f64; 2] {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

fn length(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn angle(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[1] - a[1]).atan2(b[0] - a[0])
}

/// 橢圓第三點相對主軸的垂直距離（帶正負號）。
fn minor_offset(pts: &[[f64; 2]], cur: [f64; 2]) -> f64 {
    let rot = angle(pts[0], pts[1]);
    -(cur[0] - pts[0][0]) * rot.sin() + (cur[1] - pts[0][1]) * rot.cos()
}

/// 目前滑鼠位置對應的尺寸值。
fn live_dims(tool: SketchTool, pts: &[[f64; 2]], cur: [f64; 2]) -> [f64; 2] {
    let first = pts[0];
    let last = pts[pts.len() - 1];
    match (tool, pts.len()) {
        (SketchTool::Rect, _) => [(cur[0] - first[0]).abs(), (cur[1] - first[1]).abs()],
        (SketchTool::Ellipse, 2) => [minor_offset(pts, cur).abs(), 0.0],
        (SketchTool::ArcCenter, 2) => [
            (angle(first, cur) - angle(first, last))
                .to_degrees()
                .rem_euclid(360.0),
            0.0,
        ],
        (SketchTool::Polyline, _) => [length(last, cur), angle(last, cur).to_degrees()],
        _ => [length(first, cur), angle(first, cur).to_degrees()],
    }
}

/// 依輸入值（未輸入的沿用滑鼠位置）算出下一個放置點。
fn typed_point(tool: SketchTool, pts: &[[f64; 2]], cur: [f64; 2], v: [Option<f64>; 2]) -> [f64; 2] {
    let first = pts[0];
    let last = pts[pts.len() - 1];
    let live = live_dims(tool, pts, cur);
    let size = |i: usize| v[i].filter(|x| *x > 0.0).unwrap_or(live[i]);
    let sign = |x: f64| if x < 0.0 { -1.0 } else { 1.0 };
    let heading = |from: [f64; 2]| {
        v[1].map(f64::to_radians)
            .unwrap_or_else(|| angle(from, cur))
    };
    match (tool, pts.len()) {
        (SketchTool::Rect, _) => [
            first[0] + sign(cur[0] - first[0]) * size(0),
            first[1] + sign(cur[1] - first[1]) * size(1),
        ],
        (SketchTool::Ellipse, 1) => polar(first, size(0), heading(first)),
        (SketchTool::Ellipse, _) => {
            let rot = angle(first, pts[1]);
            polar(
                first,
                size(0),
                rot + sign(minor_offset(pts, cur)) * std::f64::consts::FRAC_PI_2,
            )
        }
        (SketchTool::ArcCenter, 2) => {
            let deg = v[0].filter(|x| *x > 0.0).unwrap_or(live[0]);
            polar(
                first,
                length(first, last),
                angle(first, last) + deg.to_radians(),
            )
        }
        (SketchTool::Polyline, _) => polar(last, size(0), heading(last)),
        _ => polar(first, size(0), angle(first, cur)),
    }
}

impl App {
    // ---------- 快速鍵 ----------

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        let was_focused = std::mem::take(&mut self.input.field_focused);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F1)) {
            self.chrome.help_open = !self.chrome.help_open;
        }
        // 匯入／單位／STEP 分流／匯出格式／截圖對話框自行處理 Enter／Esc
        if self.svg_dialog.is_some()
            || self.unit_dialog.is_some()
            || self.step_import_dialog.is_some()
            || self.export_format_dialog.is_some()
            || self.chrome.shot_dialog_open()
            || ctx.egui_wants_keyboard_input()
        {
            return;
        }
        let pressed = |key: Key| ctx.input(|i| i.key_pressed(key));
        let mods = ctx.input(|i| i.modifiers);
        if pressed(Key::Escape) {
            if !was_focused {
                self.escape();
            }
            return;
        }
        if self.chrome.help_open {
            return;
        }
        if let Some(text) = take_typed_number(ctx) {
            self.type_number(&text);
            return;
        }
        if pressed(Key::Enter) {
            self.enter_key();
            return;
        }
        let editing = self.sketch_session.is_some() || self.feature_session.is_some();
        let run = |app: &mut App, act: Act| app.run_act(act, Rect::NOTHING, ctx);
        // egui 把 Ctrl+C／V 轉成剪貼簿事件
        let copy = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
        let paste = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
        if copy || paste {
            if !editing {
                run(self, if copy { Act::Copy } else { Act::Paste });
            }
            return;
        }
        if mods.command {
            if pressed(Key::D) && !editing {
                run(self, Act::Duplicate);
            } else if pressed(Key::Z) && !mods.shift {
                run(self, Act::Undo);
            } else if pressed(Key::Y) || (pressed(Key::Z) && mods.shift) {
                run(self, Act::Redo);
            } else if pressed(Key::T) && !editing {
                run(self, Act::ToggleGizmo);
            } else if pressed(Key::A) && !editing {
                self.select_all();
            } else if pressed(Key::G) && !editing {
                run(self, if mods.shift { Act::Ungroup } else { Act::Group });
            } else if pressed(Key::S) {
                run(self, if mods.shift { Act::SaveAs } else { Act::Save });
            } else if pressed(Key::O) {
                run(self, Act::Open);
            } else if pressed(Key::N) {
                run(self, Act::NewDoc);
            } else if pressed(Key::E) {
                run(self, Act::ExportStl);
            }
            return;
        }
        if pressed(Key::F) {
            let now = ctx.input(|i| i.time);
            self.fit_all(now);
            ctx.request_repaint();
            return;
        }
        // v0.24：草圖模式按 D 切到智慧尺寸。
        if let Some(ss) = &mut self.sketch_session
            && !mods.alt
            && !mods.shift
            && pressed(Key::D)
        {
            ss.set_tool(SketchTool::Dimension);
            return;
        }
        if editing || mods.alt {
            return;
        }
        let has_sel = !self.session.selection.is_empty();
        if (pressed(Key::Delete) || pressed(Key::Backspace)) && has_sel {
            run(self, Act::Delete);
        } else if pressed(Key::H) {
            if mods.shift {
                run(self, Act::ShowAll);
            } else if has_sel {
                run(self, Act::Hide);
            }
        } else if mods.shift {
        } else if pressed(Key::M) {
            run(self, Act::ToggleGizmo);
        } else if pressed(Key::S) {
            if has_sel {
                run(self, Act::ScaleGizmo);
            } else {
                self.set_err(self.tr("err.scale.need_selection").to_owned());
            }
        } else if pressed(Key::U) {
            run(self, Act::Extrude);
        } else if pressed(Key::V) {
            run(self, Act::Revolve);
        } else if pressed(Key::P) {
            run(self, Act::PushPull);
        } else if pressed(Key::E) {
            run(self, Act::Fillet);
        } else if pressed(Key::K) {
            run(self, Act::EdgeTweak);
        } else if pressed(Key::C) {
            run(self, Act::Chamfer);
        } else if pressed(Key::J) {
            run(self, Act::Shell);
        } else if pressed(Key::A) {
            run(self, Act::Align);
        } else if pressed(Key::I) {
            run(self, Act::Measure(MeasureMode::Measure));
        } else if pressed(Key::T) {
            run(self, Act::Snap);
        }
    }

    /// Esc 由內而外逐層取消（順序同 V16）。
    fn escape(&mut self) {
        // v0.18 Stage 5：草圖拖曳中的 Esc 先取消拖曳（丟掉預覽，doc 沒動過）。
        let sketch_drag_cancelled = self
            .sketch_session
            .as_mut()
            .is_some_and(|ss| ss.drag_cancel());
        if sketch_drag_cancelled {
            self.set_ok(self.tr("msg.sketch.drag_cancelled").to_owned());
            return;
        }
        // 動畫沿路徑移動正在點草圖線段：先停止點選（已選的段落保留）
        if self.anim_path_picking() {
            if let Some(p) = self.anim.path.as_mut() {
                p.picking = false;
            }
            return;
        }
        // 打孔／共用孔待挖工具啟用中先取消
        if self.cancel_shared_hole_tool() {
            return;
        }
        if self.cancel_hole_tool() {
            return;
        }
        // 物件樹功能開著（兩側面板顯示中）：Esc 收起面板，工具列「物件樹」跟著恢復
        if self.dock.visible {
            self.dock_hide();
            return;
        }
        // 放置與縮放面板自行處理 Esc
        if self.panels.place.is_some() || self.scale_panel_open() {
            return;
        }
        if self.input.drag.take().is_some() || self.gizmo.is_dragging() {
            self.gizmo.cancel();
        } else if self.chrome.help_open {
            self.chrome.help_open = false;
        } else if self.mat_picker.open {
            self.mat_picker.open = false;
            self.mat_live_preview = None;
        } else if let Some(ss) = &mut self.sketch_session {
            self.input.dim = None;
            if !ss.cancel_step() {
                self.sketch_session = None;
                self.set_ok(self.tr("msg.sketch.exited").to_owned());
            }
        } else if self.feature_session.is_some() {
            self.feature_session = None;
            self.feature_preview = None;
            self.pending_verify = None;
            self.set_ok(self.tr("msg.feature.edit_cancelled").to_owned());
        } else if self.arrange.take().is_some() {
            self.set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.input.armed.take().is_some() {
            self.set_ok(self.tr("msg.tool.cancelled").to_owned());
        } else if self.chrome.nav.is_some() {
            self.chrome.nav = None;
        } else if self.gizmo.prompt.is_some() {
            self.gizmo.prompt = None;
            self.input.last_op = None;
        } else if self.gizmo.enabled && !self.session.selection.is_empty() {
            self.gizmo.enabled = false;
            self.input.last_op = None;
        } else if self.sub_sel.is_some() {
            self.sub_sel = None;
        } else {
            self.session.selection.clear();
            self.mat_live_preview = None;
        }
    }

    fn enter_key(&mut self) {
        if matches!(self.arrange, Some(Arrange::Nurbs(_))) {
            self.nurbs_commit();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Pattern(_))) {
            self.pattern_commit();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_confirm();
            return;
        }
        if matches!(self.arrange, Some(Arrange::Mesh(_))) {
            self.mesh_enter();
            return;
        }
        if self
            .feature_session
            .as_ref()
            .is_some_and(|f| f.verify_req_id.is_none())
        {
            self.commit_feature_session();
            return;
        }
        // 智慧尺寸的 Enter 由圖上的輸入框自己處理。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.tool == SketchTool::Dimension)
        {
            return;
        }
        // 草圖模式中按 Enter 完成開放聚合線／樣條線
        if let Some(ss) = &mut self.sketch_session
            && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&ss.sketch_id).cloned()
        {
            let sid = ss.sketch_id.clone();
            let action = ss.finish_open_chain(&sk, &self.i18n);
            self.apply_sketch_action(sid, action);
        }
    }

    fn apply_sketch_action(&mut self, sketch_id: String, action: SketchClickAction) {
        match action {
            SketchClickAction::UpdateEntities(entities, msg) => {
                self.exec(Command::SetSketchEntities {
                    id: sketch_id,
                    entities,
                });
                self.set_ok(msg);
            }
            SketchClickAction::UpdateEntitiesWithConstraints(entities, constraints, msg) => {
                // 先寫圖元，再逐條發 AddConstraint（走 session.execute 才能逐條收錯誤，
                // 其餘記帳比照 exec：成功加 doc_rev、失敗 force_resync）。
                match self.session.execute(Command::SetSketchEntities {
                    id: sketch_id.clone(),
                    entities,
                }) {
                    Ok(_) => {
                        self.doc_rev = self.doc_rev.wrapping_add(1);
                        self.gizmo.prompt = None;
                        let mut failed: Option<String> = None;
                        for c in constraints {
                            match self.session.execute(Command::AddConstraint {
                                sketch_id: sketch_id.clone(),
                                constraint: c,
                            }) {
                                Ok(_) => self.doc_rev = self.doc_rev.wrapping_add(1),
                                Err(e) => {
                                    if failed.is_none() {
                                        failed = Some(e);
                                    }
                                }
                            }
                        }
                        match failed {
                            None => self.set_ok(msg),
                            Some(e) => self.set_err(e),
                        }
                    }
                    Err(e) => {
                        self.inspector.force_resync();
                        self.set_err(e);
                    }
                }
            }
            SketchClickAction::Msg(m) => self.set_ok(m),
            SketchClickAction::Err(e) => self.set_err(e),
            SketchClickAction::None | SketchClickAction::RequestProjectFace => {}
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.sub_sel = None;
        self.session.selection = self
            .session
            .doc
            .nodes
            .iter()
            .filter(|n| !n.hidden())
            .map(|n| n.id().to_owned())
            .collect();
        let n = self.session.selection.len();
        self.set_ok(self.tr_args("msg.select.all", &[("count", &n.to_string())]));
    }

    /// 沒有欄位在輸入時直接打數字：送到目前工具的主要欄位。
    fn type_number(&mut self, text: &str) {
        if self.arrange.is_some() {
            self.pattern_type(text);
        } else if let Some(ss) = &self.sketch_session {
            let key = (ss.tool, ss.draft_pts.len());
            if let Some(d) = self.input.dim.as_mut().filter(|d| d.key == key) {
                d.bufs[0] = text.to_owned();
                d.typed[0] = true;
                d.take_focus = true;
            }
        } else if let Some(fs) = &mut self.feature_session {
            fs.type_into_main(text);
        } else if self.gizmo.enabled
            && let Some(op) = &self.input.last_op
            && op.rev == self.doc_rev
            && op.ids == self.session.selection
        {
            self.gizmo.prompt = Some(GizmoNumericPrompt {
                handle: op.handle,
                pivot: op.pivot,
                ids: op.ids.clone(),
                buf: text.to_owned(),
                focus_requested: true,
                select_all: false,
                replace_rev: Some(op.rev),
            });
        }
    }

    /// 執行 Gizmo 產生的指令，並記住單軸操作供「直接打數字修改上一步」。
    pub(crate) fn exec_gizmo(&mut self, cmd: Command) {
        let single = |v: &[f64; 3], rest: f64| {
            let mut axes = (0..3).filter(|&a| (v[a] - rest).abs() > 1e-9);
            axes.next().filter(|_| axes.next().is_none())
        };
        let op = match &cmd {
            Command::Translate { ids, delta } => {
                single(delta, 0.0).map(|a| (GizmoHandle::Move(a as _), [0.0; 3], ids.clone()))
            }
            Command::Rotate {
                ids, axis, pivot, ..
            } => single(axis, 0.0).map(|a| (GizmoHandle::Rotate(a as _), *pivot, ids.clone())),
            Command::Scale { ids, factor, pivot } => {
                let handle = if (factor[0] - factor[1]).abs() < 1e-9
                    && (factor[1] - factor[2]).abs() < 1e-9
                {
                    Some(GizmoHandle::ScaleUniform)
                } else {
                    single(factor, 1.0).map(|a| GizmoHandle::Scale(a as _))
                };
                handle.zip(*pivot).map(|(h, p)| (h, p, ids.clone()))
            }
            _ => None,
        };
        // 使用者指定過 Gizmo 中心時，移動後中心要跟著物體走；旋轉與縮放繞著它，它自己不動
        let keep_pivot = self
            .gizmo
            .custom_pivot_for(&self.session.selection, self.doc_rev);
        let shift = match &cmd {
            Command::Translate { delta, .. } => DVec3::from_array(*delta),
            _ => DVec3::ZERO,
        };
        self.exec(cmd);
        if !self.status_err
            && let Some(p) = keep_pivot
        {
            self.gizmo.custom_pivot = Some(crate::gizmo_ctrl::CustomPivot {
                ids: self.session.selection.clone(),
                point: p + shift,
                rev: self.doc_rev,
            });
        }
        self.input.last_op = op.filter(|_| !self.status_err).map(|(handle, pivot, ids)| {
            self.session.selection = ids.clone();
            LastOp {
                handle,
                pivot: DVec3::from_array(pivot),
                ids,
                rev: self.doc_rev,
            }
        });
    }

    // ---------- 先選工具再點目標 ----------

    fn armed_ready(&self, a: Armed) -> bool {
        let faces = matches!(&self.sub_sel, Some(SubSelection::Faces { .. }));
        let planar = matches!(
            &self.sub_sel,
            Some(SubSelection::Faces {
                last_planar: true,
                ..
            })
        );
        let region = matches!(&self.sub_sel, Some(SubSelection::SketchRegion { .. }))
            || self.session.selection.first().is_some_and(|id| {
                matches!(self.session.doc.find(id), Some(SceneNode::Sketch(sk))
                    if sk.face_contours.is_some() && a == Armed::Extrude
                        || self.sketch_regions.get(&sketch_entities_sig(&sk.entities)).is_some_and(|r| !r.is_empty()))
            });
        match a {
            Armed::Extrude => planar || region,
            Armed::PushPull => planar,
            Armed::Revolve => region,
            Armed::Fillet | Armed::Chamfer => {
                matches!(&self.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
            }
            Armed::EdgeTweak => {
                matches!(&self.sub_sel, Some(SubSelection::Edges { edges, .. }) if !edges.is_empty())
                    || matches!(&self.sub_sel, Some(SubSelection::Vertex { .. }))
            }
            Armed::Shell => {
                faces
                    || (self.session.selection.len() == 1
                        && matches!(
                            self.session.doc.get(&self.session.selection[0]),
                            Some(SceneNode::Solid(_))
                        ))
            }
            // 文字錨點必須由點擊位置決定（不是面中心），已有面選取也不直接開始
            Armed::Text => false,
            // 草圖平面必須由點擊決定（點空白處就是水平面），不能用既有選取直接開始
            Armed::SketchPlane(_) => false,
        }
    }

    fn start_armed(&mut self, a: Armed) {
        self.input.armed = None;
        match a {
            Armed::Extrude | Armed::PushPull => self.start_extrude_action(),
            Armed::Revolve => self.start_revolve_action(),
            Armed::EdgeTweak => self.start_edge_tweak(),
            Armed::Fillet => self.start_edge_feature(false),
            Armed::Chamfer => self.start_edge_feature(true),
            Armed::Shell => self.start_shell(),
            // 理論上不會走到（armed_ready 永遠 false）；防禦性重新進入待定位
            Armed::Text => {
                self.input.armed = Some(Armed::Text);
                self.set_ok(Armed::Text.prompt(&self.i18n).to_owned());
            }
            Armed::SketchPlane(_) => {
                self.input.armed = Some(a);
                self.set_ok(a.prompt(&self.i18n).to_owned());
            }
        }
    }

    pub(crate) fn arm_or_start(&mut self, a: Armed) {
        if self.armed_ready(a) {
            self.start_armed(a);
            return;
        }
        self.sketch_session = None;
        self.feature_session = None;
        self.feature_preview = None;
        self.pending_verify = None;
        self.sub_sel = None;
        self.session.selection.clear();
        self.gizmo.cancel();
        self.chrome.nav = None;
        self.input.armed = Some(a);
        self.set_ok(a.prompt(&self.i18n).to_owned());
    }

    /// 場景點選之後：等待中的工具若已取得目標就開始。
    pub(crate) fn fire_armed(&mut self) {
        if let Some(a) = self.input.armed
            && self.armed_ready(a)
        {
            self.start_armed(a);
        }
    }

    pub(crate) fn effective_pick_filter(&self) -> PickFilter {
        match (
            self.input.armed,
            self.feature_session.as_ref().map(|f| &f.kind),
        ) {
            (Some(Armed::Fillet | Armed::Chamfer | Armed::EdgeTweak), _)
            | (
                _,
                Some(
                    FeatureKind::Fillet { .. }
                    | FeatureKind::Chamfer { .. }
                    | FeatureKind::EdgeTweak { .. },
                ),
            ) => PickFilter::Edge,
            (Some(Armed::PushPull | Armed::Shell | Armed::Text | Armed::SketchPlane(_)), _)
            | (_, Some(FeatureKind::Shell { .. } | FeatureKind::TextExtrude { .. })) => {
                PickFilter::Face
            }
            _ => self.pick_filter,
        }
    }

    // ---------- 草圖：先選面再開始 ----------

    /// 草圖待選面時點場景：點實體的平面就畫在那個面上（點位吸附面的角點、中點、圓心），
    /// 點空白處用目前選的預設平面（水平面、正面或側面），點曲面提示改點平面並維持待選。選好後進入草圖並套用 `tool`。
    pub(crate) fn sketch_plane_click(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        tool: SketchTool,
        now: f64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        let (t, host_id) = match hit {
            Some(hit) if hit.planar => {
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                let m = DMat4::from_cols_array(&frame_from_face(hit.point, hit.normal));
                (mat_to_t(m), Some(hit.solid_id))
            }
            Some(_) => {
                self.set_err(self.tr("err.sketch.need_plane").to_owned());
                return;
            }
            None => (
                Self::default_sketch_transform_for(self.input.sketch_plane),
                None,
            ),
        };
        self.input.armed = None;
        self.start_sketch_at(t, host_id, now);
        if let Some(s) = &mut self.sketch_session {
            s.cancel_step();
            s.tool = tool;
        }
    }

    // ---------- 文字：點面任意定位 ----------

    /// 射線與地面（Z = 0）的交點；平行或交點在背後回 `None`。
    fn ground_point(orig: Vec3, dir: Vec3) -> Option<Vec3> {
        if dir.z.abs() < 1e-6 {
            return None;
        }
        let t = -orig.z / dir.z;
        (t > 0.0 && t.is_finite()).then(|| orig + dir * t)
    }

    /// 在錨點開文字面板：錨點是文字中心（輪廓以原點為中心），
    /// 座標系由面法向決定；有 host 面時依面尺寸估算預設字高。
    fn begin_text_at(
        &mut self,
        anchor: Vec3,
        normal: Vec3,
        host_id: Option<String>,
        face_bounds: Option<(Vec3, Vec3)>,
    ) {
        let frame = DMat4::from_cols_array(&frame_from_face(anchor, normal));
        let span = face_bounds.map(|(mn, mx)| face_text_span(mn, mx, frame));
        self.sketch_session = None;
        let mut fs = FeatureSession::new(FeatureKind::TextExtrude {
            t: mat_to_t(frame),
            host_id,
            anchor_world: anchor,
            normal_world: normal,
        });
        fs.apply_auto_text_height(span);
        self.feature_session = Some(fs);
        self.feature_preview = None;
    }

    /// 文字待定位時點場景：點平面以射線命中點為錨點開面板；
    /// 點空地落在地面（無 host）；點曲面提示改點平面，保持待定位。Esc 取消。
    pub(crate) fn text_place_click(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        match hit {
            Some(hit) if hit.planar => {
                // 錨點吸附面的角點、邊中點、圓心與面中心（和打孔一致）
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                self.input.armed = None;
                self.begin_text_at(
                    hit.point,
                    hit.normal,
                    Some(hit.solid_id),
                    Some((hit.face_min, hit.face_max)),
                );
            }
            Some(_) => {
                self.set_err(self.tr("err.feature.text_need_plane").to_owned());
            }
            None => match Self::ground_point(orig, dir) {
                Some(p) => {
                    self.input.armed = None;
                    self.begin_text_at(p, Vec3::Z, None, None);
                }
                None => {
                    self.set_err(self.tr("err.feature.text_need_plane").to_owned());
                }
            },
        }
    }

    /// 文字面板開啟中點場景：把錨點移到新點擊位置（平面命中點或地面），
    /// 字高若仍是自動預設則依新面尺寸重估；點曲面不移位並提示。
    fn text_reanchor_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let hit = {
            let targets = self.collect_solid_pick_targets();
            pick_scene_solid(orig, dir, &targets)
        };
        let (anchor, normal, host_id, face_bounds) = match hit {
            Some(hit) if hit.planar => {
                let hit = self.snap_hit_to_face(hit, x, y, w, h);
                (
                    hit.point,
                    hit.normal,
                    Some(hit.solid_id),
                    Some((hit.face_min, hit.face_max)),
                )
            }
            Some(_) => {
                self.set_err(self.tr("err.feature.text_need_plane").to_owned());
                return;
            }
            None => match Self::ground_point(orig, dir) {
                Some(p) => (p, Vec3::Z, None, None),
                None => return,
            },
        };
        let frame = DMat4::from_cols_array(&frame_from_face(anchor, normal));
        let span = face_bounds.map(|(mn, mx)| face_text_span(mn, mx, frame));
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        {
            let FeatureKind::TextExtrude {
                t,
                host_id: host,
                anchor_world,
                normal_world,
            } = &mut fs.kind
            else {
                return;
            };
            *t = mat_to_t(frame);
            *host = host_id;
            *anchor_world = anchor;
            *normal_world = normal;
        }
        fs.apply_auto_text_height(span);
    }

    /// 特徵編輯中點選場景：加選／取消同一實體的邊（圓角、倒角、微調）或開口面（薄殼）；
    /// 文字則是點面移位錨點。
    pub(crate) fn feature_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        if self
            .feature_session
            .as_ref()
            .is_none_or(|f| f.verify_req_id.is_some())
        {
            return;
        }
        if matches!(
            self.feature_session.as_ref().map(|f| &f.kind),
            Some(FeatureKind::TextExtrude { .. })
        ) {
            self.text_reanchor_click(orig, dir, x, y, w, h);
            return;
        }
        if self.picking_revolve_axis() {
            self.revolve_axis_click(orig, dir, x, y, w, h);
            return;
        }
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(&self.camera, w, h, x, y, &targets, 7.5).map(|e| {
            (
                e.solid_id,
                e.top_id,
                e.edge_index,
                [e.point.x as f64, e.point.y as f64, e.point.z as f64],
                e.px_dist,
            )
        });
        let vertex = pick_vertex(&self.camera, w, h, x, y, &targets, 7.0)
            .map(|v| (v.solid_id, v.top_id, v.point, v.px_dist));
        let edge_px = edge.as_ref().map(|e| e.4);
        let face = pick_scene_solid(orig, dir, &targets);
        drop(targets);
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        match &mut fs.kind {
            FeatureKind::Fillet {
                solid_id, edges, ..
            }
            | FeatureKind::Chamfer {
                solid_id, edges, ..
            } => {
                let Some((sid, top_id, edge, point, _)) = edge.filter(|e| e.0 == *solid_id) else {
                    return;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if edges.len() > 1 => {
                        edges.remove(i);
                    }
                    Some(_) => return,
                    None => edges.push(edge),
                }
                *edges = sorted_unique_u32(std::mem::take(edges));
                self.sub_sel = Some(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges: edges.clone(),
                    points: vec![point],
                });
            }
            FeatureKind::EdgeTweak {
                solid_id,
                edges,
                points,
                world,
                ..
            } => {
                // 點端點：加選／取消該頂點（points 存實體局部座標）；
                // 點邊：加選／取消整條邊（點擊點只作浮動列錨點，不進 points）。
                // 點擊位置明顯靠近端點才算選端點，否則走選邊
                let vertex =
                    vertex.filter(|v| v.0 == *solid_id && edge_px.is_none_or(|ep| v.3 <= ep + 1.0));
                if let Some((sid, top_id, vp, _)) = vertex {
                    let local = world
                        .inverse()
                        .transform_point3(DVec3::new(vp.x as f64, vp.y as f64, vp.z as f64))
                        .to_array();
                    match points
                        .iter()
                        .position(|p| (0..3).all(|i| (p[i] - local[i]).abs() < 1e-6))
                    {
                        Some(i) if !(edges.is_empty() && points.len() == 1) => {
                            points.remove(i);
                        }
                        Some(_) => return,
                        None => points.push(local),
                    }
                    self.sub_sel = Some(SubSelection::Vertex {
                        solid_id: sid,
                        top_id,
                        point: vp,
                    });
                    return;
                }
                let Some((sid, top_id, edge, point, _)) = edge.filter(|e| e.0 == *solid_id) else {
                    return;
                };
                match edges.iter().position(|e| *e == edge) {
                    Some(i) if !(points.is_empty() && edges.len() == 1) => {
                        edges.remove(i);
                    }
                    Some(_) => return,
                    None => edges.push(edge),
                }
                self.sub_sel = Some(SubSelection::Edges {
                    solid_id: sid,
                    top_id,
                    edges: edges.clone(),
                    points: vec![point],
                });
            }
            FeatureKind::Shell {
                solid_id, faces, ..
            } => {
                let Some(hit) = face.filter(|f| f.solid_id == *solid_id) else {
                    return;
                };
                match faces.iter().position(|f| *f == hit.face_index) {
                    Some(i) => {
                        faces.remove(i);
                    }
                    None => faces.push(hit.face_index),
                }
                self.sub_sel = Some(SubSelection::Faces {
                    solid_id: hit.solid_id,
                    faces: faces.clone(),
                    last_planar: hit.planar,
                    last_point: hit.face_center,
                    last_normal: hit.normal,
                });
            }
            _ => {}
        }
    }

    // ---------- 旋轉成形：點直線當軸 ----------

    pub(crate) fn picking_revolve_axis(&self) -> bool {
        self.feature_session
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FeatureKind::RevolveSketch { .. }))
    }

    /// 滑鼠下可當旋轉軸的直線：輪廓草圖內的直線優先，其次是實體的直線邊。
    /// 回傳世界座標兩端點；點到曲線邊時回傳 `Err`。
    fn axis_line_under(
        &self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> Option<Result<(Vec3, Vec3), ()>> {
        let FeatureKind::RevolveSketch {
            sketch_id,
            sketch_world,
            ..
        } = &self.feature_session.as_ref()?.kind
        else {
            return None;
        };
        if let Some(SceneNode::Sketch(sk)) = self.session.doc.find(sketch_id)
            && let Some(local) = ray_to_sketch_local(orig, dir, *sketch_world)
        {
            let at = sketch_world
                .transform_point3(DVec3::new(local.x as f64, local.y as f64, 0.0))
                .as_vec3();
            let tol = f64::from(self.camera.world_per_px(at, h) * 8.0).max(0.5);
            let lines: Vec<SketchEntity> = sk
                .entities
                .iter()
                .filter(|e| matches!(e, SketchEntity::Line { .. }))
                .cloned()
                .collect();
            if let Some(SketchEntity::Line { a, b, .. }) =
                nearest_entity(&lines, [local.x as f64, local.y as f64], tol)
            {
                let world = |p: &[f64; 2]| {
                    sketch_world
                        .transform_point3(DVec3::new(p[0], p[1], 0.0))
                        .as_vec3()
                };
                return Some(Ok((world(a), world(b))));
            }
        }
        let targets = self.collect_solid_pick_targets();
        let edge = pick_edge(&self.camera, w, h, x, y, &targets, 7.5)?;
        let target = targets.iter().find(|t| t.solid_id == edge.solid_id)?;
        Some(straight_edge_ends(target.mesh, edge.edge_index, target.model).ok_or(()))
    }

    pub(crate) fn revolve_axis_hover(
        &mut self,
        orig: Vec3,
        dir: Vec3,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let line = self
            .axis_line_under(orig, dir, x, y, w, h)
            .and_then(Result::ok);
        self.hovered_top_id = None;
        self.hover_sub = None;
        if let Some(fs) = &mut self.feature_session {
            fs.axis_hover = line;
        }
    }

    fn revolve_axis_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let Some(line) = self.axis_line_under(orig, dir, x, y, w, h) else {
            return;
        };
        let Ok((a, b)) = line else {
            self.set_err(self.tr("err.revolve.need_line").to_owned());
            return;
        };
        let Some(fs) = &mut self.feature_session else {
            return;
        };
        let FeatureKind::RevolveSketch {
            sketch_world,
            custom_axis,
            ..
        } = &mut fs.kind
        else {
            return;
        };
        let Some(axis) = axis_in_sketch(*sketch_world, a, b) else {
            self.set_err(self.tr("err.revolve.bad_axis").to_owned());
            return;
        };
        *custom_axis = Some(axis);
        fs.axis_mode = RevolveAxisMode::CustomEdge;
        // 不搶焦點：接著直接打數字會取代角度欄舊值，Enter 套用
        self.set_ok(self.tr("msg.revolve.axis_set").to_owned());
    }

    // ---------- 框選與沿格面拖移 ----------

    pub(crate) fn scene_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32, additive: bool) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_start(x, y, w, h);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_drag_start(x, y, w, h);
            return;
        }
        // v0.18 Stage 5：草圖模式 Select 工具下的拖曳（端點／本體），命中就接管。
        if self.try_sketch_drag_start(x, y, w, h) {
            return;
        }
        if self.panels.place.is_some()
            || self.sketch_session.is_some()
            || self.feature_session.is_some()
            || self.input.armed.is_some()
            || self.arrange.is_some()
            || self.scale_panel_open()
        {
            return;
        }
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let filter = self.pick_filter;
        let (sketch, solid, on_sub) = {
            let solids = self.collect_solid_pick_targets();
            let sketches = self.collect_sketch_pick_targets();
            let solid = pick_scene_solid(orig, dir, &solids);
            let sketch = pick_sketch(orig, dir, |p| self.camera.world_per_px(p, h), &sketches)
                .filter(|s| {
                    solid
                        .as_ref()
                        .is_none_or(|so| s.distance <= so.distance + 0.8)
                });
            let near = |p: Vec3| {
                solid
                    .as_ref()
                    .is_none_or(|so| (p - orig).length() <= so.distance + 2.5)
            };
            let on_sub = (matches!(filter, PickFilter::Auto | PickFilter::Vertex)
                && pick_vertex(&self.camera, w, h, x, y, &solids, 7.0)
                    .is_some_and(|v| near(v.point)))
                || (matches!(filter, PickFilter::Auto | PickFilter::Edge)
                    && pick_edge(&self.camera, w, h, x, y, &solids, 7.5)
                        .is_some_and(|e| near(e.point)));
            (
                sketch.map(|s| (s.top_id, orig + dir * s.distance)),
                solid.map(|s| (s.top_id, orig + dir * s.distance)),
                on_sub,
            )
        };
        if sketch.is_none() && on_sub {
            return;
        }
        self.input.drag = match sketch.or(solid) {
            Some((top_id, point)) => {
                if additive {
                    return;
                }
                if !self.session.selection.contains(&top_id) {
                    self.session.selection = vec![top_id];
                }
                self.sub_sel = None;
                self.gizmo.prompt = None;
                Some(SceneDrag::Free {
                    ids: self.session.selection.clone(),
                    plane_z: point.z,
                    start: point,
                    delta: [0.0; 3],
                })
            }
            None => Some(SceneDrag::Box {
                from: [x, y],
                to: [x, y],
                size: [w, h],
                additive,
            }),
        };
    }

    pub(crate) fn scene_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_move(x, y, w, h, alt);
            return;
        }
        if matches!(self.arrange, Some(Arrange::Resize(_))) {
            self.resize_drag_move(x, y, w, h, alt);
            return;
        }
        // v0.18 Stage 5：草圖拖曳中的 pointer move（端點即時求解／本體平移預覽）。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.drag_active())
        {
            self.sketch_drag_move(x, y, w, h, alt);
            return;
        }
        let step = if self.snap_cfg.enabled && !alt {
            self.snap_cfg.grid_step_mm
        } else {
            0.0
        };
        match &mut self.input.drag {
            Some(SceneDrag::Box { to, size, .. }) => {
                *to = [x, y];
                *size = [w, h];
            }
            Some(SceneDrag::Free {
                plane_z,
                start,
                delta,
                ..
            }) => {
                let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
                if dir.z.abs() < 1e-4 {
                    return;
                }
                let t = (*plane_z - orig.z) / dir.z;
                if t <= 0.0 {
                    return;
                }
                let raw = (orig + dir * t - *start).as_dvec3();
                let snap = |v: f64| {
                    if step > 0.0 {
                        (v / step).round() * step
                    } else {
                        v
                    }
                };
                *delta = [snap(raw.x), snap(raw.y), 0.0];
            }
            None => {}
        }
    }

    pub(crate) fn scene_drag_end(&mut self) {
        if self.nurbs_edit_active() {
            self.nurbs_drag_end();
            return;
        }
        // v0.18 Stage 5：草圖拖曳放開——只有這裡寫一個 Command。
        if self
            .sketch_session
            .as_ref()
            .is_some_and(|ss| ss.drag_active())
        {
            self.sketch_drag_end();
            return;
        }
        self.resize_drag_end();
        match self.input.drag.take() {
            Some(SceneDrag::Free { ids, delta, .. }) => {
                if delta != [0.0; 3] {
                    self.exec(Command::Translate { ids, delta });
                    if !self.status_err {
                        self.set_ok(self.tr_args(
                            "msg.move.done",
                            &[("x", &num(delta[0])), ("y", &num(delta[1]))],
                        ));
                    }
                }
            }
            Some(SceneDrag::Box {
                from,
                to,
                size,
                additive,
            }) => {
                let area = Rect::from_two_pos(pos2(from[0], from[1]), pos2(to[0], to[1]));
                let crossing = to[0] < from[0];
                let ids: Vec<String> = self
                    .session
                    .doc
                    .nodes
                    .iter()
                    .filter(|n| !n.hidden())
                    .filter(|n| {
                        self.screen_rect_of(n.id(), size).is_some_and(|r| {
                            if crossing {
                                area.intersects(r)
                            } else {
                                area.contains_rect(r)
                            }
                        })
                    })
                    .map(|n| n.id().to_owned())
                    .collect();
                if !additive {
                    self.session.selection.clear();
                }
                for id in ids {
                    if !self.session.selection.contains(&id) {
                        self.session.selection.push(id);
                    }
                }
                self.sub_sel = None;
                self.gizmo.prompt = None;
                self.mat_live_preview = None;
                let n = self.session.selection.len();
                if n > 0 {
                    self.set_ok(self.tr_args("msg.select.count", &[("count", &n.to_string())]));
                }
            }
            None => {}
        }
    }

    // ---------- v0.18 Stage 5：草圖拖動求解 ----------

    /// 草圖模式 Select 工具下的拖曳開始（端點優先於本體）。
    /// 回傳 true 表示已開始草圖拖曳，呼叫端不要再走場景拖曳。
    /// 畫圖工具（Rect／Circle／Polyline 等）的點擊流程完全不動。
    fn try_sketch_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some(ss) = &self.sketch_session else {
            return false;
        };
        if ss.tool != SketchTool::Select
            || self.panels.place.is_some()
            || self.feature_session.is_some()
            || self.input.armed.is_some()
            || self.arrange.is_some()
            || self.scale_panel_open()
        {
            return false;
        }
        let sid = ss.sketch_id.clone();
        let (Some(world), Some(SceneNode::Sketch(sk))) = (
            self.session.doc.world_of(&sid),
            self.session.doc.find(&sid).cloned(),
        ) else {
            return false;
        };
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            return false;
        };
        let local = [lp.x as f64, lp.y as f64];
        // 命中容差與 `on_click` 的 Select 判定一致（10px，下限 1mm）。
        let wpp = self
            .camera
            .world_per_px(world.transform_point3(DVec3::ZERO).as_vec3(), h);
        let tol = (f64::from(wpp) * 10.0).max(1.0);
        let Some(ss) = &mut self.sketch_session else {
            return false;
        };
        ss.drag_start(&sk.entities, local, tol)
    }

    /// 草圖拖曳中的 pointer move：端點改點＋即時 `solve()`，
    /// 本體只平移預覽；中間態不寫 Command（見 `SketchSession::drag_move`）。
    /// 拖曳座標先過吸附（`snap_enabled`／Alt 暫停／`grid_step_mm` 都在
    /// `drag_move` 內處理，這裡只把 ray 轉出的局部座標、草圖世界矩陣、
    /// world_per_px 與 Alt 傳進去）。
    fn sketch_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        let Some(ss) = &self.sketch_session else {
            return;
        };
        let sid = ss.sketch_id.clone();
        let (Some(world), Some(SceneNode::Sketch(sk))) = (
            self.session.doc.world_of(&sid),
            self.session.doc.find(&sid).cloned(),
        ) else {
            return;
        };
        let cons = sk.constraints.clone();
        let (orig, dir) = self.camera.ray_from_screen(x, y, w, h);
        let Some(lp) = ray_to_sketch_local(orig, dir, world) else {
            return;
        };
        let local = [lp.x as f64, lp.y as f64];
        let wpp = self
            .camera
            .world_per_px(world.transform_point3(DVec3::ZERO).as_vec3(), h);
        let toast = {
            let Some(ss) = &mut self.sketch_session else {
                return;
            };
            ss.drag_move(&cons, local, world, wpp, alt, &self.i18n)
        };
        if let Some(msg) = toast {
            self.set_err(msg);
        }
    }

    /// 草圖拖曳放開：只有這裡寫一個 `Command::SetSketchEntities`
    /// （undo 一次回到拖動前）；端點拖曳寫 `last_good`，本體拖曳先 `solve()`
    /// 一次，失敗還原＋toast，不寫半成品。
    fn sketch_drag_end(&mut self) {
        let Some(ss) = &self.sketch_session else {
            return;
        };
        let sid = ss.sketch_id.clone();
        let cons = match self.session.doc.find(&sid).cloned() {
            Some(SceneNode::Sketch(sk)) => sk.constraints,
            _ => return,
        };
        let end = {
            let Some(ss) = &mut self.sketch_session else {
                return;
            };
            ss.drag_end(&cons, &self.i18n)
        };
        match end {
            SketchDragEnd::NoChange => {}
            SketchDragEnd::Commit(entities) => {
                self.exec(Command::SetSketchEntities { id: sid, entities });
                if !self.status_err {
                    self.set_ok(self.tr("msg.sketch.drag_done").to_owned());
                }
            }
            SketchDragEnd::CommitEdge {
                entity_id,
                length,
                moving,
            } => {
                self.exec(Command::StretchSketchEdge {
                    sketch_id: sid,
                    entity_id,
                    length,
                    moving,
                });
                if !self.status_err {
                    self.set_ok(self.tr("msg.sketch.edge_stretched").to_owned());
                }
            }
            SketchDragEnd::Failed(msg) => self.set_err(msg),
        }
    }

    /// 最上層物體在畫面上的外框（視口局部座標）。
    pub(crate) fn screen_rect_of(&self, top_id: &str, size: [f32; 2]) -> Option<Rect> {
        // 用實際頂點投影，不用外框 8 個角：外框投影比看得到的輪廓大很多（有機網格約大 50%），
        // 框選時使用者得拖到遠超出物體的範圍才選得到；視相機只算一次，大網格也不會慢
        let mut rect = Rect::NOTHING;
        let vp = self.camera.view_proj(size[0] / size[1].max(1.0));
        let mut add = |p: Vec3| {
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w > 1e-5 {
                let ndc = clip.truncate() / clip.w;
                rect.extend_with(pos2(
                    (ndc.x * 0.5 + 0.5) * size[0],
                    (0.5 - ndc.y * 0.5) * size[1],
                ));
            }
        };
        for flat in crate::anim_ctrl::display_solids(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|f| f.top_id == top_id)
        {
            if let Some(dm) = self.meshes.get(&geom::geom_key(&flat.geom)) {
                for p in dm.positions.chunks_exact(3) {
                    add(flat
                        .world
                        .transform_point3(DVec3::new(
                            f64::from(p[0]),
                            f64::from(p[1]),
                            f64::from(p[2]),
                        ))
                        .as_vec3());
                }
            }
        }
        for sk in crate::anim_ctrl::display_sketches(&self.session.doc, &self.anim, self.explode_percent())
            .into_iter()
            .filter(|s| s.top_id == top_id)
        {
            for e in &sk.node.entities {
                for p in sample_entity(e, 24) {
                    add(sk
                        .world
                        .transform_point3(DVec3::new(p[0], p[1], 0.0))
                        .as_vec3());
                }
            }
        }
        rect.is_finite().then_some(rect)
    }

    // ---------- 浮在畫面上的輸入回饋 ----------

    pub(crate) fn input_overlays_ui(&mut self, ctx: &Context, stage: Rect) {
        self.annotation_labels_ui(ctx, stage);
        self.selection_box_ui(ctx, stage);
        self.sketch_dim_ui(ctx, stage);
        self.cursor_hint_ui(ctx, stage);
    }

    /// 需在整個介面繪製完後呼叫。
    pub(crate) fn remember_focus(&mut self, ctx: &Context) {
        self.input.field_focused = ctx.egui_wants_keyboard_input();
    }

    fn selection_box_ui(&self, ctx: &Context, stage: Rect) {
        let Some(SceneDrag::Box { from, to, .. }) = &self.input.drag else {
            return;
        };
        let area = Rect::from_two_pos(
            stage.min + vec2(from[0], from[1]),
            stage.min + vec2(to[0], to[1]),
        );
        let painter = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::unique("selection_box")))
            .with_clip_rect(stage);
        if to[0] < from[0] {
            let edge = Color32::from_rgb(44, 140, 60);
            painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(63, 163, 77, 30));
            let corners = [
                area.left_top(),
                area.right_top(),
                area.right_bottom(),
                area.left_bottom(),
                area.left_top(),
            ];
            painter.extend(egui::Shape::dashed_line(
                &corners,
                Stroke::new(1.0, edge),
                5.0,
                3.0,
            ));
        } else {
            painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(47, 116, 208, 30));
            painter.rect_stroke(
                area,
                0.0,
                Stroke::new(1.0, Color32::from_rgb(47, 116, 208)),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn sketch_dim_ui(&mut self, ctx: &Context, stage: Rect) {
        let Some(ss) = &self.sketch_session else {
            self.input.dim = None;
            return;
        };
        let (tool, pts) = (ss.tool, ss.draft_pts.clone());
        let labels = dim_labels(tool, pts.len());
        let (Some(cur), Some(world)) = (
            ss.hover_snap.as_ref().map(|h| h.local),
            self.session.doc.world_of(&ss.sketch_id),
        ) else {
            return;
        };
        if labels.is_empty() || pts.is_empty() {
            self.input.dim = None;
            return;
        }
        let key = (tool, pts.len());
        let mut dim = match self.input.dim.take() {
            Some(d) if d.key == key => d,
            _ => SketchDim {
                key,
                bufs: Default::default(),
                typed: [false; 2],
                focused: [false; 2],
                take_focus: false,
            },
        };
        let live = live_dims(tool, &pts, cur);
        let anchor = pts[pts.len() - 1];
        let anchor = world
            .transform_point3(DVec3::new(anchor[0], anchor[1], 0.0))
            .as_vec3();
        let Some(screen) = self
            .camera
            .world_to_screen(anchor, stage.width(), stage.height())
        else {
            self.input.dim = Some(dim);
            return;
        };
        let take_focus = std::mem::take(&mut dim.take_focus);
        let (mut enter, mut cancel) = (false, false);
        let i18n = &self.i18n;
        egui::Area::new(Id::unique("sketch_dims"))
            .order(Order::Foreground)
            .fixed_pos(stage.min + vec2(screen[0] + 18.0, screen[1] + 22.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                for (i, (label, unit)) in labels.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.0, Color32::from_rgb(10, 165, 189)))
                        .corner_radius(5.0)
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(i18n.t(label)).size(12.0));
                                // 焦點中的欄位不再跟著滑鼠改值；長度以顯示單位呈現
                                if !dim.typed[i] && !dim.focused[i] {
                                    dim.bufs[i] = if *unit == "mm" {
                                        self.unit().format_mm(live[i])
                                    } else {
                                        num(live[i])
                                    };
                                }
                                let r = ui.add_sized(
                                    [58.0, 20.0],
                                    egui::TextEdit::singleline(&mut dim.bufs[i]),
                                );
                                ui_kit::disable_ime_while_focused(ui, &r);
                                if i == 0 && take_focus {
                                    ui_kit::focus_field(
                                        ui.ctx(),
                                        &r,
                                        dim.bufs[i].chars().count(),
                                        false,
                                    );
                                } else if r.gained_focus() {
                                    // Tab／點擊進入欄位時全選，直接打字即取代
                                    ui_kit::focus_field(
                                        ui.ctx(),
                                        &r,
                                        dim.bufs[i].chars().count(),
                                        true,
                                    );
                                }
                                dim.focused[i] = r.has_focus();
                                if r.changed() {
                                    dim.bufs[i] = if *unit == "mm" {
                                        ui_kit::normalize_length_input(&dim.bufs[i])
                                    } else {
                                        normalize_ime_digits(&dim.bufs[i])
                                    };
                                    dim.typed[i] = true;
                                }
                                if r.lost_focus() {
                                    enter |= ui.input(|inp| inp.key_pressed(Key::Enter));
                                    cancel |= ui.input(|inp| inp.key_pressed(Key::Escape));
                                }
                                ui.label(
                                    RichText::new(if *unit == "mm" {
                                        self.unit().code()
                                    } else {
                                        *unit
                                    })
                                    .size(11.5)
                                    .weak(),
                                );
                            });
                        });
                }
            });
        if cancel {
            if let Some(ss) = &mut self.sketch_session {
                ss.cancel_step();
            }
        } else if enter {
            let value = |i: usize| {
                dim.typed[i]
                    .then(|| {
                        if labels.get(i).is_some_and(|(_, u)| *u == "mm") {
                            geom::units::parse_length(&dim.bufs[i], self.unit())
                        } else {
                            dim.bufs[i].trim().parse::<f64>().ok()
                        }
                    })
                    .flatten()
                    .filter(|v| v.is_finite())
            };
            let point = typed_point(tool, &pts, cur, [value(0), value(1)]);
            if let Some(ss) = &mut self.sketch_session
                && let Some(SceneNode::Sketch(sk)) = self.session.doc.find(&ss.sketch_id).cloned()
            {
                let at = world
                    .transform_point3(DVec3::new(point[0], point[1], 0.0))
                    .as_vec3();
                ss.hover_snap = Some(SketchSnapHit {
                    local: point,
                    world: at,
                    kind: SketchSnapKind::Free,
                });
                let sid = ss.sketch_id.clone();
                // 輸入值是精確座標：容差給 0，避免被吸到起點
                let action = ss.on_click(&sk, 0.0, &self.i18n, false);
                self.apply_sketch_action(sid, action);
            }
        } else {
            self.input.dim = Some(dim);
        }
    }

    fn cursor_hint_text(&self) -> Option<String> {
        if let Some(p) = &self.panels.place {
            return Some(self.tr_args(
                "panel.hint.place_cursor",
                &[("name", self.i18n.t(p.kind.label_key()))],
            ));
        }
        if let Some(a) = self.input.armed {
            return Some(a.prompt(&self.i18n).to_owned());
        }
        if let Some(h) = self.arrange_cursor_hint() {
            return Some(h.to_owned());
        }
        if let Some(ss) = &self.sketch_session {
            return (ss.tool != SketchTool::Select)
                .then(|| ss.tool.hint(ss.hint_step(), &self.i18n).to_owned());
        }
        if let Some(fs) = &self.feature_session {
            let key = match fs.kind {
                FeatureKind::ExtrudeSketch { .. } | FeatureKind::FaceExtrude { .. } => {
                    "panel.hint.feature_extrude"
                }
                FeatureKind::RevolveSketch { .. } => "panel.hint.feature_revolve",
                FeatureKind::Fillet { .. } => "panel.hint.feature_fillet",
                FeatureKind::Chamfer { .. } => "panel.hint.feature_chamfer",
                FeatureKind::EdgeTweak { .. } => "panel.hint.feature_edgetweak",
                FeatureKind::Shell { .. } => "panel.hint.feature_shell",
                FeatureKind::TextExtrude { .. } => "panel.hint.feature_text",
            };
            return Some(self.tr(key).to_owned());
        }
        self.scale_panel_open()
            .then(|| self.tr("panel.hint.scale_input").to_owned())
    }

    fn cursor_hint_ui(&self, ctx: &Context, stage: Rect) {
        if !self.input.pointer_on_stage || self.chrome.nav.is_some() {
            return;
        }
        let Some(pos) = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|p| stage.contains(*p))
        else {
            return;
        };
        let Some(text) = self.cursor_hint_text() else {
            return;
        };
        egui::Area::new(Id::unique("cursor_hint"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos + vec2(18.0, -12.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(223, 247, 226, 247))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(143, 212, 154)))
                    .corner_radius(6.0)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .size(12.0)
                                    .color(Color32::from_rgb(29, 94, 43)),
                            )
                            .extend(),
                        );
                    });
            });
    }

    // ---------- F1 操作說明 ----------

    pub(crate) fn help_ui(&mut self, ctx: &Context, stage: Rect) {
        if !self.chrome.help_open {
            return;
        }
        let union = self.tr("tool.union.label");
        let cut = self.tr("tool.cut.label");
        let common = self.tr("tool.common.label");
        let rows: [(&str, Cow<str>); 32] = [
            (
                self.tr("help.toolbar.title"),
                Cow::Borrowed(self.tr("help.toolbar.body")),
            ),
            (
                self.tr("help.place.title"),
                Cow::Borrowed(self.tr("help.place.body")),
            ),
            (
                self.tr("help.select.title"),
                Cow::Borrowed(self.tr("help.select.body")),
            ),
            (
                self.tr("help.move.title"),
                Cow::Borrowed(self.tr("help.move.body")),
            ),
            (
                self.tr("help.scale.title"),
                Cow::Borrowed(self.tr("help.scale.body")),
            ),
            (
                self.tr("help.align.title"),
                Cow::Borrowed(self.tr("help.align.body")),
            ),
            (
                self.tr("help.merge.title"),
                Cow::Owned(self.tr_args(
                    "help.merge.body",
                    &[("union", union), ("cut", cut), ("common", common)],
                )),
            ),
            (
                self.tr("help.sketch.title"),
                Cow::Borrowed(self.tr("help.sketch.body")),
            ),
            (
                self.tr("help.constraints.title"),
                Cow::Borrowed(self.tr("help.constraints.body")),
            ),
            (
                self.tr("help.extrude.title"),
                Cow::Borrowed(self.tr("help.extrude.body")),
            ),
            (
                self.tr("help.modify.title"),
                Cow::Borrowed(self.tr("help.modify.body")),
            ),
            (
                self.tr("help.text.title"),
                Cow::Borrowed(self.tr("help.text.body")),
            ),
            (
                self.tr("help.object_tree.title"),
                Cow::Borrowed(self.tr("help.object_tree.body")),
            ),
            (
                self.tr("help.part_library.title"),
                Cow::Borrowed(self.tr("help.part_library.body")),
            ),
            (
                self.tr("help.shared_holes.title"),
                Cow::Borrowed(self.tr("help.shared_holes.body")),
            ),
            (
                self.tr("help.thread_holes.title"),
                Cow::Borrowed(self.tr("help.thread_holes.body")),
            ),
            (
                self.tr("help.exploded.title"),
                Cow::Borrowed(self.tr("help.exploded.body")),
            ),
            (
                self.tr("help.step_assembly.title"),
                Cow::Borrowed(self.tr("help.step_assembly.body")),
            ),
            (
                self.tr("help.file.title"),
                Cow::Borrowed(self.tr("help.file.body")),
            ),
            (
                self.tr("help.units.title"),
                Cow::Borrowed(self.tr("help.units.body")),
            ),
            (
                self.tr("help.ai_drawing.title"),
                Cow::Borrowed(self.tr("help.ai_drawing.body")),
            ),
            (
                self.tr("help.view.title"),
                Cow::Borrowed(self.tr("help.view.body")),
            ),
            (
                self.tr("help.render.title"),
                Cow::Borrowed(self.tr("help.render.body")),
            ),
            (
                self.tr("help.material_library.title"),
                Cow::Borrowed(self.tr("help.material_library.body")),
            ),
            (
                self.tr("help.touch.title"),
                Cow::Borrowed(self.tr("help.touch.body")),
            ),
            (
                self.tr("help.snap.title"),
                Cow::Borrowed(self.tr("help.snap.body")),
            ),
            (
                self.tr("help.shortcuts.title"),
                Cow::Borrowed(self.tr("help.shortcuts.body")),
            ),
            (
                self.tr("help.copy_pattern.title"),
                Cow::Borrowed(self.tr("help.copy_pattern.body")),
            ),
            (
                self.tr("help.measure.title"),
                Cow::Borrowed(self.tr("help.measure.body")),
            ),
            (
                self.tr("help.smart_scale.title"),
                Cow::Borrowed(self.tr("help.smart_scale.body")),
            ),
            (
                self.tr("help.import2d.title"),
                Cow::Borrowed(self.tr("help.import2d.body")),
            ),
            (
                self.tr("help.mesh.title"),
                Cow::Borrowed(self.tr("help.mesh.body")),
            ),
        ];
        let mut open = true;
        let width = (stage.width() - 80.0).clamp(320.0, 760.0);
        egui::Window::new(self.tr_args("help.title", &[("version", env!("CARGO_PKG_VERSION"))]))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(stage.center())
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .max_height((stage.height() - 80.0).max(160.0))
                    .show(ui, |ui| {
                        egui::Grid::new("help")
                            .num_columns(2)
                            .striped(true)
                            .spacing([14.0, 7.0])
                            .show(ui, |ui| {
                                for (k, v) in rows {
                                    ui.strong(k);
                                    ui.scope(|ui| {
                                        ui.set_max_width(width - 180.0);
                                        ui.add(egui::Label::new(&*v).wrap());
                                    });
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.chrome.help_open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(length(a, b) < 1e-9, "{a:?} != {b:?}");
    }

    #[test]
    fn axis_converts_to_sketch_local() {
        // 草圖平面平移到 (10, 20, 30)
        let w = DMat4::from_translation(DVec3::new(10.0, 20.0, 30.0));
        let ax =
            axis_in_sketch(w, Vec3::new(10.0, 20.0, 30.0), Vec3::new(10.0, 45.0, 30.0)).unwrap();
        assert_eq!((ax.p, ax.d), ([0.0; 3], [0.0, 25.0, 0.0]));
        assert!(axis_in_sketch(w, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 9.0)).is_none());
    }

    #[test]
    fn typed_sketch_dimensions() {
        // 矩形：輸入值沿用滑鼠所在象限
        near(
            typed_point(
                SketchTool::Rect,
                &[[0.0, 0.0]],
                [-3.0, 4.0],
                [Some(30.0), Some(20.0)],
            ),
            [-30.0, 20.0],
        );
        near(
            typed_point(
                SketchTool::Rect,
                &[[0.0, 0.0]],
                [3.0, 4.0],
                [Some(30.0), None],
            ),
            [30.0, 4.0],
        );
        near(
            typed_point(
                SketchTool::Circle,
                &[[1.0, 1.0]],
                [4.0, 1.0],
                [Some(10.0), None],
            ),
            [11.0, 1.0],
        );
        near(
            typed_point(
                SketchTool::Polyline,
                &[[0.0, 0.0], [10.0, 0.0]],
                [12.0, 0.0],
                [Some(5.0), Some(90.0)],
            ),
            [10.0, 5.0],
        );
        near(
            typed_point(
                SketchTool::Ellipse,
                &[[0.0, 0.0], [10.0, 0.0]],
                [1.0, -2.0],
                [Some(4.0), None],
            ),
            [0.0, -4.0],
        );
        near(
            typed_point(
                SketchTool::ArcCenter,
                &[[0.0, 0.0], [5.0, 0.0]],
                [1.0, 1.0],
                [Some(90.0), None],
            ),
            [0.0, 5.0],
        );
    }
}
