//! 自由曲面工具：放樣、旋轉曲面、掃掠（P4-08），以及控制點編輯（P4-09）。
//! 曲面計算在介面執行緒做（純 Rust、不碰 OCCT，毫秒級）；建立與修改走 `Command`，
//! 實體化前先交給 `KernelWorker` 驗證（`nurbs_submit`），與特徵工具的流程相同。

use crate::arrange_ctrl::{Arrange, ArrangeCtx, ArrangeExit, ArrangeView};
use crate::panels::{bottom_area, hint_text, panel_title};
use doc::SceneNode;
use egui::{Color32, Context, Rect, RichText};
use geom::nurbs::{NurbsCurveData, NurbsSurfaceData};
use geom::Geom;
use glam::{DMat4, DVec3};
use session::Command;
use ui_kit::icons::Icons;
use viewport_egui::{PointMarker, ThickLineSegment};

/// 錯誤文字（紅），與網格轉實體面板的紅色相同
const BAD: Color32 = Color32::from_rgb(190, 40, 40);
/// 控制點的拾取半徑（像素）
const PICK_PX: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NurbsKind {
    Loft,
    Revolve,
    Sweep,
    /// 草圖的線往草圖法向拉成面
    Pull,
    /// 修改既有自由曲面的控制點
    Edit,
}

impl NurbsKind {
    fn icon(self) -> &'static str {
        match self {
            NurbsKind::Loft => "extrude",
            NurbsKind::Revolve => "revolve",
            NurbsKind::Sweep => "pat-path",
            NurbsKind::Pull => "extrude",
            NurbsKind::Edit => "edgetweak",
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            NurbsKind::Loft => "tool.nurbs_loft.label",
            NurbsKind::Revolve => "tool.nurbs_revolve.label",
            NurbsKind::Sweep => "tool.nurbs_sweep.label",
            NurbsKind::Pull => "tool.nurbs_pull.label",
            NurbsKind::Edit => "tool.nurbs_edit.label",
        }
    }

    fn hint_key(self) -> &'static str {
        match self {
            NurbsKind::Loft => "panel.nurbs.hint_loft",
            NurbsKind::Revolve => "panel.nurbs.hint_revolve",
            NurbsKind::Sweep => "panel.nurbs.hint_sweep",
            NurbsKind::Pull => "panel.nurbs.hint_pull",
            NurbsKind::Edit => "panel.nurbs.hint_edit",
        }
    }
}

/// 拖曳控制點的狀態。位移一律從 `original` 重算、不累加，拖來拖去誤差才不會越積越大。
struct CvDrag {
    /// 按下時控制點的世界座標；拖曳平面通過這一點
    start_world: DVec3,
    /// 拖曳平面的法向：攝影機的視線方向
    plane_normal: DVec3,
    /// 按下時的曲面（位移都從這裡重算）
    original: NurbsSurfaceData,
    /// 真的移動過才會送出指令
    moved: bool,
}

pub(crate) struct NurbsTool {
    pub(crate) kind: NurbsKind,
    /// 開啟時的文件版本；之後文件改變就重新載入（編輯）或關閉（其他）
    pub(crate) rev: u64,
    /// 開啟時的選取（順序＝點選順序）；選取改變就關閉工具
    pub(crate) selection: Vec<String>,
    surface: Option<NurbsSurfaceData>,
    /// 封口的意願。放樣等工具：只有曲面能封口時面板才顯示勾選；編輯工具沿用物體原本的狀態
    capped: bool,
    angle_buf: String,
    /// 拉伸成面的距離（目前單位的文字）
    dist_buf: String,
    /// false＝草圖 Y 軸（預設），true＝草圖 X 軸
    axis_x: bool,
    error: Option<String>,
    /// 目前預覽網格在 `App::meshes` 的鍵
    pub(crate) preview_key: Option<String>,
    /// 編輯中的物體 id（只有編輯工具用）
    edit_id: Option<String>,
    /// 編輯中物體的世界矩陣
    world: DMat4,
    /// 選中的控制點 (i, j)
    selected: Option<(usize, usize)>,
    drag: Option<CvDrag>,
    /// 選中點的局部座標輸入欄
    coord_buf: [String; 3],
}

/// 路徑端點離斷面所在平面的容許距離（mm）：在這個範圍內才算「接觸到面」。
const SWEEP_TOUCH_TOL: f64 = 1.0;

