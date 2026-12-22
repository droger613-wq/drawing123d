//! 對齊（A）與面貼齊（T）的工具狀態、3D 輔助圖示與下方面板。
//! 行為與文字對齊 V16 `appTools.ts`、`alignOverlay.ts`。
//!
//! 邊界：全部 Arrange 工具（align／snap／pattern／resize／
//! measure／mesh／nurbs）共用 ArrangeCtx（寫入）與 ArrangeView
//! （唯讀預覽／疊圖／提示），因為它們本來就共用同一個
//! `App.arrange` 狀態（各工具是 Arrange 的變體）；拆成多個
//! context 只會重複同一份狀態借用。跨域效果（狀態列、exec、
//! 進入工具的 session 清理、hover 標記、顯示網格快取、nurbs
//! 背景驗證提交）走 ArrangeExit 由 adapter 依序執行，Undo 邊界
//! 與執行順序和解耦前一致。

use crate::chrome::floating_frame;
use crate::measure_ctrl::{AnnotationPrefs, MeasureTool};
use crate::mesh_ctrl::MeshTool;
use crate::nurbs_ctrl::NurbsTool;
use crate::anim_ctrl::AnimState;
use crate::pattern_ctrl::PatternTool;
use crate::resize_ctrl::ResizeTool;
use doc::{Doc, SceneNode};
use egui::{vec2, Align2, Color32, Context, Id, Margin, Order, Rect, RichText};
use geom::align::{combined_box, is_aligned, AlignHandle, AlignMode};
use geom::{geom_key, sketch_entities_sig, BBox, DisplayMesh, LengthUnit, SketchRegion};
use glam::{DVec3, Vec3};
use i18n::I18n;
use session::Command;
use std::collections::HashMap;
use ui_kit::icons::Icons;
use viewport::align::{handle_segment, pick_handle, stem_length};
use viewport::facesnap::{FaceSnapKind, FaceSnapPoint};
use viewport::subpick::{face_triangle_positions, pick_scene_solid};
use viewport::{Camera, PickHit};
use viewport_egui::{FaceHighlight, PointMarker, SketchFillOverlay, ThickLineSegment};

const TITLE: Color32 = Color32::from_rgb(29, 79, 148);
const DOT: [f32; 4] = [0.15, 0.17, 0.19, 1.0];
const DOT_DONE: [f32; 4] = [0.55, 0.60, 0.66, 1.0];
const DOT_HOVER: [f32; 4] = [1.0, 0.48, 0.09, 1.0];
const FRAME: [f32; 4] = [0.17, 0.24, 0.31, 0.8];

/// 貼齊第一步點到的來源面。
pub(crate) struct SnapSource {
    top_id: String,
    solid_id: String,
    face: u32,
    point: [f64; 3],
    normal: [f64; 3],
    /// 來源面是否為平面；曲面（球、圓錐側面等）貼到平面時，預設疊在目標面的中心。
    planar: bool,
    /// 來源是端點（不是面）：端點貼齊只平移、不旋轉，`face`、`normal` 無意義。
    vertex: bool,
    rev: u64,
}

pub(crate) enum Arrange {
    /// `dot` 為 3D 黑點的懸停，`button` 為下方面板按鈕的懸停。
    Align { dot: Option<AlignHandle>, button: Option<AlignHandle> },
    Snap { source: Option<SnapSource>, hover: Option<(String, u32)> },
    Pattern(Box<PatternTool>),
    Measure(Box<MeasureTool>),
    /// 智慧縮放。
    Resize(Box<ResizeTool>),
    /// 網格轉實體。
    Mesh(Box<MeshTool>),
    /// 自由曲面（放樣、旋轉、掃掠）。
    Nurbs(Box<NurbsTool>),
}

/// arrange／pattern／resize 共用唯讀核心：文件、選取、翻譯、單位與
/// 顯示材料（相機、網格、動畫姿態）由 adapter 蒸餾，領域模組
/// 不碰 App 其他欄位。
#[derive(Clone, Copy)]
/// 唯讀快照：adapter 每幀蒸餾一次，context 內不回頭讀 App。
/// 新增欄位前先問能不能由既有欄位推導，避免快照膨脹。
pub(crate) struct ArrangeCore<'a> {
    pub(crate) doc: &'a Doc,
    pub(crate) selection: &'a [String],
    pub(crate) i18n: &'a I18n,
    pub(crate) unit: LengthUnit,
    pub(crate) unit_rev: u64,
    pub(crate) doc_rev: u64,
    pub(crate) camera: &'a Camera,
    pub(crate) meshes: &'a HashMap<String, DisplayMesh>,
    pub(crate) anim: &'a AnimState,
    pub(crate) explode_percent: f64,
    pub(crate) last_mesh_key: &'a HashMap<String, String>,
    pub(crate) snap_enabled: bool,
    pub(crate) snap_step: f64,
    /// 草圖／特徵／放置／武裝工具進行中（sync_arrange 據此關閉工具）。
    pub(crate) session_active: bool,
    /// 草圖區域快取（measure 取點用）。
    pub(crate) sketch_regions: &'a HashMap<String, Vec<SketchRegion>>,
    /// nurbs 背景驗證進行中（拖曳開始據此擋下）。
    pub(crate) pending_verify: bool,
}

