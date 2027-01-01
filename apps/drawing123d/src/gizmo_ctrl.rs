//! 3D Gizmo 拖拉狀態、幾何吸附整合、即時矩陣預覽與浮動精準數值輸入邏輯。
use doc::{t_to_mat, SceneNode};
use geom::{BBox, DisplayMesh, LengthUnit, Transform};
use glam::{DMat4, DQuat, DVec3, Vec3};
use i18n::I18n;
use session::Command;
use std::collections::{HashMap, HashSet};
use ui_kit::{num_field_length, num_field_unit, LIGHT_CAD};
use viewport::gizmo::{
    gizmo_angle_deg, gizmo_line_param, gizmo_plane_point, gizmo_tip_local, wrap_angle_delta_deg,
    GizmoHandle, GizmoMode, AXIS_DIRS,
};
use viewport::facesnap::FaceSnapPoint;
use viewport::snap::{find_geom_snap, snap_value, SnapConfig, SnapHit};
use viewport::Camera;
use viewport_egui::{DimOverlay, DragMods};

#[derive(Clone, Debug)]
pub struct GizmoDragState {
    pub handle: GizmoHandle,
    pub pivot: DVec3,
    pub start_param: f64,
    pub start_pt: DVec3,
    pub start_x: f32,
    pub start_y: f32,
    pub moved: bool,
    pub ids: Vec<String>,
    pub base_transforms: HashMap<String, Transform>,
    pub delta_vec: [f64; 3],
    pub angle_deg: f64,
    pub scale_factor: [f64; 3],
    pub ref_scale_len: f64,
    pub snap_hit: Option<SnapHit>,
    /// 被拖動物體自己的特徵點（實體端點、草圖線端點與中點等），世界座標，拖拉開始時的位置。
    pub snap_src: Vec<Vec3>,
    /// 其他物體的特徵點（其他實體端點、草圖線的交叉點、端點、中點、圓心）。
    pub snap_dst: Vec<FaceSnapPoint>,
    /// 目前吸到的目標點，給畫面標記與文字用。
    pub feature_snap: Option<FaceSnapPoint>,
}

/// 按住 Shift 旋轉時的刻度。
pub(crate) const SHIFT_TURN_DEG: f64 = 90.0;

/// 位移最長的那個方向。
pub(crate) fn main_axis(v: DVec3) -> usize {
    (1..3).fold(0, |best, i| if v[i].abs() > v[best].abs() { i } else { best })
}

/// 只留 `axis` 方向的位移，走直線用。
pub(crate) fn only_axis(v: DVec3, axis: usize) -> DVec3 {
    let mut out = DVec3::ZERO;
    out[axis] = v[axis];
    out
}

/// 特徵點吸附的容許距離（畫面像素）。
const FEATURE_SNAP_PX: f32 = 14.0;

/// 沿軸移動或在平面內移動時，找出「被拖物體的特徵點」能吸到「其他物體的特徵點」的位移。
///
/// `raw` 是游標算出的位移（尚未吸附）。條件有二：移動後的來源點在畫面上要靠近目標點，
/// 而且把位移限制在軸（或平面）上之後，來源點仍然靠近目標點，這樣不會吸到軸線以外很遠的點。
/// 回傳 `(新位移, 目標點)`。
fn feature_snap_delta(
    camera: &Camera,
    w: f32,
    h: f32,
    src: &[Vec3],
    dst: &[FaceSnapPoint],
    raw: DVec3,
    axis: usize,
    plane: bool,
) -> Option<(DVec3, FaceSnapPoint)> {
    if src.is_empty() || dst.is_empty() {
        return None;
    }
    let dst_screen: Vec<Option<[f32; 2]>> = dst.iter().map(|q| camera.world_to_screen(q.point, w, h)).collect();
    let ax = AXIS_DIRS[axis].as_dvec3();
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut best: Option<(f32, DVec3, FaceSnapPoint)> = None;
    for s in src {
        let s64 = s.as_dvec3();
        let Some(raw_s) = camera.world_to_screen((s64 + raw).as_vec3(), w, h) else { continue };
        for (q, qs) in dst.iter().zip(&dst_screen) {
            let Some(qs) = qs else { continue };
            let d_raw = near(raw_s, *qs);
            if d_raw > FEATURE_SNAP_PX || best.as_ref().is_some_and(|b| d_raw >= b.0) {
                continue;
            }
            let rel = q.point.as_dvec3() - s64;
            let delta = if plane { rel - ax * rel.dot(ax) } else { ax * rel.dot(ax) };
            let Some(snapped_s) = camera.world_to_screen((s64 + delta).as_vec3(), w, h) else { continue };
            if near(snapped_s, *qs) > FEATURE_SNAP_PX {
                continue;
            }
            best = Some((d_raw, delta, *q));
        }
    }
    best.map(|(_, d, q)| (d, q))
}