/// 掃掠的斷面與路徑，回傳 (斷面的索引, 路徑的索引)。
/// 只有第一張開放、第二張封閉時，第二張才是斷面；其餘情況（包括第一張封閉）照點選順序，第一張是斷面。
/// 同樣開或同樣閉時形狀判斷不出來，只能靠順序。
fn sweep_roles(first_closed: bool, second_closed: bool) -> (usize, usize) {
    if !first_closed && second_closed { (1, 0) } else { (0, 1) }
}

/// 回傳要一起移動的控制點；`None` 代表這個點不可移動。
/// 封口曲面的端面要維持平面，所以端面的點不動；接縫的首尾是同一點，要一起動。
fn movable_group(s: &NurbsSurfaceData, capped: bool, i: usize, j: usize) -> Option<Vec<(usize, usize)>> {
    let (nu, nv) = (s.count_u as usize, s.count_v as usize);
    if capped && (j == 0 || j + 1 == nv) {
        return None;
    }
    if s.is_closed_u() && (i == 0 || i + 1 == nu) {
        return Some(vec![(0, j), (nu - 1, j)]);
    }
    Some(vec![(i, j)])
}

/// 控制點的局部座標文字；用 `{}`（最短可還原的寫法），不會因為四捨五入產生假的位移。
fn coord_strings(s: &NurbsSurfaceData, i: usize, j: usize, unit: geom::LengthUnit) -> [String; 3] {
    let p = s.point(i, j);
    std::array::from_fn(|k| unit.format_mm(p[k]))
}

