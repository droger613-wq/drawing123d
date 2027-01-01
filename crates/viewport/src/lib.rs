//! L5 純邏輯 3D 視口（相機數學、Z-up 環繞／平移／縮放、平滑視角動畫、射線拾取、Gizmo／ViewCube／吸附）。
pub mod deviation;
pub mod align;
pub mod axis;
pub mod clip;
pub mod contact;
pub mod facesnap;
pub mod gizmo;
pub mod measure;
pub mod resize;
pub mod snap;
pub mod subpick;
pub mod viewcube;

use geom::{BBox, DisplayMesh};
use glam::{DMat4, Mat4, Quat, Vec3};

pub const GRID_SIZE: f32 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    /// 一般模式（預設）：實體＋邊線，舊著色不變。
    ShadedEdges,
    Shaded,
    Wire,
    /// 渲染預覽（0.3）：IBL＋GGX PBR＋ACES，隱藏格線與邊線。
    RenderPreview,
}

/// 渲染預覽程序環境（0.3 階段 B）：工作室／戶外／室內三組，
/// 設定保存、切換即時預覽（D-R1 程序生成，無檔案）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderEnvironment {
    #[default]
    Studio,
    Outdoor,
    Indoor,
}

impl RenderEnvironment {
    pub const ALL: [Self; 3] = [Self::Studio, Self::Outdoor, Self::Indoor];

    pub fn code(self) -> &'static str {
        match self {
            Self::Studio => "studio",
            Self::Outdoor => "outdoor",
            Self::Indoor => "indoor",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.code() == code.trim())
    }

    /// shader uniform 用的序號。
    pub fn index(self) -> f32 {
        match self {
            Self::Studio => 0.0,
            Self::Outdoor => 1.0,
            Self::Indoor => 2.0,
        }
    }
}

/// 渲染預覽背景：環境天空地板（預設）／全白（地面陰影保留）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderBackground {
    #[default]
    Environment,
    White,
}

impl RenderBackground {
    pub const ALL: [Self; 2] = [Self::Environment, Self::White];
    pub fn code(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::White => "white",
        }
    }
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.code() == code.trim())
    }
    pub fn is_white(self) -> bool {
        matches!(self, Self::White)
    }

    /// 實際背景（使用者拍板）：渲染預覽隱藏格線＝全白（地面陰影保留），
    /// 顯示格線＝環境天空地板；其他模式一律環境（背景只在渲染預覽生效）。
    pub fn effective(mode: DisplayMode, show_grid: bool) -> Self {
        if mode.is_render_preview() && !show_grid {
            Self::White
        } else {
            Self::Environment
        }
    }
}

impl DisplayMode {
    pub fn is_render_preview(self) -> bool {
        matches!(self, DisplayMode::RenderPreview)
    }

    /// 此模式是否隱藏格線（渲染預覽乾淨呈現，D-R3）。
    pub fn hides_grid(self) -> bool {
        self.is_render_preview()
    }

    /// 此模式是否隱藏未選取物件的邊線（選取邊線仍顯示）。
    pub fn hides_edges(self) -> bool {
        matches!(self, DisplayMode::Shaded | DisplayMode::RenderPreview)
    }
}

#[derive(Clone, Debug)]
pub struct PickHit {
    pub solid_id: String,
    pub top_id: String,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub face_index: u32,
    pub planar: bool,
    pub face_center: Vec3,
    /// 命中面的世界座標包圍盒（`pick_scene_solid` 填入；直接拾取網格時退化為命中點）。
    /// 文字定位以此估算面寬／面高，決定預設字高。
    pub face_min: Vec3,
    pub face_max: Vec3,
}

#[derive(Clone, Debug)]
pub struct CameraAnim {
    pub start_sec: f64,
    pub duration_sec: f64,
    pub from_pos: Vec3,
    pub to_pos: Vec3,
    pub from_target: Vec3,
    pub to_target: Vec3,
}