impl ArrangeCore<'_> {
    pub(crate) fn bbox_for_ids(&self, only_ids: Option<&[String]>) -> Option<BBox> {
        crate::app::display::bbox_for_ids(self.doc, self.anim, self.explode_percent, self.meshes, only_ids)
    }

    pub(crate) fn solid_pick_targets(&self) -> Vec<viewport::subpick::SolidPickTarget<'_>> {
        crate::app::display::solid_pick_targets(self.doc, self.anim, self.explode_percent, self.meshes)
    }

    pub(crate) fn sketch_pick_targets(&self) -> Vec<viewport::subpick::SketchPickTarget<'_>> {
        crate::anim_ctrl::display_sketches(self.doc, self.anim, self.explode_percent)
            .into_iter()
            .map(|sk| {
                let sig = sketch_entities_sig(&sk.node.entities);
                let regs = self.sketch_regions.get(&sig).map(Vec::as_slice).unwrap_or(&[]);
                viewport::subpick::SketchPickTarget {
                    sketch_id: sk.node.id.as_str(),
                    top_id: sk.top_id,
                    world: sk.world,
                    entities: &sk.node.entities,
                    regions: regs,
                }
            })
            .collect()
    }

    pub(crate) fn face_snap_for_hit(&self, hit: &PickHit, x: f32, y: f32, w: f32, h: f32) -> Option<FaceSnapPoint> {
        crate::face_snap::face_snap_for_hit(
            self.doc,
            self.anim,
            self.explode_percent,
            self.meshes,
            self.last_mesh_key,
            self.camera,
            hit,
            x,
            y,
            w,
            h,
        )
    }
}

/// 唯讀檢視：預覽、疊圖、提示文字；&self 入口由 adapter 組。
pub(crate) struct ArrangeView<'a> {
    pub(crate) arrange: &'a Option<Arrange>,
    pub(crate) core: ArrangeCore<'a>,
    /// 標註偏好（measure 疊圖用）。
    pub(crate) annotation_prefs: &'a AnnotationPrefs,
}

/// 寫入 context：arrange 狀態三工具共用（Pattern／Resize 是 Arrange
/// 的變體），跨域效果走 ArrangeExit 出口佇列由 adapter 依序執行。
pub(crate) struct ArrangeCtx<'a> {
    pub(crate) arrange: &'a mut Option<Arrange>,
    pub(crate) core: ArrangeCore<'a>,
    pub(crate) exits: &'a mut Vec<ArrangeExit>,
    /// 標註偏好（measure 工具讀寫）。
    pub(crate) annotation_prefs: &'a mut AnnotationPrefs,
    /// 預覽網格 key 的流水號（nurbs 預覽用）。
    pub(crate) next_req_id: &'a mut u64,
}

impl ArrangeCtx<'_> {
    pub(crate) fn view(&self) -> ArrangeView<'_> {
        ArrangeView { arrange: self.arrange, core: self.core, annotation_prefs: self.annotation_prefs }
    }

    pub(crate) fn set_ok(&mut self, msg: String) {
        self.exits.push(ArrangeExit::SetOk(msg));
    }

    pub(crate) fn set_err(&mut self, msg: String) {
        self.exits.push(ArrangeExit::SetErr(msg));
    }

    pub(crate) fn exec(&mut self, cmd: Command) {
        self.exits.push(ArrangeExit::Exec(cmd));
    }
}

/// 跨域出口：adapter 依序執行，順序與解耦前相同。
/// 跨域效果出口：context 只排隊，adapter 依序落地；
/// 順序即行為（exec、狀態列、快取寫入的相對時機不可換）。
pub(crate) enum ArrangeExit {
    SetOk(String),
    SetErr(String),
    Exec(Command),
    /// exec 後狀態非錯誤才顯示訊息（智慧縮放確認）。
    ExecThenOk(Command, String),
    /// 進入工具：adapter 清跨域 session 後設 arrange（原 enter_arrange）。
    Enter(Arrange),
    /// hovered_top_id 與 hover_sub 一起清。
    ClearHover,
    HoverTop(Option<String>),
    ClearHoverSub,
    FaceSnapHover(Option<FaceSnapPoint>),
    SetSelection(Vec<String>),
    /// 顯示網格快取寫入（mesh 轉換結果、nurbs 預覽網格）。
    InsertMesh(String, DisplayMesh),
    /// 清掉 nurbs 預覽網格（保留目前工具的 preview_key）。
    NurbsGc,
    /// nurbs 新增／修改送背景驗證（adapter 持有 pending_verify 與 worker）。
    SubmitNurbs(Command),
    /// 新增帶圖元的草圖並進入編輯（剖面重建）。
    /// `constrain` 是自動約束的容差，不加約束時是 `None`。
    CreateSketch { t: geom::Transform, entities: Vec<geom::SketchEntity>, constrain: Option<f64>, now_sec: f64 },
    CreateLoftSketches { sketches: Vec<(geom::Transform, Vec<geom::SketchEntity>)>, constrain: Option<f64> },
}