#[derive(Clone, Debug)]
pub struct GizmoNumericPrompt {
    pub handle: GizmoHandle,
    pub pivot: DVec3,
    pub ids: Vec<String>,
    pub buf: String,
    pub focus_requested: bool,
    /// 取得焦點時全選（點把手開啟）或游標在結尾（直接打數字開啟）。
    pub select_all: bool,
    /// 修改上一步的數值：套用前先復原該步（記錄當時的文件版次）。
    pub replace_rev: Option<u64>,
}

/// 使用者拖中心球指定的旋轉／縮放中心。只有選取的物體沒變、文件版次一致時才有效，
/// 否則回到物體中心（例如復原後、換了選取）。
#[derive(Clone, Debug)]
pub struct CustomPivot {
    pub ids: Vec<String>,
    pub point: DVec3,
    pub rev: u64,
}

#[derive(Default)]
pub struct GizmoController {
    pub custom_pivot: Option<CustomPivot>,
    pub enabled: bool,
    pub mode: GizmoMode,
    pub hover: Option<GizmoHandle>,
    pub drag: Option<GizmoDragState>,
    pub prompt: Option<GizmoNumericPrompt>,
    /// 每次移動都複製（給沒有鍵盤的觸控裝置）。
    pub copy_mode: bool,
    /// 這次拖拉放開後留下原件、在新位置放複本。
    pub copying: bool,
}

impl GizmoController {
    pub fn new() -> Self {
        Self {
            custom_pivot: None,
            enabled: false,
            mode: GizmoMode::Combined,
            hover: None,
            drag: None,
            prompt: None,
            copy_mode: false,
            copying: false,
        }
    }

    pub fn active_handle(&self) -> Option<GizmoHandle> {
        self.drag
            .as_ref()
            .map(|d| d.handle)
            .or_else(|| self.prompt.as_ref().map(|p| p.handle))
    }

    /// 目前有效的自訂中心；選取或文件版次對不上就視為沒有。
    pub fn custom_pivot_for(&self, selection: &[String], rev: u64) -> Option<DVec3> {
        self.custom_pivot.as_ref().filter(|c| c.rev == rev && c.ids == selection).map(|c| c.point)
    }