/// 使用者不能做的視角操作；程式自己設定位置不受影響。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraLock {
    pub turn: bool,
    /// 縮放與平移。
    pub zoom: bool,
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub pos: Vec3,
    pub target: Vec3,
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
    /// 場景包圍球，每幀由視口更新，決定遠裁面與縮放上限（見 clip.rs）。
    pub scene: Option<clip::SceneSphere>,
    pub anim: Option<CameraAnim>,
    pub lock: CameraLock,
    /// 正交投影：遠近一樣大。畫面大小和立體時 `target` 那個距離相同，所以縮放一樣是改視距。
    pub flat: bool,
    /// 左右傾斜（度），像歪頭；正的是往右歪。
    pub roll: f32,
}

impl Default for Camera {
    fn default() -> Self {
        let target = Vec3::new(GRID_SIZE * 0.5, GRID_SIZE * 0.5, 0.0);
        Self {
            pos: Vec3::new(target.x + 170.0, target.y - 230.0, 170.0),
            target,
            fov_deg: 35.0,
            near: 0.5,
            far: 20000.0,
            scene: None,
            anim: None,
            lock: CameraLock::default(),
            flat: false,
            roll: 0.0,
        }
    }
}

impl Camera {
    pub fn home(&mut self) {
        *self = Self::default();
    }