fn v64(v: Vec3) -> [f64; 3] {
    v.as_dvec3().to_array()
}

/// 對齊按鈕的提示文字 key。geom 的 `AlignHandle::label()` 是中文，UI 不再直接用它。
pub(crate) fn hint_key(h: AlignHandle) -> &'static str {
    match (h.axis, h.mode) {
        (0, AlignMode::Min) => "panel.arrange.hint_x_min",
        (0, AlignMode::Center) => "panel.arrange.hint_x_center",
        (0, AlignMode::Max) => "panel.arrange.hint_x_max",
        (1, AlignMode::Min) => "panel.arrange.hint_y_min",
        (1, AlignMode::Center) => "panel.arrange.hint_y_center",
        (1, AlignMode::Max) => "panel.arrange.hint_y_max",
        (_, AlignMode::Min) => "panel.arrange.hint_z_min",
        (_, AlignMode::Center) => "panel.arrange.hint_z_center",
        (_, AlignMode::Max) => "panel.arrange.hint_z_max",
    }
}

fn button_text(h: AlignHandle) -> &'static str {
    match (h.axis, h.mode) {
        (0, AlignMode::Min) => "panel.arrange.btn_left",
        (0, AlignMode::Max) => "panel.arrange.btn_right",
        (1, AlignMode::Min) => "panel.arrange.btn_front",
        (1, AlignMode::Max) => "panel.arrange.btn_back",
        (2, AlignMode::Min) => "panel.arrange.btn_down",
        (2, AlignMode::Max) => "panel.arrange.btn_up",
        _ => "panel.arrange.btn_center",
    }
}

impl ArrangeView<'_> {
    /// 參與對齊的物體與其世界外框。除了實體，草圖與 2D 面（矩形面等）也以世界外框參與，
    /// 所以面和實體、面和面都能做邊緣或中心對齊；群組取底下實體與草圖的聯集。
    fn align_items(&self) -> Vec<(String, BBox)> {
        self.core.selection
            .iter()
            .filter_map(|id| {
                let solid = self.core.bbox_for_ids(Some(std::slice::from_ref(id)));
                let sketch = self.core.doc.sketch_world_bbox(id);
                combined_box(solid.iter().chain(sketch.iter())).map(|b| (id.clone(), b))
            })
            .collect()
    }

    fn align_hovered(&self) -> Option<AlignHandle> {
        match &self.arrange {
            Some(Arrange::Align { dot, button }) => button.or(*dot),
            _ => None,
        }
    }

    /// 懸停中的對齊方式會讓各物體移動多少（供預覽）。
    pub(crate) fn arrange_preview(&self) -> Vec<(String, DVec3)> {
        let Some(h) = self.align_hovered() else { return Vec::new() };
        let items = self.align_items();
        let boxes: Vec<BBox> = items.iter().map(|(_, b)| *b).collect();
        items
            .into_iter()
            .zip(geom::align::align_deltas(&boxes, h))
            .filter(|(_, d)| *d != [0.0; 3])
            .map(|((id, _), d)| (id, DVec3::from_array(d)))
            .collect()
    }

}