    /// 拖中心球時，把新的中心位置（世界座標）記進拖拉狀態；沒有可吸的點就維持上一個位置。
    pub fn set_pivot_target(&mut self, target: Option<DVec3>) {
        if let Some(d) = &mut self.drag
            && d.moved
            && d.handle == GizmoHandle::Pivot
            && let Some(p) = target
        {
            let delta = p - d.pivot;
            d.delta_vec = [delta.x, delta.y, delta.z];
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn cancel(&mut self) {
        self.drag = None;
        self.prompt = None;
        self.copying = false;
    }

    pub fn begin_drag(
        &mut self,
        handle: GizmoHandle,
        camera: &Camera,
        pivot: DVec3,
        bbox: Option<BBox>,
        local_x: f32,
        local_y: f32,
        width: f32,
        height: f32,
        ids: Vec<String>,
        base_transforms: HashMap<String, Transform>,
    ) -> bool {
        self.prompt = None;
        self.copying = false;
        let (orig, dir) = camera.ray_from_screen(local_x, local_y, width, height);
        let p3 = pivot.as_vec3();

        let (start_param, start_pt) = match handle {
            GizmoHandle::Move(axis) | GizmoHandle::Scale(axis) => {
                let Some(t) = gizmo_line_param(orig, dir, p3, AXIS_DIRS[axis as usize]) else {
                    return false;
                };
                (t as f64, DVec3::ZERO)
            }
            GizmoHandle::ScaleUniform => {
                let Some(t) = gizmo_line_param(orig, dir, p3, Vec3::Z)
                    .or_else(|| gizmo_line_param(orig, dir, p3, Vec3::X))
                else {
                    return false;
                };
                (t as f64, DVec3::ZERO)
            }
            GizmoHandle::Plane(axis) => {
                let Some(pt) = gizmo_plane_point(orig, dir, p3, AXIS_DIRS[axis as usize]) else {
                    return false;
                };
                (0.0, pt.as_dvec3())
            }
            GizmoHandle::Rotate(axis) => {
                let Some(ang) = gizmo_angle_deg(orig, dir, p3, axis, camera.pos) else {
                    return false;
                };
                (ang as f64, DVec3::ZERO)
            }
            GizmoHandle::Pivot => (0.0, DVec3::ZERO),
        };

        let ref_scale_len = if let Some(b) = bbox {
            let sz = [
                (b.max[0] - b.min[0]).abs().max(2.0),
                (b.max[1] - b.min[1]).abs().max(2.0),
                (b.max[2] - b.min[2]).abs().max(2.0),
            ];
            match handle {
                GizmoHandle::Scale(a) => (sz[a as usize] * 0.5).max(10.0),
                _ => ((sz[0] + sz[1] + sz[2]) / 6.0).max(10.0),
            }
        } else {
            20.0
        };

        self.drag = Some(GizmoDragState {
            handle,
            pivot,
            start_param,
            start_pt,
            start_x: local_x,
            start_y: local_y,
            moved: false,
            ids,
            base_transforms,
            delta_vec: [0.0, 0.0, 0.0],
            angle_deg: 0.0,
            scale_factor: [1.0, 1.0, 1.0],
            ref_scale_len,
            snap_hit: None,
            snap_src: Vec::new(),
            snap_dst: Vec::new(),
            feature_snap: None,
        });
        true
    }

    /// 拖拉開始後，設定被拖物體與其他物體的特徵點（移動時用來互相吸附）。
    pub fn set_snap_sets(&mut self, src: Vec<Vec3>, dst: Vec<FaceSnapPoint>) {
        if let Some(d) = &mut self.drag {
            d.snap_src = src;
            d.snap_dst = dst;
        }
    }

    pub fn update_drag(
        &mut self,
        camera: &Camera,
        local_x: f32,
        local_y: f32,
        width: f32,
        height: f32,
        mods: DragMods,
        snap_cfg: &SnapConfig,
        snap_candidates: &[(DMat4, &DisplayMesh)],
    ) {
        let Some(d) = &mut self.drag else {
            return;
        };
        if !d.moved {
            if (local_x - d.start_x).hypot(local_y - d.start_y) < 3.0 {
                return;
            }
            d.moved = true;
        }

        let (orig, dir) = camera.ray_from_screen(local_x, local_y, width, height);
        let p3 = d.pivot.as_vec3();
        // 縮放沒有複製的意思
        self.copying = (mods.copy || self.copy_mode)
            && matches!(d.handle, GizmoHandle::Move(_) | GizmoHandle::Plane(_) | GizmoHandle::Rotate(_));
        let alt = mods.alt;
        let step = if !alt && snap_cfg.enabled { snap_cfg.grid_step_mm } else { 0.0 };
        let astep = match (mods.shift, !alt && snap_cfg.enabled) {
            (true, _) => SHIFT_TURN_DEG,
            (false, true) => snap_cfg.angle_step_deg,
            (false, false) => 0.0,
        };
        d.snap_hit = None;
        d.feature_snap = None;

        match d.handle {
            // 中心球的位置由 App 依吸附點算好後用 `set_pivot_target` 給
            GizmoHandle::Pivot => {}
            GizmoHandle::Move(axis) => {
                if !alt && snap_cfg.enabled && snap_cfg.geom_snap
                    && let Some(t) = gizmo_line_param(orig, dir, p3, AXIS_DIRS[axis as usize])
                {
                    let mut raw = DVec3::ZERO;
                    raw[axis as usize] = t as f64 - d.start_param;
                    if let Some((delta, target)) =
                        feature_snap_delta(camera, width, height, &d.snap_src, &d.snap_dst, raw, axis as usize, false)
                    {
                        d.delta_vec = [delta.x, delta.y, delta.z];
                        d.feature_snap = Some(target);
                        return;
                    }
                }
                if !alt && snap_cfg.enabled && snap_cfg.geom_snap
                    && let Some(hit) = find_geom_snap(camera, local_x, local_y, width, height, 12.0, snap_candidates)
                {
                    let ax = AXIS_DIRS[axis as usize].as_dvec3();
                    let val = (hit.point.as_dvec3() - d.pivot).dot(ax);
                    d.delta_vec = [0.0, 0.0, 0.0];
                    d.delta_vec[axis as usize] = val;
                    d.snap_hit = Some(hit);
                    return;
                }
                if let Some(t) = gizmo_line_param(orig, dir, p3, AXIS_DIRS[axis as usize]) {
                    let val = snap_value(t as f64 - d.start_param, step);
                    d.delta_vec = [0.0, 0.0, 0.0];
                    d.delta_vec[axis as usize] = val;
                }
            }
            GizmoHandle::Plane(axis) => {
                let Some(pt) = gizmo_plane_point(orig, dir, p3, AXIS_DIRS[axis as usize]) else { return };
                let mut raw = pt.as_dvec3() - d.start_pt;
                raw[axis as usize] = 0.0;
                // 按住 Shift：只沿目前拖得比較遠的那個方向走直線
                let line = mods.shift.then(|| main_axis(raw));
                let keep = |v: DVec3| line.map_or(v, |k| only_axis(v, k));
                if !alt && snap_cfg.enabled && snap_cfg.geom_snap {
                    let along = line.unwrap_or(axis as usize);
                    if let Some((delta, target)) = feature_snap_delta(
                        camera, width, height, &d.snap_src, &d.snap_dst, keep(raw), along, line.is_none(),
                    ) {
                        d.delta_vec = delta.to_array();
                        d.feature_snap = Some(target);
                        return;
                    }
                    if let Some(hit) = find_geom_snap(camera, local_x, local_y, width, height, 12.0, snap_candidates) {
                        d.delta_vec = keep(hit.point.as_dvec3() - d.pivot).to_array();
                        d.delta_vec[axis as usize] = 0.0;
                        d.snap_hit = Some(hit);
                        return;
                    }
                }
                d.delta_vec = keep(raw).to_array().map(|v| snap_value(v, step));
            }
            GizmoHandle::Rotate(axis) => {
                if let Some(ang) = gizmo_angle_deg(orig, dir, p3, axis, camera.pos) {
                    let delta = wrap_angle_delta_deg(ang as f64 - d.start_param);
                    d.angle_deg = snap_value(delta, astep);
                }
            }
            GizmoHandle::Scale(axis) => {
                if let Some(t) = gizmo_line_param(orig, dir, p3, AXIS_DIRS[axis as usize]) {
                    let raw_delta = t as f64 - d.start_param;
                    let mut factor = (1.0 + raw_delta / d.ref_scale_len).max(0.05);
                    if !alt && snap_cfg.enabled {
                        factor = snap_value(factor, 0.05).max(0.05);
                    }
                    d.scale_factor = [1.0, 1.0, 1.0];
                    d.scale_factor[axis as usize] = factor;
                }
            }
            GizmoHandle::ScaleUniform => {
                let t_opt = gizmo_line_param(orig, dir, p3, Vec3::Z)
                    .or_else(|| gizmo_line_param(orig, dir, p3, Vec3::X));
                if let Some(t) = t_opt {
                    let raw_delta = t as f64 - d.start_param;
                    let mut factor = (1.0 + raw_delta / d.ref_scale_len).max(0.05);
                    if !alt && snap_cfg.enabled {
                        factor = snap_value(factor, 0.05).max(0.05);
                    }
                    d.scale_factor = [factor, factor, factor];
                }
            }
        }
    }

    pub fn end_drag(&mut self, rev: u64) -> Option<Command> {
        let d = self.drag.take()?;
        if d.handle == GizmoHandle::Pivot {
            // 拖過：記下新中心；只是點一下：還原到物體中心。都不改動文件
            self.custom_pivot = d.moved.then(|| CustomPivot {
                ids: d.ids.clone(),
                point: d.pivot + DVec3::from_array(d.delta_vec),
                rev,
            });
            return None;
        }
        if !d.moved {
            if d.handle.is_numeric_editable() {
                let init_val = match d.handle {
                    GizmoHandle::Move(_) | GizmoHandle::Rotate(_) => "0",
                    GizmoHandle::Scale(_) | GizmoHandle::ScaleUniform => "1",
                    GizmoHandle::Plane(_) | GizmoHandle::Pivot => "0",
                };
                self.prompt = Some(GizmoNumericPrompt {
                    handle: d.handle,
                    pivot: d.pivot,
                    ids: d.ids,
                    buf: init_val.to_owned(),
                    focus_requested: true,
                    select_all: true,
                    replace_rev: None,
                });
            }
            return None;
        }

        match d.handle {
            GizmoHandle::Pivot => None,
            GizmoHandle::Move(_) | GizmoHandle::Plane(_) => {
                if d.delta_vec.iter().all(|&v| v.abs() < 1e-9) {
                    None
                } else {
                    Some(Command::Translate {
                        ids: d.ids,
                        delta: d.delta_vec,
                    })
                }
            }
            GizmoHandle::Rotate(axis) => {
                if d.angle_deg.abs() < 1e-9 {
                    None
                } else {
                    let ax = AXIS_DIRS[axis as usize].as_dvec3().to_array();
                    Some(Command::Rotate {
                        ids: d.ids,
                        axis: ax,
                        angle_deg: d.angle_deg,
                        pivot: d.pivot.to_array(),
                    })
                }
            }
            GizmoHandle::Scale(_) | GizmoHandle::ScaleUniform => {
                if d.scale_factor.iter().all(|&v| (v - 1.0).abs() < 1e-9) {
                    None
                } else {
                    Some(Command::Scale {
                        ids: d.ids,
                        factor: d.scale_factor,
                        pivot: Some(d.pivot.to_array()),
                    })
                }
            }
        }
    }

    /// 計算 Gizmo 拖拉預覽中的最上層節點變換矩陣覆蓋（不修改 Doc）。
    pub fn preview_top_matrix(&self, top_node: &SceneNode) -> Option<DMat4> {
        let d = self.drag.as_ref()?;
        if !d.moved || !d.ids.iter().any(|id| id == top_node.id()) {
            return None;
        }
        let base_t = d.base_transforms.get(top_node.id())?;
        match d.handle {
            // 移動中心球不改動物體
            GizmoHandle::Pivot => None,
            GizmoHandle::Move(_) | GizmoHandle::Plane(_) => {
                let mut t = base_t.clone();
                t.p[0] += d.delta_vec[0];
                t.p[1] += d.delta_vec[1];
                t.p[2] += d.delta_vec[2];
                Some(t_to_mat(&t))
            }
            GizmoHandle::Rotate(axis) => {
                let ax = AXIS_DIRS[axis as usize].as_dvec3();
                let q = DQuat::from_axis_angle(ax, d.angle_deg.to_radians());
                let mut t = base_t.clone();
                let p = d.pivot + q * (DVec3::from_array(t.p) - d.pivot);
                let nq = (q * DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize()).normalize();
                t.p = [p.x, p.y, p.z];
                t.q = [nq.x, nq.y, nq.z, nq.w];
                Some(t_to_mat(&t))
            }
            GizmoHandle::Scale(_) | GizmoHandle::ScaleUniform => {
                let mut t = base_t.clone();
                let f = DVec3::from_array(d.scale_factor);
                t.s = [t.s[0] * f.x, t.s[1] * f.y, t.s[2] * f.z];
                let q = DQuat::from_xyzw(t.q[0], t.q[1], t.q[2], t.q[3]).normalize();
                let rel = q.inverse() * (DVec3::from_array(t.p) - d.pivot);
                let scaled = DVec3::new(rel.x * f.x, rel.y * f.y, rel.z * f.z);
                let new_p = d.pivot + q * scaled;
                t.p = [new_p.x, new_p.y, new_p.z];
                Some(t_to_mat(&t))
            }
        }
    }

    pub fn gizmo_center_with_drag(&self, base_center: Vec3) -> Vec3 {
        if let Some(d) = &self.drag
            && d.moved
        {
            match d.handle {
                GizmoHandle::Move(_) | GizmoHandle::Plane(_) | GizmoHandle::Pivot => {
                    return d.pivot.as_vec3() + Vec3::new(d.delta_vec[0] as f32, d.delta_vec[1] as f32, d.delta_vec[2] as f32);
                }
                _ => return d.pivot.as_vec3(),
            }
        }
        base_center
    }

    pub fn dim_overlay(&self, gizmo_center: Vec3, gizmo_scale: f32, i18n: &I18n, unit: LengthUnit) -> Option<DimOverlay> {
        let d = self.drag.as_ref()?;
        if !d.moved {
            return None;
        }
        let tip = gizmo_center + gizmo_tip_local(d.handle) * gizmo_scale;
        match d.handle {
            GizmoHandle::Pivot => None,
            GizmoHandle::Move(a) => {
                let ax_name = GizmoHandle::axis_label(a);
                let val = d.delta_vec[a as usize];
                Some(DimOverlay {
                    from: d.pivot.as_vec3(),
                    to: gizmo_center,
                    anchor: tip,
                    text: format!("Δ{ax_name}: {} {}", unit.format_mm(val), unit.code()),
                })
            }
            GizmoHandle::Plane(a) => {
                let u = ((a + 1) % 3) as usize;
                let v = ((a + 2) % 3) as usize;
                Some(DimOverlay {
                    from: d.pivot.as_vec3(),
                    to: gizmo_center,
                    anchor: tip,
                    text: format!(
                        "Δ{}: {}, Δ{}: {} {}",
                        GizmoHandle::axis_label(u as u8),
                        unit.format_mm(d.delta_vec[u]),
                        GizmoHandle::axis_label(v as u8),
                        unit.format_mm(d.delta_vec[v]),
                        unit.code()
                    ),
                })
            }
            GizmoHandle::Rotate(a) => Some(DimOverlay {
                from: d.pivot.as_vec3(),
                to: d.pivot.as_vec3(),
                anchor: tip,
                text: i18n.t_args("panel.gizmo.rotate_overlay", &[("axis", GizmoHandle::axis_label(a)), ("angle", &format!("{:.1}", d.angle_deg))]),
            }),
            GizmoHandle::Scale(a) => Some(DimOverlay {
                from: d.pivot.as_vec3(),
                to: d.pivot.as_vec3(),
                anchor: tip,
                text: i18n.t_args("panel.gizmo.scale_overlay", &[("axis", GizmoHandle::axis_label(a)), ("factor", &format!("{:.2}", d.scale_factor[a as usize]))]),
            }),
            GizmoHandle::ScaleUniform => Some(DimOverlay {
                from: d.pivot.as_vec3(),
                to: d.pivot.as_vec3(),
                anchor: tip,
                text: i18n.t_args("panel.gizmo.uniform_overlay", &[("factor", &format!("{:.2}", d.scale_factor[0]))]),
            }),
        }
    }

    pub fn dragging_top_ids(&self) -> HashSet<String> {
        let mut s = HashSet::new();
        if let Some(d) = &self.drag {
            for id in &d.ids {
                s.insert(id.clone());
            }
        }
        s
    }

    /// 繪製點選把手後的浮動精準數值輸入窗，確認後回傳對應 Command。
    pub fn show_numeric_prompt(
        &mut self,
        ctx: &egui::Context,
        vp_rect: egui::Rect,
        camera: &Camera,
        gizmo_center: Vec3,
        gizmo_scale: f32,
        i18n: &I18n,
        unit: LengthUnit,
    ) -> Option<Command> {
        let p = self.prompt.as_mut()?;
        let tip = gizmo_center + gizmo_tip_local(p.handle) * gizmo_scale;
        let screen = camera
            .world_to_screen(tip, vp_rect.width(), vp_rect.height())
            .unwrap_or([vp_rect.width() * 0.5, vp_rect.height() * 0.5]);
        let pos = egui::Pos2::new(
            (vp_rect.left() + screen[0] + 12.0).clamp(vp_rect.left() + 8.0, vp_rect.right() - 210.0),
            (vp_rect.top() + screen[1] - 18.0).clamp(vp_rect.top() + 8.0, vp_rect.bottom() - 60.0),
        );

        let title = match p.handle {
            GizmoHandle::Move(a) => i18n.t_args("panel.gizmo.move_title", &[("axis", GizmoHandle::axis_label(a))]),
            GizmoHandle::Rotate(a) => i18n.t_args("panel.gizmo.rotate_title", &[("axis", GizmoHandle::axis_label(a))]),
            GizmoHandle::Scale(a) => i18n.t_args("panel.gizmo.scale_title", &[("axis", GizmoHandle::axis_label(a))]),
            GizmoHandle::ScaleUniform => i18n.t("panel.gizmo.uniform_title").to_owned(),
            GizmoHandle::Plane(_) | GizmoHandle::Pivot => i18n.t("panel.gizmo.plane_title").to_owned(),
        };
        let unit_label = p.handle.unit_label();

        let mut cmd = None;
        let mut close = false;

        egui::Area::new(egui::Id::unique("gizmo_numeric_prompt"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(egui::Color32::WHITE)
                    .stroke(egui::Stroke::new(1.5, LIGHT_CAD.accent))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let is_move = matches!(p.handle, GizmoHandle::Move(_));
                            let (val_opt, resp) = if is_move {
                                num_field_length(ui, &title, &mut p.buf, 68.0, unit)
                            } else {
                                num_field_unit(ui, &title, &mut p.buf, 68.0, unit_label)
                            };
                            if p.focus_requested {
                                ui_kit::focus_field(ui.ctx(), &resp, p.buf.chars().count(), p.select_all);
                                p.focus_requested = false;
                            }
                            let enter_or_apply = ui.button(i18n.t("panel.button.apply")).clicked()
                                || (val_opt.is_some() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                close = true;
                            } else if enter_or_apply
                                && let Some(v) = if matches!(p.handle, GizmoHandle::Move(_)) {
                                    geom::units::parse_length(&p.buf, unit)
                                } else {
                                    p.buf.trim().parse::<f64>().ok().filter(|v| v.is_finite())
                                }
                            {
                                cmd = match p.handle {
                                    GizmoHandle::Move(a) if v.abs() > 1e-9 => {
                                        let mut delta = [0.0; 3];
                                        delta[a as usize] = v;
                                        Some(Command::Translate { ids: p.ids.clone(), delta })
                                    }
                                    GizmoHandle::Rotate(a) if v.abs() > 1e-9 => Some(Command::Rotate {
                                        ids: p.ids.clone(),
                                        axis: AXIS_DIRS[a as usize].as_dvec3().to_array(),
                                        angle_deg: v,
                                        pivot: p.pivot.to_array(),
                                    }),
                                    GizmoHandle::Scale(a) if v > 0.0 && (v - 1.0).abs() > 1e-9 => {
                                        let mut factor = [1.0; 3];
                                        factor[a as usize] = v;
                                        Some(Command::Scale {
                                            ids: p.ids.clone(),
                                            factor,
                                            pivot: Some(p.pivot.to_array()),
                                        })
                                    }
                                    GizmoHandle::ScaleUniform if v > 0.0 && (v - 1.0).abs() > 1e-9 => Some(Command::Scale {
                                        ids: p.ids.clone(),
                                        factor: [v, v, v],
                                        pivot: Some(p.pivot.to_array()),
                                    }),
                                    _ => None,
                                };
                                close = true;
                            }
                            if ui.button("✕").clicked() {
                                close = true;
                            }
                        });
                    });
            });

        if close {
            self.prompt = None;
        }
        cmd
    }
}