    /// 畫面的（右, 上, 前）方向，含傾斜。
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let f = (self.target - self.pos).normalize_or(Vec3::Y);
        let r = if f.z.abs() > 0.9999 {
            Vec3::X
        } else {
            f.cross(Vec3::Z).normalize_or(Vec3::X)
        };
        let u = r.cross(f);
        let (sin, cos) = self.roll.to_radians().sin_cos();
        (r * cos - u * sin, u * cos + r * sin, f)
    }

    pub fn view_matrix(&self) -> Mat4 {
        let (r, u, f) = self.axes();
        Mat4::from_cols(
            glam::Vec4::new(r.x, u.x, -f.x, 0.0),
            glam::Vec4::new(r.y, u.y, -f.y, 0.0),
            glam::Vec4::new(r.z, u.z, -f.z, 0.0),
            glam::Vec4::new(-r.dot(self.pos), -u.dot(self.pos), f.dot(self.pos), 1.0),
        )
    }

    pub fn proj_matrix(&self, aspect: f32) -> Mat4 {
        let f = 1.0 / (self.fov_deg.to_radians() * 0.5).tan();
        let (near, far) = self.clip_planes();
        let nf = 1.0 / (near - far);
        if self.flat {
            let f = 1.0 / self.half_height();
            return Mat4::from_cols(
                glam::Vec4::new(f / aspect.max(0.01), 0.0, 0.0, 0.0),
                glam::Vec4::new(0.0, f, 0.0, 0.0),
                glam::Vec4::new(0.0, 0.0, nf, 0.0),
                glam::Vec4::new(0.0, 0.0, near * nf, 1.0),
            );
        }
        Mat4::from_cols(
            glam::Vec4::new(f / aspect.max(0.01), 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, f, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, far * nf, -1.0),
            glam::Vec4::new(0.0, 0.0, far * near * nf, 0.0),
        )
    }

    /// `target` 那個距離上，畫面高度的一半。
    fn half_height(&self) -> f32 {
        (self.target - self.pos).length().max(1e-3) * (self.fov_deg.to_radians() * 0.5).tan()
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj_matrix(aspect) * self.view_matrix()
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        if self.lock.turn {
            return;
        }
        self.anim = None;
        let pv = self.target;
        let az = Quat::from_axis_angle(Vec3::Z, -dx * 0.007);
        let mut cam_off = az * (self.pos - pv);
        let view_dir = self.target - self.pos;
        let view_az = (az * view_dir).normalize_or_zero();
        let right = if view_az.z.abs() > 0.99999 {
            Vec3::X
        } else {
            view_az.cross(Vec3::Z).normalize_or(Vec3::X)
        };
        let polar = (-view_az.z).clamp(-1.0, 1.0).acos();
        let mut el = -dy * 0.007;
        let min_p = 0.005f32;
        let max_p = std::f32::consts::PI - 0.005;
        if polar - el < min_p { el = polar - min_p; }
        if polar - el > max_p { el = polar - max_p; }
        let elq = Quat::from_axis_angle(right, el);
        cam_off = elq * cam_off;
        self.pos = pv + cam_off;
    }

    pub fn pan(&mut self, dx: f32, dy: f32, viewport_h: f32) {
        if self.lock.zoom {
            return;
        }
        self.anim = None;
        let h = viewport_h.max(1.0);
        let dist = (self.target - self.pos).length().max(1.0);
        let unit = 2.0 * dist * (self.fov_deg.to_radians() * 0.5).tan() / h;
        let (right, up, _) = self.axes();
        let delta = -right * (dx * unit) + up * (dy * unit);
        self.pos += delta;
        self.target += delta;
    }

    pub fn zoom(&mut self, scroll_y: f32) {
        if self.lock.zoom {
            return;
        }
        self.anim = None;
        let factor = 0.9982f32.powf(scroll_y.clamp(-400.0, 400.0));
        let off = self.pos - self.target;
        let next = off * factor;
        if self.zoom_allowed(next.length()) {
            self.pos = self.target + next;
        }
    }

    pub fn fit_bbox(&mut self, bbox: &BBox, aspect: f32) {
        self.anim = None;
        let min = Vec3::new(bbox.min[0] as f32, bbox.min[1] as f32, bbox.min[2] as f32);
        let max = Vec3::new(bbox.max[0] as f32, bbox.max[1] as f32, bbox.max[2] as f32);
        let center = (min + max) * 0.5;
        let r = ((max - min).length() * 0.5).max(10.0);
        let fov = self.fov_deg.to_radians();
        let fov_min = fov.min(2.0 * ((fov * 0.5).tan() * aspect.max(0.01)).atan());
        let dist = (r / (fov_min * 0.5).sin()) * 1.15;
        let dir = (self.pos - self.target).normalize_or(Vec3::new(0.6, -0.8, 0.62).normalize());
        self.target = center;
        self.pos = center + dir * dist;
    }

    /// 平滑轉到指定視角方向（dir 為由 target 指向相機的單位方向）。
    pub fn animate_to_dir(&mut self, dir: Vec3, now_sec: f64, target_override: Option<(Vec3, f32)>) {
        if self.lock.turn || (self.lock.zoom && target_override.is_some()) {
            return;
        }
        let mut d = dir.normalize_or(Vec3::new(0.6, -0.8, 0.62).normalize());
        if d.z.abs() > 0.9999 {
            d = Vec3::new(0.0, -0.0002 * d.z.signum(), d.z.signum()).normalize();
        }
        let (to_target, dist) = target_override.unwrap_or_else(|| {
            (self.target, (self.pos - self.target).length().max(10.0))
        });
        self.anim = Some(CameraAnim {
            start_sec: now_sec,
            duration_sec: 0.36,
            from_pos: self.pos,
            to_pos: to_target + d * dist,
            from_target: self.target,
            to_target,
        });
    }

    pub fn animate_home(&mut self, now_sec: f64) {
        let def = Self::default();
        let dir = (def.pos - def.target).normalize();
        let dist = (def.pos - def.target).length();
        self.animate_to_dir(dir, now_sec, Some((def.target, dist)));
    }

    pub fn animate_fit_bbox(&mut self, bbox: &BBox, aspect: f32, now_sec: f64) {
        let min = Vec3::new(bbox.min[0] as f32, bbox.min[1] as f32, bbox.min[2] as f32);
        let max = Vec3::new(bbox.max[0] as f32, bbox.max[1] as f32, bbox.max[2] as f32);
        let center = (min + max) * 0.5;
        let r = ((max - min).length() * 0.5).max(10.0);
        let fov = self.fov_deg.to_radians();
        let fov_min = fov.min(2.0 * ((fov * 0.5).tan() * aspect.max(0.01)).atan());
        let dist = (r / (fov_min * 0.5).sin()) * 1.15;
        let dir = (self.pos - self.target).normalize_or(Vec3::new(0.6, -0.8, 0.62).normalize());
        self.animate_to_dir(dir, now_sec, Some((center, dist)));
    }

    /// 平滑對正到指定平面（進入 2D 草圖模式或正視平面）。
    pub fn animate_to_plane(&mut self, origin: Vec3, normal: Vec3, span: f32, now_sec: f64) {
        let dist = (span.max(40.0) * 1.9).clamp(60.0, 2500.0);
        let dir = normal.normalize_or(Vec3::Z);
        self.animate_to_dir(dir, now_sec, Some((origin, dist)));
    }

    /// 更新視角補間動畫，回傳是否仍在動畫中。
    pub fn step_anim(&mut self, now_sec: f64) -> bool {
        let Some(a) = self.anim.clone() else {
            return false;
        };
        let k = ((now_sec - a.start_sec) / a.duration_sec).clamp(0.0, 1.0) as f32;
        let e = if k < 0.5 { 2.0 * k * k } else { 1.0 - (-2.0 * k + 2.0).powi(2) * 0.5 };
        let from_off = a.from_pos - a.from_target;
        let to_off = a.to_pos - a.to_target;
        let from_len = from_off.length().max(1.0);
        let to_len = to_off.length().max(1.0);
        let len = from_len + (to_len - from_len) * e;
        let fd = from_off / from_len;
        let td = to_off / to_len;
        let q = if fd.dot(td) < -0.9995 {
            let perp = if fd.z.abs() < 0.9 { fd.cross(Vec3::Z) } else { fd.cross(Vec3::X) }.normalize_or(Vec3::X);
            Quat::from_axis_angle(perp, std::f32::consts::PI)
        } else {
            Quat::from_rotation_arc(fd, td)
        };
        let qi = Quat::IDENTITY.slerp(q, e);
        let off = (qi * fd).normalize() * len;
        self.target = a.from_target.lerp(a.to_target, e);
        self.pos = self.target + off;
        if k >= 1.0 {
            self.pos = a.to_pos;
            self.target = a.to_target;
            self.anim = None;
            false
        } else {
            true
        }
    }

    pub fn world_per_px(&self, at: Vec3, viewport_h: f32) -> f32 {
        let at = if self.flat { self.target } else { at };
        let d = (self.pos - at).length().max(1.0);
        (2.0 * d * (self.fov_deg.to_radians() * 0.5).tan()) / viewport_h.max(1.0)
    }

    pub fn world_to_screen(&self, p: Vec3, w: f32, h: f32) -> Option<[f32; 2]> {
        let vp = self.view_proj(w / h.max(1.0));
        let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= 1e-5 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some([(ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h])
    }

    /// 由畫面像素座標 `(x, y)`（相對於 viewport 左上角）射出一條世界座標射線 `(origin, dir)`。
    pub fn ray_from_screen(&self, x: f32, y: f32, w: f32, h: f32) -> (Vec3, Vec3) {
        let nx = (x / w.max(1.0)) * 2.0 - 1.0;
        let ny = 1.0 - (y / h.max(1.0)) * 2.0;
        // 直接用相機座標軸算，不對投影矩陣求逆：遠近裁面比很大時 f32 求逆會失準
        let vm = self.view_matrix();
        let (right, up, back) = (vm.row(0).truncate(), vm.row(1).truncate(), vm.row(2).truncate());
        let half = (self.fov_deg.to_radians() * 0.5).tan();
        let aspect = (w / h.max(1.0)).max(0.01);
        let along = right * (nx * half * aspect) + up * (ny * half) - back;
        let (near, _) = self.clip_planes();
        if self.flat {
            let half = self.half_height();
            let at = right * (nx * half * aspect) + up * (ny * half) - back * near;
            return (self.pos + at, -back);
        }
        (self.pos + along * near, along.normalize_or(Vec3::NEG_Z))
    }
}