impl ArrangeCtx<'_> {
    pub(crate) fn toggle_align(&mut self) {
        if matches!(*self.arrange, Some(Arrange::Align { .. })) {
            *self.arrange = None;
            return;
        }
        if self.view().align_items().len() < 2 {
            *self.arrange = None;
            self.set_err(self.core.i18n.t("err.arrange.align_need_two").to_owned());
            return;
        }
        self.exits.push(ArrangeExit::Enter(Arrange::Align { dot: None, button: None }));
    }

    pub(crate) fn toggle_snap_face(&mut self) {
        if matches!(*self.arrange, Some(Arrange::Snap { .. })) {
            *self.arrange = None;
            return;
        }
        let mut tops: Vec<&str> = self.core.doc.flatten(false).iter().map(|f| f.top_id).collect();
        tops.dedup();
        if tops.len() < 2 {
            *self.arrange = None;
            self.set_err(self.core.i18n.t("err.arrange.snap_need_two").to_owned());
            return;
        }
        self.exits.push(ArrangeExit::Enter(Arrange::Snap { source: None, hover: None }));
    }


    /// 每幀檢查工具是否仍然成立。先清自由曲面預覽網格並同步
    /// （工具已關閉時這一幀就不再需要它們），再檢查其餘工具。
    pub(crate) fn sync_arrange(&mut self) {
        self.nurbs_gc();
        self.nurbs_sync();
        if self.arrange.is_none() {
            return;
        }
        if self.core.session_active {
            *self.arrange = None;
            return;
        }
        let enough = self.view().align_items().len() >= 2;
        // 智慧縮放只針對開始時的那個物體；模型或選取改變就放棄預覽
        if let Some(Arrange::Resize(t)) = &*self.arrange
            && (t.rev != self.core.doc_rev || self.core.selection != std::slice::from_ref(&t.id))
        {
            *self.arrange = None;
            return;
        }
        // 轉換結果只對開始時的模型與選取有效
        if let Some(Arrange::Mesh(t)) = &*self.arrange
            && (t.rev != self.core.doc_rev || self.core.selection != t.selection.as_slice())
        {
            *self.arrange = None;
            return;
        }
        // 自由曲面的預覽只對開始時的文件與選取有效
        if let Some(Arrange::Nurbs(t)) = &*self.arrange
            && (t.rev != self.core.doc_rev || self.core.selection != t.selection.as_slice())
        {
            *self.arrange = None;
            return;
        }
        // 模型改變（例如復原）後，先前點到的邊與面可能已失效
        if let Some(Arrange::Pattern(t)) = &*self.arrange
            && (t.rev != self.core.doc_rev || t.ids().iter().any(|id| self.core.doc.get(id).is_none()))
        {
            *self.arrange = None;
            return;
        }
        let rev = self.core.doc_rev;
        match &mut *self.arrange {
            Some(Arrange::Align { .. }) if !enough => *self.arrange = None,
            // 模型改變（例如復原）後，先前點到的面可能已失效
            Some(Arrange::Snap { source, .. }) if source.as_ref().is_some_and(|s| s.rev != rev) => *source = None,
            _ => {}
        }
    }

}

impl ArrangeView<'_> {
    /// 貼齊時的端點拾取（邊的端點，例如方塊的角、圓錐的尖端）；第二步同樣忽略來源物體本身。
    /// 端點在實體背面、被前面的表面擋住時不算，避免點到看不見的角。
    fn pick_snap_vertex(&self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) -> Option<viewport::subpick::VertexPick> {
        let skip = match &self.arrange {
            Some(Arrange::Snap { source: Some(s), .. }) => Some(s.top_id.as_str()),
            _ => None,
        };
        let dir = dir.normalize_or_zero();
        let mut targets = self.core.solid_pick_targets();
        // 先用全部物體找出游標射線最前面的表面，當作遮擋的依據
        let front = pick_scene_solid(orig, dir, &targets).map(|p| (p.point - orig).dot(dir));
        targets.retain(|t| Some(t.top_id) != skip);
        let v = viewport::subpick::pick_vertex(&self.core.camera, w, h, x, y, &targets, 10.0)?;
        if let Some(front) = front {
            let depth = (v.point - orig).dot(dir);
            if depth > front + (0.02 * front.abs()).max(0.5) {
                return None;
            }
        }
        Some(v)
    }

    /// 貼齊時的面拾取；第二步忽略來源物體本身，因此可以點到它後面的目標。
    fn pick_snap_face(&self, orig: Vec3, dir: Vec3) -> Option<PickHit> {
        let skip = match &self.arrange {
            Some(Arrange::Snap { source: Some(s), .. }) => Some(s.top_id.as_str()),
            _ => None,
        };
        let mut targets = self.core.solid_pick_targets();
        targets.retain(|t| Some(t.top_id) != skip);
        let mut hit = pick_scene_solid(orig, dir, &targets)?;
        // 曲面（球、圓柱側面）的面法向只是單一三角形的方向，貼齊會偏位置，改用平滑法向
        if !hit.planar
            && let Some(t) = targets.iter().find(|t| t.solid_id == hit.solid_id && t.top_id == hit.top_id)
            && let Some(n) = viewport::subpick::smooth_normal_at(t.mesh, hit.face_index, t.model, hit.point)
        {
            hit.normal = n;
        }
        Some(hit)
    }

}