// Nurbs 工具狀態在 Arrange::Nurbs 變體內；預覽網格快取與
// 背景驗證提交走出口，context 不持有 worker。
impl ArrangeCtx<'_> {
    /// 開啟或關閉自由曲面工具。選取不符合規定時只顯示錯誤，不進入工具。
    pub(crate) fn toggle_nurbs(&mut self, kind: NurbsKind) -> bool {
        if matches!(&*self.arrange, Some(Arrange::Nurbs(t)) if t.kind == kind) {
            *self.arrange = None;
            return false;
        }
        if kind == NurbsKind::Edit {
            self.toggle_nurbs_edit();
            return false;
        }
        *self.arrange = None;
        let ids = self.core.selection.to_vec();
        if !ids.iter().all(|id| matches!(self.core.doc.find(id), Some(SceneNode::Sketch(_)))) {
            self.set_err(self.core.i18n.t("err.nurbs.not_sketch").to_owned());
            return false;
        }
        let (enough, need) = match kind {
            NurbsKind::Loft => (ids.len() >= 2, "err.nurbs.need_two_sketches"),
            NurbsKind::Revolve => (ids.len() == 1, "err.nurbs.need_one_sketch"),
            NurbsKind::Sweep => (ids.len() == 2, "err.nurbs.need_profile_path"),
            NurbsKind::Pull => (ids.len() == 1, "err.nurbs.need_one_line"),
            NurbsKind::Edit => (false, "err.nurbs.need_surface"),
        };
        if !enough {
            self.set_err(self.core.i18n.t(need).to_owned());
            return false;
        }
        // 有轉角的路徑與拉伸成面不走單一曲線；有問題時進工具後顯示在面板上
        let single = match kind {
            NurbsKind::Sweep => matches!(self.sweep_around(&ids), Ok(None)),
            kind => kind != NurbsKind::Pull,
        };
        let checked = if single { self.nurbs_sections(kind, &ids).map(|_| ()) } else { Ok(()) };
        if let Err(e) = checked {
            self.set_err(e);
            return false;
        }
        let tool = NurbsTool {
            kind,
            rev: self.core.doc_rev,
            selection: ids,
            surface: None,
            capped: true,
            angle_buf: "180".to_owned(),
            dist_buf: self.core.unit.format_mm(100.0),
            axis_x: false,
            error: None,
            preview_key: None,
            edit_id: None,
            world: DMat4::IDENTITY,
            selected: None,
            drag: None,
            coord_buf: Default::default(),
        };
        self.exits.push(ArrangeExit::Enter(Arrange::Nurbs(Box::new(tool))));
        true
    }

    /// 修改控制點：選取必須是剛好一個頂層的自由曲面（群組內的物件暫不支援）。
    fn toggle_nurbs_edit(&mut self) {
        *self.arrange = None;
        let ids = self.core.selection.to_vec();
        let target = match ids.as_slice() {
            [id] if self.core.doc.nodes.iter().any(|n| n.id() == id.as_str()) => match self.core.doc.find(id) {
                Some(SceneNode::Solid(s)) => match &s.geom {
                    Geom::Nurbs { surface, capped, .. } => Some((id.clone(), surface.clone(), *capped)),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some((id, surface, capped)) = target else {
            self.set_err(self.core.i18n.t("err.nurbs.need_surface").to_owned());
            return;
        };
        let world = self.core.doc.world_of(&id).unwrap_or(DMat4::IDENTITY);
        let tool = NurbsTool {
            kind: NurbsKind::Edit,
            rev: self.core.doc_rev,
            selection: ids,
            surface: Some(surface),
            capped,
            angle_buf: "180".to_owned(),
            dist_buf: String::new(),
            axis_x: false,
            error: None,
            preview_key: None,
            edit_id: Some(id),
            world,
            selected: None,
            drag: None,
            coord_buf: Default::default(),
        };
        self.exits.push(ArrangeExit::Enter(Arrange::Nurbs(Box::new(tool))));
    }

    /// 把選取的草圖換成世界座標下的曲線，順序與點選順序相同。
    fn nurbs_sections(&self, kind: NurbsKind, ids: &[String]) -> Result<Vec<NurbsCurveData>, String> {
        ids.iter()
            .map(|id| {
                let Some(SceneNode::Sketch(sk)) = self.core.doc.find(id) else {
                    return Err(self.core.i18n.t("err.nurbs.not_sketch").to_owned());
                };
                let curve = if matches!(kind, NurbsKind::Sweep | NurbsKind::Loft) {
                    // 掃掠與放樣的草圖可以是多個圖元首尾相接的封閉輪廓（例如矩形的四條線）；旋轉仍只接受一個圖元
                    NurbsCurveData::from_profile_entities(&sk.entities)?
                } else {
                    let [entity] = sk.entities.as_slice() else {
                        return Err(self.core.i18n.t("err.nurbs.one_entity").to_owned());
                    };
                    NurbsCurveData::from_entity(entity)?
                };
                let world = self.core.doc.world_of(id).unwrap_or(DMat4::IDENTITY);
                Ok(curve.transformed(&world.to_cols_array()))
            })
            .collect()
    }

    /// 草圖的圖元與世界位置。
    fn nurbs_placed(&self, id: &str) -> Result<(&[geom::SketchEntity], DMat4), String> {
        match self.core.doc.find(id) {
            Some(SceneNode::Sketch(sk)) => Ok((&sk.entities, self.core.doc.world_of(id).unwrap_or(DMat4::IDENTITY))),
            _ => Err(self.core.i18n.t("err.nurbs.not_sketch").to_owned()),
        }
    }

    /// 路徑有轉角或繞一圈時的掃掠；路徑只有一條線是 `None`。
    fn sweep_around(&self, ids: &[String]) -> Result<Option<NurbsSurfaceData>, String> {
        let ((a, wa), (b, wb)) = (self.nurbs_placed(&ids[0])?, self.nurbs_placed(&ids[1])?);
        geom::nurbs::sweep_around((a, &wa), (b, &wb), SWEEP_TOUCH_TOL)
    }

    /// 草圖的線往草圖法向拉出去的面。
    fn nurbs_pull(&self, id: &str, dist: &str) -> Result<NurbsSurfaceData, String> {
        let dist = geom::units::parse_length(dist, self.core.unit).ok_or_else(|| self.core.i18n.t("err.nurbs.bad_dist").to_owned())?;
        let (entities, world) = self.nurbs_placed(id)?;
        let by = (world.transform_vector3(DVec3::Z).normalize_or_zero() * dist).to_array();
        geom::nurbs::pulled(&geom::nurbs::joined(entities)?.transformed(&world.to_cols_array()), by)
    }

    /// 依工具種類算出曲面（不含封口判斷與網格化）。
    fn nurbs_build(&self, t: &NurbsTool) -> Result<NurbsSurfaceData, String> {
        let (kind, ids, angle, axis_x) = (t.kind, t.selection.as_slice(), t.angle_buf.as_str(), t.axis_x);
        if kind == NurbsKind::Pull {
            return self.nurbs_pull(&ids[0], &t.dist_buf);
        }
        if kind == NurbsKind::Sweep && let Some(surface) = self.sweep_around(ids)? {
            return Ok(surface);
        }
        let sections = self.nurbs_sections(kind, ids)?;
        match kind {
            NurbsKind::Loft => nurbs::loft(&sections),
            NurbsKind::Revolve => {
                let deg = angle
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|d| *d > 0.0 && *d <= 360.0)
                    .ok_or_else(|| self.core.i18n.t("err.nurbs.angle").to_owned())?;
                // 中心與軸都取草圖的世界座標，和曲線的座標系一致
                let world = self.core.doc.world_of(&ids[0]).unwrap_or(DMat4::IDENTITY);
                let center = world.transform_point3(DVec3::ZERO).to_array();
                let axis = world.transform_vector3(if axis_x { DVec3::X } else { DVec3::Y }).normalize_or_zero().to_array();
                nurbs::revolve(&sections[0], center, axis, deg)
            }
            NurbsKind::Sweep => {
                let (p, q) = sweep_roles(sections[0].is_closed(), sections[1].is_closed());
                // 斷面所在的面（草圖的世界座標平面）：路徑只要有一端落在這個面上就算接觸，斷面會移到那一端
                let world = self.core.doc.world_of(&ids[p]).unwrap_or(DMat4::IDENTITY);
                let origin = world.transform_point3(DVec3::ZERO).to_array();
                let normal = world.transform_vector3(DVec3::Z).to_array();
                let (profile, path) = geom::nurbs::attach_sweep(&sections[p], &sections[q], origin, normal, SWEEP_TOUCH_TOL)
                    .map_err(|_| self.core.i18n.t("err.nurbs.path_not_touching").to_owned())?;
                nurbs::sweep(&profile, &path)
            }
            // 編輯工具不經過草圖建曲面，拉伸成面前面已處理（不會走到這裡）
            NurbsKind::Edit | NurbsKind::Pull => Err(self.core.i18n.t("err.nurbs.need_surface").to_owned()),
        }
    }

    /// 重算曲面與預覽網格。失敗時預覽清掉，原因顯示在面板上。
    pub(crate) fn nurbs_rebuild(&mut self) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let built = self.nurbs_build(t);
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        t.preview_key = None;
        match built.and_then(|s| nurbs::tessellate(&s, nurbs::PREVIEW_TOLERANCE).map(|m| (s, m))) {
            Ok((surface, mesh)) => {
                let key = format!("__nurbs_{}", *self.next_req_id);
                *self.next_req_id += 1;
                self.exits.push(ArrangeExit::InsertMesh(key.clone(), mesh));
                t.surface = Some(surface);
                t.preview_key = Some(key);
                t.error = None;
            }
            Err(e) => {
                t.surface = None;
                t.error = Some(e);
            }
        }
        self.nurbs_gc();
    }

    /// 建立（放樣等）或套用編輯（控制點）。編輯時 Enter 的意思是套用輸入的座標。
    pub(crate) fn nurbs_commit(&mut self) {
        if self.view().nurbs_edit_active() {
            self.nurbs_edit_apply_coords();
            return;
        }
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let Some(surface) = t.surface.clone() else { return };
        let capped = t.capped && surface.can_cap();
        self.nurbs_submit(Command::AddNurbs { surface, capped });
    }

    /// 送出新增或修改：驗證與背景提交走出口佇列（adapter 持有
    /// pending_verify 與 worker），順序與解耦前一致。
    fn nurbs_submit(&mut self, cmd: Command) {
        self.exits.push(ArrangeExit::SubmitNurbs(cmd));
    }

    /// 清掉自由曲面的預覽網格：快取在 adapter，走出口佇列；
    /// 保留哪個 key 由 adapter 依排空當下的 arrange 判斷。
    pub(crate) fn nurbs_gc(&mut self) {
        self.exits.push(ArrangeExit::NurbsGc);
    }

    /// 每幀同步：文件版本或選取改變時，編輯工具若仍選著同一個自由曲面就重新載入，其他工具則關閉。
    pub(crate) fn nurbs_sync(&mut self) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        if t.rev == self.core.doc_rev && *self.core.selection == t.selection {
            return;
        }
        let keep = t.kind == NurbsKind::Edit
            && *self.core.selection == t.selection
            && t.edit_id.as_deref().is_some_and(|id| self.is_nurbs_solid(id));
        if keep {
            self.nurbs_edit_reload();
        } else {
            *self.arrange = None;
        }
    }

    fn is_nurbs_solid(&self, id: &str) -> bool {
        matches!(self.core.doc.find(id), Some(SceneNode::Solid(s)) if matches!(s.geom, Geom::Nurbs { .. }))
    }

    /// 從文件重新載入正在編輯的曲面：文件改變、驗證失敗、或復原之後呼叫。
    pub(crate) fn nurbs_edit_reload(&mut self) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let Some(id) = t.edit_id.clone() else { return };
        let loaded = match self.core.doc.find(&id) {
            Some(SceneNode::Solid(s)) => match &s.geom {
                Geom::Nurbs { surface, capped, .. } => Some((surface.clone(), *capped)),
                _ => None,
            },
            _ => None,
        };
        let world = self.core.doc.world_of(&id).unwrap_or(DMat4::IDENTITY);
        let rev = self.core.doc_rev;
        let Some((surface, capped)) = loaded else {
            *self.arrange = None;
            return;
        };
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        // 控制點的數量不會因為編輯而改變；選中的點若已不存在就取消選取
        let in_range = t.selected.is_some_and(|(i, j)| i < surface.count_u as usize && j < surface.count_v as usize);
        if !in_range {
            t.selected = None;
        }
        t.surface = Some(surface);
        t.capped = capped;
        t.world = world;
        t.rev = rev;
        t.preview_key = None;
        t.drag = None;
        t.error = None;
        self.nurbs_gc();
    }



    /// 螢幕上距游標最近、且在 `PICK_PX` 內的控制點。`movable_only` 時略過不可移動的點。
    fn nurbs_pick(&self, t: &NurbsTool, s: &NurbsSurfaceData, x: f32, y: f32, w: f32, h: f32, movable_only: bool) -> Option<(usize, usize)> {
        let (nu, nv) = (s.count_u as usize, s.count_v as usize);
        let mut best: Option<(f32, (usize, usize))> = None;
        for i in 0..nu {
            // 接縫的最後一排和第一排是同一點，只看一次
            if s.is_closed_u() && i + 1 == nu {
                continue;
            }
            for j in 0..nv {
                if movable_only && movable_group(s, t.capped, i, j).is_none() {
                    continue;
                }
                let p = t.world.transform_point3(DVec3::from_array(s.point(i, j))).as_vec3();
                let Some(sp) = self.core.camera.world_to_screen(p, w, h) else { continue };
                let d = ((sp[0] - x).powi(2) + (sp[1] - y).powi(2)).sqrt();
                if d <= PICK_PX && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, (i, j)));
                }
            }
        }
        best.map(|(_, ij)| ij)
    }

    /// 按下：按到可移動的控制點就開始拖曳。拖曳平面取攝影機的視線方向，點不會被拖到前後去。
    pub(crate) fn nurbs_drag_start(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.core.pending_verify {
            return;
        }
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let Some(surface) = t.surface.clone() else { return };
        let Some((i, j)) = self.nurbs_pick(t, &surface, x, y, w, h, true) else { return };
        let start_world = t.world.transform_point3(DVec3::from_array(surface.point(i, j)));
        let plane_normal = (self.core.camera.target - self.core.camera.pos).as_dvec3().normalize_or_zero();
        let unit = self.core.unit;
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        t.selected = Some((i, j));
        t.coord_buf = coord_strings(&surface, i, j, unit);
        t.error = None;
        t.drag = Some(CvDrag { start_world, plane_normal, original: surface, moved: false });
    }

    /// 拖曳中：游標射線與拖曳平面的交點就是新位置；吸附開啟時，位移取格點。
    pub(crate) fn nurbs_drag_move(&mut self, x: f32, y: f32, w: f32, h: f32, alt: bool) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let (Some((i, j)), Some(drag)) = (t.selected, &t.drag) else { return };
        let (start, n, world) = (drag.start_world, drag.plane_normal, t.world);
        let (o, d) = self.core.camera.ray_from_screen(x, y, w, h);
        let (o, d) = (o.as_dvec3(), d.as_dvec3());
        let denom = d.dot(n);
        if denom.abs() < 1e-6 {
            return;
        }
        let along = (start - o).dot(n) / denom;
        let mut delta = o + d * along - start;
        let step = if self.core.snap_enabled && !alt { self.core.snap_step } else { 0.0 };
        if step > 0.0 {
            let snap = |v: f64| (v / step).round() * step;
            delta = DVec3::new(snap(delta.x), snap(delta.y), snap(delta.z));
        }
        let local = world.inverse().transform_vector3(delta).to_array();
        self.nurbs_move_point(i, j, local);
    }

    /// 放開：有實際位移才送出 `SetNurbs`（一個復原步驟）；沒有位移就只結束拖曳。
    pub(crate) fn nurbs_drag_end(&mut self) {
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        let Some(drag) = t.drag.take() else { return };
        if drag.moved {
            self.nurbs_edit_commit();
        }
    }

    /// 套用控制點位移（拖曳與座標輸入共用）。位移一律從拖曳開始時的曲面、或目前的曲面重算。
    pub(crate) fn nurbs_move_point(&mut self, i: usize, j: usize, local_delta: [f64; 3]) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let base = match (&t.drag, &t.surface) {
            (Some(d), _) => d.original.clone(),
            (None, Some(s)) => s.clone(),
            (None, None) => return,
        };
        let Some(group) = movable_group(&base, t.capped, i, j) else { return };
        let mut next = base;
        for (ii, jj) in group {
            let p = next.point(ii, jj);
            next.set_point(ii, jj, [p[0] + local_delta[0], p[1] + local_delta[1], p[2] + local_delta[2]]);
        }
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        if let Some(d) = &mut t.drag {
            d.moved |= local_delta != [0.0; 3];
        }
        self.nurbs_show(next);
    }

    /// 把新曲面設為目前編輯的曲面，並以預覽網格顯示。
    fn nurbs_show(&mut self, surface: NurbsSurfaceData) {
        let mesh = nurbs::tessellate(&surface, nurbs::PREVIEW_TOLERANCE);
        let key = format!("__nurbs_{}", *self.next_req_id);
        *self.next_req_id += 1;
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        t.preview_key = None;
        match mesh {
            Ok(m) => {
                self.exits.push(ArrangeExit::InsertMesh(key.clone(), m));
                t.preview_key = Some(key);
                t.error = None;
            }
            Err(e) => t.error = Some(e),
        }
        t.surface = Some(surface);
        self.nurbs_gc();
    }

    /// 把編輯中的曲面送出成 `SetNurbs`。
    pub(crate) fn nurbs_edit_commit(&mut self) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let (Some(id), Some(surface)) = (t.edit_id.clone(), t.surface.clone()) else { return };
        self.nurbs_submit(Command::SetNurbs { id, surface });
    }

    /// 點擊控制點：選取它並把座標填進輸入欄。封口端面的點不能動，只顯示原因。
    pub(crate) fn nurbs_click(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        if t.kind != NurbsKind::Edit {
            return;
        }
        let Some(surface) = t.surface.clone() else { return };
        let Some((i, j)) = self.nurbs_pick(t, &surface, x, y, w, h, false) else { return };
        let movable = movable_group(&surface, t.capped, i, j).is_some();
        let coords = coord_strings(&surface, i, j, self.core.unit);
        let locked = self.core.i18n.t("err.nurbs.locked_point").to_owned();
        let Some(Arrange::Nurbs(t)) = &mut *self.arrange else { return };
        if movable {
            t.selected = Some((i, j));
            t.coord_buf = coords;
            t.error = None;
        } else {
            t.error = Some(locked);
        }
    }

    /// 座標輸入：把選中的點移到輸入的局部座標，然後送出。沒有改變就什麼都不做。
    pub(crate) fn nurbs_edit_apply_coords(&mut self) {
        let Some(Arrange::Nurbs(t)) = &*self.arrange else { return };
        let (Some((i, j)), Some(surface)) = (t.selected, &t.surface) else { return };
        let cur = surface.point(i, j);
        let unit = self.core.unit;
        let parsed: Result<Vec<f64>, ()> = t.coord_buf.iter().map(|s| geom::units::parse_length(s, unit).ok_or(())).collect();
        let values = match parsed {
            Ok(v) => v,
            Err(()) => {
                let msg = self.core.i18n.t("err.nurbs.bad_coord").to_owned();
                if let Some(Arrange::Nurbs(t)) = &mut *self.arrange {
                    t.error = Some(msg);
                }
                return;
            }
        };
        let delta = [values[0] - cur[0], values[1] - cur[1], values[2] - cur[2]];
        if delta == [0.0; 3] {
            return;
        }
        self.nurbs_move_point(i, j, delta);
        self.nurbs_edit_commit();
    }


    /// 自由曲面工具的下方面板：種類專用的設定、封口勾選、錯誤、建立（或完成）與取消。
    pub(crate) fn nurbs_panel_ui(&mut self, ctx: &Context, icons: &Icons, stage: Rect) {
        let Some(Arrange::Nurbs(mut t)) = self.arrange.take() else { return };
        let i18n = self.core.i18n;
        let (mut create, mut cancel, mut changed, mut done, mut apply) = (false, false, false, false, false);
        let can_cap = t.surface.as_ref().is_some_and(|s| s.can_cap());
        let editing = t.kind == NurbsKind::Edit;
        let unit_code = self.core.unit.code();
        bottom_area(ctx, "nurbs_panel", stage, |ui| {
            panel_title(ui, icons, t.kind.icon(), i18n.t(t.kind.title_key()));
            hint_text(ui, i18n.t(t.kind.hint_key()));
            match t.kind {
                NurbsKind::Loft => {
                    ui.label(i18n.t_args("panel.nurbs.sections", &[("count", &t.selection.len().to_string())]));
                }
                NurbsKind::Revolve => {
                    ui.label(i18n.t("panel.nurbs.angle"));
                    let r = ui.add(egui::TextEdit::singleline(&mut t.angle_buf).desired_width(56.0));
                    ui_kit::disable_ime_while_focused(ui, &r);
                    if r.changed() {
                        t.angle_buf = ui_kit::normalize_ime_digits(&t.angle_buf);
                        changed = true;
                    }
                    ui.label(i18n.t("panel.nurbs.axis"));
                    changed |= ui.selectable_value(&mut t.axis_x, false, "Y").changed();
                    changed |= ui.selectable_value(&mut t.axis_x, true, "X").changed();
                }
                NurbsKind::Sweep => {}
                NurbsKind::Pull => {
                    ui.label(i18n.t("panel.nurbs.dist"));
                    let r = ui.add(egui::TextEdit::singleline(&mut t.dist_buf).desired_width(72.0));
                    ui_kit::disable_ime_while_focused(ui, &r);
                    if r.changed() {
                        t.dist_buf = ui_kit::normalize_length_input(&t.dist_buf);
                        changed = true;
                    }
                    ui.label(unit_code);
                }
                NurbsKind::Edit => {
                    if let Some((i, j)) = t.selected {
                        ui.label(i18n.t_args("panel.nurbs.point", &[("i", &i.to_string()), ("j", &j.to_string())]));
                        for k in 0..3 {
                            ui.label(["X", "Y", "Z"][k]);
                            let r = ui.add(egui::TextEdit::singleline(&mut t.coord_buf[k]).desired_width(72.0));
                            ui_kit::disable_ime_while_focused(ui, &r);
                            if r.changed() {
                                t.coord_buf[k] = ui_kit::normalize_length_input(&t.coord_buf[k]);
                            }
                            if r.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                                apply = true;
                            }
                        }
                        ui.label(unit_code);
                    }
                }
            }
            if can_cap && !editing {
                ui.checkbox(&mut t.capped, i18n.t("panel.nurbs.capped"));
            }
            if let Some(e) = &t.error {
                // 錯誤原文存在 `t.error`，顯示時才換成目前語系，切換語系後畫面會跟著換
                ui.colored_label(BAD, crate::core_msg::localize_all(i18n, e));
            }
            if editing {
                done = ui.button(i18n.t("panel.nurbs.done")).clicked();
            } else {
                let primary = egui::Button::new(RichText::new(i18n.t("panel.nurbs.create")).color(Color32::WHITE)).fill(Color32::from_rgb(47, 116, 208));
                create = ui.add_enabled(t.surface.is_some(), primary).clicked();
                cancel = ui.button(i18n.t("panel.nurbs.cancel")).clicked();
            }
        });
        // 取消或完成時工具已取出、不放回，等於關閉
        if cancel || done {
            return;
        }
        *self.arrange = Some(Arrange::Nurbs(t));
        if changed {
            self.nurbs_rebuild();
        }
        if create {
            self.nurbs_commit();
        }
        if apply {
            self.nurbs_edit_apply_coords();
        }
    }
}