/// 三角形邊上放寬的比例：f32 的誤差會讓剛好打在兩片接縫上的射線兩片都算沒打中，穿到後面去。
const SEAM: f32 = 1e-5;

pub fn ray_triangle(orig: Vec3, dir: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f32> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = orig - v0;
    let u = f * s.dot(h);
    if !(-SEAM..=1.0 + SEAM).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < -SEAM || u + v > 1.0 + SEAM {
        return None;
    }
    let t = f * e2.dot(q);
    (t > 1e-4).then_some(t)
}

/// 在顯示網格中進行射線拾取，回傳距離、世界交點、外法向與 B-rep 面編號。
pub fn pick_solid_mesh(
    orig: Vec3,
    dir: Vec3,
    world: DMat4,
    solid_id: &str,
    top_id: &str,
    mesh: &DisplayMesh,
) -> Option<PickHit> {
    let m = Mat4::from_cols_array_2d(&world.to_cols_array_2d().map(|col| col.map(|x| x as f32)));
    let inv = m.inverse();
    let lorig = inv.transform_point3(orig);
    let ldir = inv.transform_vector3(dir).normalize_or_zero();

    // 先做 AABB 快速剔除
    let bmin = Vec3::new(mesh.bbox.min[0] as f32, mesh.bbox.min[1] as f32, mesh.bbox.min[2] as f32);
    let bmax = Vec3::new(mesh.bbox.max[0] as f32, mesh.bbox.max[1] as f32, mesh.bbox.max[2] as f32);
    let (mut tmin, mut tmax) = (0.0f32, f32::INFINITY);
    for c in 0..3 {
        let inv_d = if ldir[c].abs() < 1e-9 { 1e9 } else { 1.0 / ldir[c] };
        let mut t0 = (bmin[c] - lorig[c]) * inv_d;
        let mut t1 = (bmax[c] - lorig[c]) * inv_d;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        tmin = tmin.max(t0);
        tmax = tmax.min(t1);
        if tmax < tmin {
            return None;
        }
    }

    let pos = &mesh.positions;
    let pt = |i: u32| -> Vec3 {
        let k = i as usize * 3;
        Vec3::new(pos[k], pos[k + 1], pos[k + 2])
    };
    let mut best: Option<(f32, u32, Vec3)> = None;
    for (fi, fr) in mesh.faces.iter().enumerate() {
        for ti in fr.start..(fr.start + fr.count) {
            let k = ti as usize * 3;
            let (a, b, c) = (pt(mesh.indices[k]), pt(mesh.indices[k + 1]), pt(mesh.indices[k + 2]));
            if let Some(t) = ray_triangle(lorig, ldir, a, b, c) {
                if best.is_none_or(|(bt, _, _)| t < bt) {
                    let n = (b - a).cross(c - a).normalize_or(Vec3::Z);
                    best = Some((t, fi as u32, n));
                }
            }
        }
    }
    let (lt, face_index, ln) = best?;
    let lhit = lorig + ldir * lt;
    let whit = m.transform_point3(lhit);
    let wnorm = m.transform_vector3(ln).normalize_or(Vec3::Z);
    Some(PickHit {
        solid_id: solid_id.to_owned(),
        top_id: top_id.to_owned(),
        distance: (whit - orig).length(),
        point: whit,
        normal: wnorm,
        face_index,
        planar: false,
        face_center: whit,
        face_min: whit,
        face_max: whit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geom::WeldedMesh;

    /// 從實際漏掉的角度，一路打在長方形面的對角線上。
    #[test]
    fn a_ray_on_the_seam_does_not_slip_through() {
        let p = [[-75.0, 0.0], [4075.0, 0.0], [4075.0, 3000.0], [-75.0, 3000.0]].map(|[x, z]: [f32; 2]| Vec3::new(x, -75.0, z));
        let eye = Vec3::new(7809.0, -6376.63, 7309.0);
        for i in 1..1000 {
            let at = p[0].lerp(p[2], i as f32 / 1000.0);
            let dir = (at - eye).normalize();
            let hit = [[0, 1, 2], [0, 2, 3]].iter().any(|t| ray_triangle(eye, dir, p[t[0]], p[t[1]], p[t[2]]).is_some());
            assert!(hit, "{at}");
        }
    }

    #[test]
    fn camera_ray_hits_box_face() {
        let cam = Camera::default();
        let (orig, dir) = cam.ray_from_screen(400.0, 300.0, 800.0, 600.0);
        assert!((dir - (cam.target - cam.pos).normalize()).length() < 1e-4);
        let mesh = geom::stl::mesh_display_data(
            &WeldedMesh {
                positions: vec![90.0, 90.0, 0.0, 110.0, 90.0, 0.0, 110.0, 110.0, 0.0, 90.0, 110.0, 0.0, 90.0, 90.0, 20.0, 110.0, 90.0, 20.0, 110.0, 110.0, 20.0, 90.0, 110.0, 20.0],
                indices: vec![0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7, 1, 2, 6, 1, 6, 5],
            },
            35.0,
        );
        let hit = pick_solid_mesh(orig, dir, DMat4::IDENTITY, "s1", "s1", &mesh);
        assert!(hit.is_some());
    }

    #[test]
    fn display_mode_render_preview_hides_grid_and_edges() {
        assert!(DisplayMode::RenderPreview.is_render_preview());
        assert!(DisplayMode::RenderPreview.hides_grid());
        assert!(DisplayMode::RenderPreview.hides_edges());
        // 一般模式為預設外觀：格線與邊線都保留
        assert!(!DisplayMode::ShadedEdges.hides_grid());
        assert!(!DisplayMode::ShadedEdges.hides_edges());
        assert!(!DisplayMode::Wire.hides_edges());
    }

    #[test]
    fn render_background_follows_grid_toggle() {
        // 渲染預覽：隱藏格線＝全白，顯示格線＝環境天空地板
        assert_eq!(
            RenderBackground::effective(DisplayMode::RenderPreview, false),
            RenderBackground::White
        );
        assert_eq!(
            RenderBackground::effective(DisplayMode::RenderPreview, true),
            RenderBackground::Environment
        );
        // 一般模式不受格線開關影響
        assert_eq!(
            RenderBackground::effective(DisplayMode::ShadedEdges, false),
            RenderBackground::Environment
        );
    }

    #[test]
    fn a_locked_camera_ignores_the_user() {
        let mut cam = Camera { lock: CameraLock { turn: true, zoom: true }, ..Default::default() };
        let before = (cam.pos, cam.target);
        cam.orbit(40.0, 20.0);
        cam.pan(40.0, 20.0, 600.0);
        cam.zoom(100.0);
        cam.animate_home(0.0);
        cam.animate_to_dir(Vec3::Z, 0.0, None);
        assert!(cam.anim.is_none() && (cam.pos, cam.target) == before);
        cam.lock.turn = false;
        cam.orbit(40.0, 20.0);
        assert!(cam.pos != before.0 && cam.target == before.1);
        cam.animate_to_dir(Vec3::Z, 0.0, None);
        assert!(cam.anim.is_some(), "只鎖縮放時仍可轉到指定方向");
    }

    #[test]
    fn a_tilted_camera_turns_the_picture_and_still_points_at_the_same_spot() {
        let mut cam = Camera { pos: Vec3::new(0.0, -100.0, 0.0), target: Vec3::ZERO, roll: 90.0, ..Default::default() };
        // 往右歪 90 度：世界的上方跑到畫面左邊
        let at = cam.world_to_screen(Vec3::Z * 10.0, 800.0, 600.0).unwrap();
        assert!(at[0] < 390.0 && (at[1] - 300.0).abs() < 1e-2, "{at:?}");
        let (from, dir) = cam.ray_from_screen(at[0], at[1], 800.0, 600.0);
        let hit = from + dir * (-from.y / dir.y);
        assert!((hit - Vec3::Z * 10.0).length() < 1e-2, "{hit}");
        // 平移照畫面的方向：往右拖，畫面上的東西就往右
        cam.pan(50.0, 0.0, 600.0);
        assert!((cam.world_to_screen(Vec3::ZERO, 800.0, 600.0).unwrap()[0] - 450.0).abs() < 0.1);
    }

    #[test]
    fn camera_smooth_top_view_animation() {
        let mut cam = Camera::default();
        cam.animate_to_dir(Vec3::Z, 0.0, None);
        assert!(cam.step_anim(0.18));
        assert!(!cam.step_anim(0.50));
        let vm = cam.view_matrix();
        assert!(vm.determinant().is_finite());
        assert!((cam.pos - cam.target).normalize().z > 0.99);
    }
}