impl ArrangeCtx<'_> {
    /// 全部工具的懸停分派。hover 標記走出口佇列：計算本身不讀
    /// hovered／hover_sub，延到 context 結束後套用不改變任何
    /// 可觀察順序。
    pub(crate) fn arrange_hover(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        match &*self.arrange {
            Some(Arrange::Pattern(_)) => return self.pattern_hover(orig, dir, x, y, w, h),
            Some(Arrange::Measure(_)) => return self.measure_hover(orig, dir, x, y, w, h),
            Some(Arrange::Resize(_)) => return self.resize_hover(x, y, w, h),
            Some(Arrange::Mesh(_)) => return self.exits.push(ArrangeExit::ClearHover),
            _ => {}
        }
        self.exits.push(ArrangeExit::ClearHover);
        let dot_hit = match &*self.arrange {
            Some(Arrange::Align { .. }) => {
                combined_box(self.view().align_items().iter().map(|(_, b)| b)).and_then(|total| pick_handle(self.core.camera, w, h, x, y, &total))
            }
            _ => None,
        };
        let snap_vertex = if matches!(*self.arrange, Some(Arrange::Snap { .. })) {
            self.view().pick_snap_vertex(orig, dir, x, y, w, h)
        } else {
            None
        };
        let face_hit = match &*self.arrange {
            Some(Arrange::Snap { .. }) => {
                if let Some(v) = snap_vertex {
                    // 游標靠近端點時，端點優先：標出端點，不再標面
                    self.exits.push(ArrangeExit::FaceSnapHover(Some(FaceSnapPoint { kind: FaceSnapKind::Corner, point: v.point })));
                    None
                } else {
                    let hit = self.view().pick_snap_face(orig, dir);
                    // 面貼齊也吸附面的特徵點；附近沒有特徵點時標在面中心（點擊時的預設位置）
                    let curved_source = matches!(&*self.arrange, Some(Arrange::Snap { source: Some(s), .. }) if !s.planar);
                    let snap = hit.as_ref().and_then(|p| {
                        if curved_source && p.planar {
                            // 曲面貼到平面：和 123D Design 一樣，預設圓體底部對到矩形面的中心
                            return Some(FaceSnapPoint { kind: FaceSnapKind::Center, point: p.face_center });
                        }
                        self.core.face_snap_for_hit(p, x, y, w, h).or_else(|| {
                            p.planar.then_some(FaceSnapPoint { kind: FaceSnapKind::Center, point: p.face_center })
                        })
                    });
                    self.exits.push(ArrangeExit::FaceSnapHover(snap));
                    hit.map(|p| (p.solid_id, p.face_index))
                }
            }
            _ => None,
        };
        match &mut *self.arrange {
            Some(Arrange::Align { dot, .. }) => *dot = dot_hit,
            Some(Arrange::Snap { hover, .. }) => *hover = face_hit,
            Some(Arrange::Pattern(_) | Arrange::Measure(_) | Arrange::Resize(_) | Arrange::Mesh(_) | Arrange::Nurbs(_)) | None => {}
        }
    }

    pub(crate) fn arrange_leave(&mut self) {
        match &mut *self.arrange {
            Some(Arrange::Align { dot, .. }) => *dot = None,
            Some(Arrange::Snap { hover, .. }) => *hover = None,
            Some(Arrange::Pattern(_)) => self.pattern_leave(),
            Some(Arrange::Measure(t)) => t.leave(),
            Some(Arrange::Resize(t)) => t.leave(),
            Some(Arrange::Mesh(_) | Arrange::Nurbs(_)) | None => {}
        }
    }

    /// 全部工具的點擊分派；Resize／Mesh 點其他地方不中斷（確認、取消或 Esc 才離開）。
    pub(crate) fn arrange_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        match &*self.arrange {
            Some(Arrange::Pattern(_)) => return self.pattern_click(orig, dir, x, y, w, h),
            Some(Arrange::Measure(_)) => return self.measure_click(orig, dir, x, y, w, h),
            Some(Arrange::Nurbs(_)) => return self.nurbs_click(x, y, w, h),
            Some(Arrange::Mesh(_)) => return self.section_click(orig, dir),
            Some(Arrange::Resize(_)) => return,
            _ => {}
        }
        match &*self.arrange {
            Some(Arrange::Align { .. }) => {
                let items = self.view().align_items();
                let hit = combined_box(items.iter().map(|(_, b)| b)).and_then(|total| pick_handle(self.core.camera, w, h, x, y, &total));
                match hit {
                    Some(handle) => self.align_commit(handle),
                    None => *self.arrange = None,
                }
            }
            Some(Arrange::Snap { .. }) => self.snap_click(orig, dir, x, y, w, h),
            _ => {}
        }
    }

    fn align_commit(&mut self, handle: AlignHandle) {
        if let Some(Arrange::Align { dot, button }) = &mut *self.arrange {
            (*dot, *button) = (None, None);
        }
        let items = self.view().align_items();
        self.exec(Command::Align { items, handle });
    }

    pub(crate) fn snap_click(&mut self, orig: Vec3, dir: Vec3, x: f32, y: f32, w: f32, h: f32) {
        let vtx = self.view().pick_snap_vertex(orig, dir, x, y, w, h);
        let hit = self.view().pick_snap_face(orig, dir);
        // 平面：吸到游標附近的特徵點，附近沒有就取面中心；曲面取點到的位置
        // 來源是曲面（球等）而目標是平面時，一律疊在目標面中心（圓體最低點對矩形面中心），不吸到邊或角
        let curved_source = matches!(&*self.arrange, Some(Arrange::Snap { source: Some(s), .. }) if !s.planar);
        let snapped = hit.as_ref().map(|p| {
            if curved_source && p.planar {
                return p.face_center;
            }
            match self.core.face_snap_for_hit(p, x, y, w, h) {
                Some(s) => s.point,
                None if p.planar => p.face_center,
                None => p.point,
            }
        });
        let curved_anchor = hit.as_ref().filter(|p| !p.planar).and_then(|p| {
            let targets = self.core.solid_pick_targets();
            let t = targets.iter().find(|t| t.solid_id == p.solid_id && t.top_id == p.top_id)?;
            viewport::subpick::curved_contact_anchor(t.mesh, p.face_index, t.model, p.normal)
        });
        let curved_normal = curved_anchor.map(|(_, n)| n);
        let curved_anchor = curved_anchor.map(|(a, _)| a);
        let rev = self.core.doc_rev;
        let Some(Arrange::Snap { source, .. }) = &mut *self.arrange else { return };
        let Some(src) = source else {
            if let Some(v) = vtx {
                *source = Some(SnapSource {
                    top_id: v.top_id,
                    solid_id: v.solid_id,
                    face: u32::MAX,
                    point: v64(v.point),
                    normal: [0.0, 0.0, 1.0],
                    planar: true,
                    vertex: true,
                    rev,
                });
                self.set_ok(self.core.i18n.t("msg.arrange.snap_source_picked").to_owned());
                return;
            }
            if let Some(p) = hit {
                // 曲面體：用「曲面中心沿法向推到最外緣」當貼齊點，之後中心會對到目標面的中心
                let point = curved_anchor.unwrap_or_else(|| snapped.unwrap_or(p.point));
                *source = Some(SnapSource {
                    top_id: p.top_id,
                    solid_id: p.solid_id,
                    face: p.face_index,
                    point: v64(point),
                    normal: v64(curved_normal.unwrap_or(p.normal)),
                    planar: p.planar,
                    vertex: false,
                    rev,
                });
                self.set_ok(self.core.i18n.t("msg.arrange.snap_source_picked").to_owned());
            }
            return;
        };
        // 任一邊是端點：只平移，把來源點移到目標點（目標是端點，或面上吸到的點）
        if src.vertex || vtx.is_some() {
            let (from, top_id) = (src.point, src.top_id.clone());
            let to = match (&vtx, &hit) {
                (Some(v), _) => v64(v.point),
                (None, Some(p)) => v64(snapped.unwrap_or(p.point)),
                (None, None) => {
                    self.set_err(self.core.i18n.t("err.arrange.snap_need_other").to_owned());
                    return;
                }
            };
            let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            *self.arrange = None;
            self.exec(Command::Translate { ids: vec![top_id], delta });
            return;
        }
        let Some(p) = hit else {
            self.set_err(self.core.i18n.t("err.arrange.snap_need_other").to_owned());
            return;
        };
        let cmd = Command::SnapFace {
            id: src.top_id.clone(),
            from_point: src.point,
            from_normal: src.normal,
            // 目標是曲面體時也一樣：用它的中心沿法向推到最外緣，兩邊的中心就會互相對齊
            to_point: v64(curved_anchor.unwrap_or_else(|| snapped.unwrap_or(p.point))),
            to_normal: v64(curved_normal.unwrap_or(p.normal)),
        };
        *self.arrange = None;
        self.exec(cmd);
    }

}