// 控制網疊圖與預覽 key 是唯讀路徑，不進寫入 context。
impl ArrangeView<'_> {
    /// 編輯中的控制網與控制點，畫在 3D 視圖中。接縫的重複點只畫一次。
    pub(crate) fn nurbs_overlays(&self, t: &NurbsTool, lines: &mut Vec<ThickLineSegment>, points: &mut Vec<PointMarker>) {
        let Some(s) = t.surface.as_ref() else { return };
        if t.kind != NurbsKind::Edit {
            return;
        }
        let (nu, nv) = (s.count_u as usize, s.count_v as usize);
        let pos = |i: usize, j: usize| t.world.transform_point3(DVec3::from_array(s.point(i, j))).as_vec3();
        const NET: [f32; 4] = [0.35, 0.45, 0.6, 0.8];
        for i in 0..nu {
            for j in 0..nv {
                if i + 1 < nu {
                    lines.push(ThickLineSegment { a: pos(i, j), b: pos(i + 1, j), color: NET, width_px: 1.0, depth_test: false });
                }
                if j + 1 < nv {
                    lines.push(ThickLineSegment { a: pos(i, j), b: pos(i, j + 1), color: NET, width_px: 1.0, depth_test: false });
                }
            }
        }
        for i in 0..nu {
            if s.is_closed_u() && i + 1 == nu {
                continue;
            }
            for j in 0..nv {
                let (color, size_px) = match (t.selected == Some((i, j)), movable_group(s, t.capped, i, j).is_some()) {
                    (true, _) => ([1.0, 0.82, 0.12, 1.0], 11.0),
                    (false, true) => ([1.0, 0.55, 0.08, 1.0], 8.0),
                    (false, false) => ([0.55, 0.6, 0.66, 1.0], 6.0),
                };
                points.push(PointMarker { pos: pos(i, j), color, size_px, depth_test: false });
            }
        }
    }

    /// 編輯中的物體改用預覽網格顯示（拖曳時）。
    pub(crate) fn nurbs_edit_preview_key(&self, node_id: &str) -> Option<String> {
        match &self.arrange {
            Some(Arrange::Nurbs(t)) if t.kind == NurbsKind::Edit && t.edit_id.as_deref() == Some(node_id) => t.preview_key.clone(),
            _ => None,
        }
    }

    pub(crate) fn nurbs_edit_active(&self) -> bool {
        matches!(&self.arrange, Some(Arrange::Nurbs(t)) if t.kind == NurbsKind::Edit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::SketchEntity;

    /// 在 z 高度放一個半徑 10 的圓，轉成曲線。
    fn circle_at(z: f64) -> NurbsCurveData {
        let c = NurbsCurveData::from_entity(&SketchEntity::Circle { id: "c".into(), c: [0.0, 0.0], r: 10.0 }).expect("圓應可轉成曲線");
        let mut m = [0.0; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[14] = z;
        c.transformed(&m)
    }

    /// 由 `rows` 個圓放樣出的圓柱（u 沿斷面、v 沿高度）。
    fn cylinder(rows: usize) -> NurbsSurfaceData {
        let sections: Vec<NurbsCurveData> = (0..rows).map(|k| circle_at(k as f64 * 10.0)).collect();
        nurbs::loft(&sections).expect("放樣應成功")
    }

    /// 放樣的斷面可以是多圖元的封閉輪廓（矩形），也可以和圓混合放樣；不能只限一個圖元。
    #[test]
    fn loft_accepts_a_closed_rectangle_with_a_circle() {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| SketchEntity::Line { id: id.into(), a, b };
        let ents = vec![
            line("1", [-5.0, -5.0], [5.0, -5.0]),
            line("2", [5.0, -5.0], [5.0, 5.0]),
            line("3", [5.0, 5.0], [-5.0, 5.0]),
            line("4", [-5.0, 5.0], [-5.0, -5.0]),
        ];
        let rect = NurbsCurveData::from_profile_entities(&ents).expect("封閉矩形應可當斷面");
        assert!(rect.is_closed(), "矩形輪廓要封閉");
        let s = nurbs::loft(&[rect, circle_at(10.0)]).expect("矩形與圓應可放樣");
        assert_eq!(s.count_v, 2, "兩張斷面對應兩列控制點");
    }

    #[test]
    fn capped_end_rows_are_locked() {
        let s = cylinder(2);
        assert_eq!(s.count_v, 2);
        assert!(movable_group(&s, true, 2, 0).is_none(), "封口時底端面不可動");
        assert!(movable_group(&s, true, 2, 1).is_none(), "封口時頂端面不可動");
    }

    #[test]
    fn seam_points_move_together() {
        let s = cylinder(2);
        assert!(s.is_closed_u(), "圓柱的斷面是封閉的");
        let last = s.count_u as usize - 1;
        assert_eq!(movable_group(&s, false, 0, 1), Some(vec![(0, 1), (last, 1)]), "接縫的首尾要一起動");
    }

    #[test]
    fn middle_point_moves_alone() {
        let s = cylinder(3);
        assert_eq!(movable_group(&s, true, 3, 1), Some(vec![(3, 1)]), "封口時中間列的點可以單獨動");
        assert_eq!(movable_group(&s, false, 3, 0), Some(vec![(3, 0)]), "不封口時端列的點也可以單獨動");
    }

    #[test]
    fn sweep_roles_takes_the_closed_sketch_as_profile() {
        // 路徑先選（開放）、斷面後選（封閉）：第二張是斷面，不論點選順序
        assert_eq!(sweep_roles(false, true), (1, 0), "路徑先選時，封閉的第二張是斷面");
        // 斷面先選（封閉）、路徑後選（開放）：照原順序
        assert_eq!(sweep_roles(true, false), (0, 1), "斷面先選時照原順序");
        // 同樣開或同樣閉：形狀判斷不出來，照點選順序，第一張是斷面
        assert_eq!(sweep_roles(false, false), (0, 1), "兩張都開放時照點選順序");
        assert_eq!(sweep_roles(true, true), (0, 1), "兩張都封閉時照點選順序");
    }
}