impl<'a> ArrangeView<'a> {
    pub(crate) fn arrange_overlays(
        &self,
        vp_h: f32,
        faces: &mut Vec<FaceHighlight>,
        fills: &mut Vec<SketchFillOverlay>,
        lines: &mut Vec<ThickLineSegment>,
        points: &mut Vec<PointMarker>,
    ) {
        match &self.arrange {
            Some(Arrange::Align { .. }) => {
                let items = self.align_items();
                let boxes: Vec<BBox> = items.iter().map(|(_, b)| *b).collect();
                let Some(total) = combined_box(&boxes) else { return };
                let hovered = self.align_hovered();
                let stem = stem_length(&self.core.camera, &total, vp_h);
                let (lo, hi) = (DVec3::from_array(total.min).as_vec3(), DVec3::from_array(total.max).as_vec3());
                let z = lo.z + 0.05;
                let mid = (lo + hi) * 0.5;
                let c = [Vec3::new(lo.x, lo.y, z), Vec3::new(hi.x, lo.y, z), Vec3::new(hi.x, hi.y, z), Vec3::new(lo.x, hi.y, z)];
                fills.push(SketchFillOverlay {
                    tris: [c[0], c[1], c[2], c[0], c[2], c[3]].map(|p| p.to_array()).to_vec(),
                    color: [0.49, 0.78, 0.95, 0.22],
                });
                let mut line = |a, b, color, width_px| lines.push(ThickLineSegment { a, b, color, width_px, depth_test: false });
                for i in 0..4 {
                    line(c[i], c[(i + 1) % 4], FRAME, 1.3);
                }
                line(Vec3::new(mid.x, lo.y, z), Vec3::new(mid.x, hi.y, z), FRAME, 1.0);
                line(Vec3::new(lo.x, mid.y, z), Vec3::new(hi.x, mid.y, z), FRAME, 1.0);
                line(Vec3::new(hi.x, hi.y, lo.z), hi, FRAME, 1.3);
                for h in AlignHandle::all() {
                    let (anchor, tip) = handle_segment(&total, h, stem);
                    line(anchor, tip, FRAME, 1.3);
                    let color = if hovered == Some(h) {
                        DOT_HOVER
                    } else if is_aligned(&boxes, h) {
                        DOT_DONE
                    } else {
                        DOT
                    };
                    points.push(PointMarker { pos: tip, color, size_px: 14.0, depth_test: false });
                }
                if let Some(h) = hovered {
                    let t = h.mode.coord(&total, h.axis) as f32;
                    let s = stem as f32;
                    let gz = lo.z + 0.06;
                    match h.axis {
                        0 => line(Vec3::new(t, lo.y - s, gz), Vec3::new(t, hi.y, gz), DOT_HOVER, 2.2),
                        1 => line(Vec3::new(lo.x - s, t, gz), Vec3::new(hi.x, t, gz), DOT_HOVER, 2.2),
                        _ => {
                            let r = [Vec3::new(lo.x, lo.y, t), Vec3::new(hi.x, lo.y, t), Vec3::new(hi.x, hi.y, t), Vec3::new(lo.x, hi.y, t)];
                            for i in 0..4 {
                                line(r[i], r[(i + 1) % 4], DOT_HOVER, 2.2);
                            }
                        }
                    }
                }
            }
            Some(Arrange::Snap { source, hover }) => {
                let mut face = |solid_id: &str, face: u32, color: [f32; 4]| {
                    if let Some(SceneNode::Solid(sol)) = self.core.doc.find(solid_id)
                        && let Some(dm) = self.core.meshes.get(&geom_key(&sol.geom))
                        && let Some(world) = self.core.doc.world_of(solid_id)
                    {
                        let tris = face_triangle_positions(dm, &[face], world.as_mat4());
                        if !tris.is_empty() {
                            faces.push(FaceHighlight { tris, color });
                        }
                    }
                };
                if let Some(s) = source {
                    if s.vertex {
                        let pos = Vec3::new(s.point[0] as f32, s.point[1] as f32, s.point[2] as f32);
                        points.push(PointMarker { pos, color: [0.23, 0.63, 1.0, 1.0], size_px: 14.0, depth_test: false });
                    } else {
                        face(&s.solid_id, s.face, [0.23, 0.63, 1.0, 0.62]);
                    }
                }
                if let Some((id, f)) = hover {
                    face(id, *f, [1.0, 0.62, 0.15, 0.45]);
                }
            }
            Some(Arrange::Pattern(_)) => self.pattern_overlays(faces, lines),
            Some(Arrange::Nurbs(t)) => self.nurbs_overlays(t, lines, points),
            // 量測預覽與永久標註一起在 annotation_overlays 畫
            Some(Arrange::Measure(_)) | None => {}
            Some(Arrange::Mesh(_)) => self.section_overlays(lines),
            Some(Arrange::Resize(_)) => self.resize_overlays(vp_h, lines, points),
        }
    }

    pub(crate) fn arrange_cursor_hint(&self) -> Option<&'a str> {
        Some(match self.arrange.as_ref()? {
            Arrange::Align { .. } => match self.align_hovered() {
                Some(h) => AlignHandle::label(h),
                None => self.core.i18n.t("panel.arrange.align_cursor"),
            },
            Arrange::Snap { source: None, .. } => self.core.i18n.t("panel.arrange.snap_cursor_source"),
            Arrange::Snap { .. } => self.core.i18n.t("panel.arrange.snap_cursor_target"),
            Arrange::Pattern(t) => self.core.i18n.t(t.hint_key()),
            Arrange::Resize(t) => self.core.i18n.t(ArrangeView::resize_cursor_hint(t)),
            Arrange::Measure(t) => t.cursor_hint(self.core.i18n),
            Arrange::Mesh(t) if t.picks_section_face() => self.core.i18n.t("panel.mesh.section_pick_cursor"),
            Arrange::Mesh(_) | Arrange::Nurbs(_) => return None,
        })
    }

    pub(crate) fn arrange_status_hint(&self) -> Option<&'a str> {
        Some(match self.arrange.as_ref()? {
            Arrange::Align { .. } => self.core.i18n.t("panel.arrange.status_align"),
            Arrange::Snap { source: None, .. } => self.core.i18n.t("panel.arrange.status_snap_source"),
            Arrange::Snap { .. } => self.core.i18n.t("panel.arrange.status_snap_target"),
            Arrange::Pattern(t) => self.core.i18n.t(t.hint_key()),
            Arrange::Resize(t) => self.core.i18n.t(if t.is_sketch() { "panel.resize.sketch_status" } else { "panel.resize.status" }),
            Arrange::Measure(t) => t.status_hint(self.core.i18n),
            Arrange::Mesh(t) => t.status_hint(self.core.i18n),
            // 自由曲面提示放在面板裡，不在狀態列重複顯示
            Arrange::Nurbs(_) => return None,
        })
    }
}

impl ArrangeCtx<'_> {
    /// 全部工具的下方面板分派。
    pub(crate) fn arrange_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        if matches!(*self.arrange, Some(Arrange::Nurbs(_))) {
            self.nurbs_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(*self.arrange, Some(Arrange::Measure(_))) {
            self.measure_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(*self.arrange, Some(Arrange::Mesh(_))) {
            self.mesh_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(*self.arrange, Some(Arrange::Pattern(_))) {
            self.pattern_panel_ui(ctx, icons, stage);
            return;
        }
        if matches!(*self.arrange, Some(Arrange::Resize(_))) {
            self.resize_panel_ui(ctx, icons, stage);
            return;
        }
        let Some(tool) = &*self.arrange else { return };
        let (icon, title) = match tool {
            Arrange::Align { .. } => ("align", "tool.align.label"),
            Arrange::Snap { .. } => ("snap", "tool.snap.label"),
            Arrange::Pattern(_) | Arrange::Measure(_) | Arrange::Resize(_) | Arrange::Mesh(_) | Arrange::Nurbs(_) => return,
        };
        let stage_hint = match tool {
            Arrange::Snap { source, .. } => Some(if source.is_some() {
                "panel.arrange.stage_second"
            } else {
                "panel.arrange.stage_first"
            }),
            Arrange::Align { .. } | Arrange::Pattern(_) | Arrange::Measure(_) | Arrange::Resize(_) | Arrange::Mesh(_) | Arrange::Nurbs(_) => None,
        };
        let boxes: Vec<BBox> = self.view().align_items().into_iter().map(|(_, b)| b).collect();
        let (mut hovered, mut clicked, mut close) = (None, None, false);
        egui::Area::new(Id::unique("arrange_panel"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(stage.center().x, stage.bottom() - 14.0))
            .constrain_to(stage)
            .show(ctx, |ui| {
                floating_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                        icons.paint(ui, r, icon, 1.0);
                        ui.label(RichText::new(self.core.i18n.t(title)).strong().color(TITLE));
                        if let Some(text) = stage_hint {
                            ui.label(self.core.i18n.t(text));
                            close = ui.button(self.core.i18n.t("panel.button.cancel")).clicked();
                            return;
                        }
                        for h in AlignHandle::all() {
                            if h.mode == AlignMode::Min {
                                ui.add_space(6.0);
                                ui.label(["X", "Y", "Z"][h.axis]);
                            }
                            let done = is_aligned(&boxes, h);
                            let r = ui.add_enabled(!done, egui::Button::new(self.core.i18n.t(button_text(h))).min_size(vec2(28.0, 24.0)));
                            let r = r.on_hover_text(self.core.i18n.t(hint_key(h))).on_disabled_hover_text(self.core.i18n.t("panel.arrange.aligned_already"));
                            if r.hovered() && !done {
                                hovered = Some(h);
                            }
                            if r.clicked() {
                                clicked = Some(h);
                            }
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(self.core.i18n.t("panel.arrange.click_dots")).size(12.0).weak());
                        close = ui.button(self.core.i18n.t("panel.arrange.done")).clicked();
                    });
                });
            });
        if let Some(Arrange::Align { button, .. }) = &mut *self.arrange
            && *button != hovered
        {
            *button = hovered;
            ctx.request_repaint();
        }
        if close {
            *self.arrange = None;
        } else if let Some(h) = clicked {
            self.align_commit(h);
        }
    }
}
