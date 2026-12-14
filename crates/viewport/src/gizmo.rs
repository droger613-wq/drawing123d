//! L5 純邏輯 3D Gizmo（移動／旋轉／縮放把手定義、射線拾取與拖拉參數計算）。
use crate::Camera;
use glam::Vec3;

pub const AXIS_DIRS: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GizmoMode {
    #[default]
    Combined,
    Move,
    Rotate,
    Scale,
}

impl GizmoMode {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Combined => "移動/旋轉",
            Self::Move => "移動",
            Self::Rotate => "旋轉",
            Self::Scale => "縮放",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GizmoHandle {
    Move(u8),
    Plane(u8),
    Rotate(u8),
    Scale(u8),
    ScaleUniform,
    /// 中心球：拖它可改變旋轉／縮放的中心（不改動物體），點一下還原到物體中心。
    Pivot,
}

impl GizmoHandle {
    pub fn axis_index(self) -> Option<u8> {
        match self {
            Self::Move(a) | Self::Plane(a) | Self::Rotate(a) | Self::Scale(a) => Some(a),
            Self::ScaleUniform | Self::Pivot => None,
        }
    }

    pub fn axis_label(axis: u8) -> &'static str {
        match axis {
            0 => "X",
            1 => "Y",
            _ => "Z",
        }
    }

    pub fn is_numeric_editable(self) -> bool {
        matches!(self, Self::Move(_) | Self::Rotate(_) | Self::Scale(_) | Self::ScaleUniform)
    }

    pub fn unit_label(self) -> &'static str {
        match self {
            Self::Move(_) | Self::Plane(_) | Self::Pivot => "mm",
            Self::Rotate(_) => "°",
            Self::Scale(_) | Self::ScaleUniform => "×",
        }
    }
}

/// 依相機距離維持 Gizmo 固定畫面大小（對齊 V16 gizmo.ts）。
pub fn gizmo_scale(camera: &Camera, center: Vec3, viewport_h: f32) -> f32 {
    let d = (camera.pos - center).length().max(1.0);
    let world_per_px = (2.0 * d * (camera.fov_deg.to_radians() * 0.5).tan()) / viewport_h.max(1.0);
    world_per_px * 110.0
}

fn ray_sphere(orig: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let oc = orig - center;
    let b = oc.dot(dir);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    if t > 1e-4 {
        Some(t)
    } else {
        let t2 = -b + disc.sqrt();
        (t2 > 1e-4).then_some(t2)
    }
}

/// 射線與線段 `[a, b]` 最短距離小於 `radius` 時回傳射線距離 `t`。
fn ray_capsule(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, radius: f32) -> Option<f32> {
    let u = dir;
    let v = b - a;
    let w = orig - a;
    let uu = u.dot(u);
    let uv = u.dot(v);
    let vv = v.dot(v);
    let uw = u.dot(w);
    let vw = v.dot(w);
    let denom = uu * vv - uv * uv;
    let mut s_n;
    let mut s_d = denom;
    let mut t_n;
    let mut t_d = denom;

    if denom < 1e-7 {
        s_n = 0.0;
        s_d = 1.0;
        t_n = vw;
        t_d = vv;
    } else {
        s_n = uv * vw - vv * uw;
        t_n = uu * vw - uv * uw;
        if s_n < 0.0 {
            s_n = 0.0;
            t_n = vw;
            t_d = vv;
        }
    }
    if t_n < 0.0 {
        t_n = 0.0;
        if -uw < 0.0 {
            s_n = 0.0;
        } else {
            s_n = -uw;
            s_d = uu;
        }
    } else if t_n > t_d {
        t_n = t_d;
        if (-uw + uv) < 0.0 {
            s_n = 0.0;
        } else {
            s_n = -uw + uv;
            s_d = uu;
        }
    }
    let sc = if s_n.abs() < 1e-7 { 0.0 } else { (s_n / s_d).max(0.0) };
    let tc = if t_n.abs() < 1e-7 { 0.0 } else { (t_n / t_d).clamp(0.0, 1.0) };
    let dp = w + u * sc - v * tc;
    if dp.length_squared() <= radius * radius && sc > 1e-4 {
        Some(sc)
    } else {
        None
    }
}

fn ray_plane_quad(orig: Vec3, dir: Vec3, axis: u8, off: f32, half: f32) -> Option<f32> {
    let n = AXIS_DIRS[axis as usize];
    let denom = dir.dot(n);
    if denom.abs() < 1e-4 {
        return None;
    }
    let t = -orig.dot(n) / denom;
    if t <= 1e-4 {
        return None;
    }
    let p = orig + dir * t;
    let u = ((axis + 1) % 3) as usize;
    let v = ((axis + 2) % 3) as usize;
    if (p[u] - off).abs() <= half && (p[v] - off).abs() <= half {
        Some(t)
    } else {
        None
    }
}

fn ray_rot_arc(orig: Vec3, dir: Vec3, axis: u8, radius: f32, tube_r: f32, full_circle: bool) -> Option<f32> {
    let n = AXIS_DIRS[axis as usize];
    let denom = dir.dot(n);
    let mut best: Option<f32> = None;

    if denom.abs() > 1e-4 {
        let t = -orig.dot(n) / denom;
        if t > 1e-4 {
            let p = orig + dir * t;
            let u = p[((axis + 1) % 3) as usize];
            let v = p[((axis + 2) % 3) as usize];
            let r = (u * u + v * v).sqrt();
            if (r - radius).abs() <= tube_r && (full_circle || (u >= -tube_r && v >= -tube_r)) {
                best = Some(t);
            }
        }
    }

    // 45° 處的控制球鈕
    let u_dir = AXIS_DIRS[((axis + 1) % 3) as usize];
    let v_dir = AXIS_DIRS[((axis + 2) % 3) as usize];
    let k = std::f32::consts::FRAC_1_SQRT_2 * radius;
    let knob_pos = u_dir * k + v_dir * k;
    if let Some(tk) = ray_sphere(orig, dir, knob_pos, tube_r * 1.25) {
        best = Some(best.map_or(tk, |b| b.min(tk)));
    }
    best
}

pub fn pick_gizmo(
    orig: Vec3,
    dir: Vec3,
    center: Vec3,
    scale: f32,
    mode: GizmoMode,
) -> Option<GizmoHandle> {
    if scale <= 1e-5 {
        return None;
    }
    let lorig = (orig - center) / scale;
    let ldir = dir.normalize_or(Vec3::NEG_Z);

    let mut hits: Vec<(u8, f32, GizmoHandle)> = Vec::new();

    let has_move = matches!(mode, GizmoMode::Combined | GizmoMode::Move);
    let has_rot = matches!(mode, GizmoMode::Combined | GizmoMode::Rotate);
    let has_scale = matches!(mode, GizmoMode::Scale);

    if has_scale {
        if let Some(t) = ray_sphere(lorig, ldir, Vec3::ZERO, 0.14) {
            hits.push((0, t, GizmoHandle::ScaleUniform));
        }
        for a in 0..3u8 {
            let ax = AXIS_DIRS[a as usize];
            if let Some(t) = ray_capsule(lorig, ldir, ax * 0.18, ax * 1.12, 0.11) {
                hits.push((0, t, GizmoHandle::Scale(a)));
            }
        }
    }

    if has_move || has_rot {
        // 中心球比畫出來的大一些，好點；軸箭頭從 0.18 才開始，不會蓋掉它
        if let Some(t) = ray_sphere(lorig, ldir, Vec3::ZERO, 0.12) {
            hits.push((0, t, GizmoHandle::Pivot));
        }
    }

    if has_move {
        for a in 0..3u8 {
            let ax = AXIS_DIRS[a as usize];
            if let Some(t) = ray_capsule(lorig, ldir, ax * 0.18, ax * 1.16, 0.11) {
                hits.push((0, t, GizmoHandle::Move(a)));
            }
            if let Some(t) = ray_plane_quad(lorig, ldir, a, 0.34, 0.12) {
                hits.push((1, t, GizmoHandle::Plane(a)));
            }
        }
    }

    if has_rot {
        let full = mode == GizmoMode::Rotate;
        for a in 0..3u8 {
            if let Some(t) = ray_rot_arc(lorig, ldir, a, 0.74, 0.11, full) {
                hits.push((2, t, GizmoHandle::Rotate(a)));
            }
        }
    }

    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    hits.first().map(|h| h.2)
}

/// 計算射線最接近軸線 `(pivot + t * axis_dir)` 的參數 `t`。
pub fn gizmo_line_param(orig: Vec3, dir: Vec3, pivot: Vec3, axis_dir: Vec3) -> Option<f32> {
    let a = axis_dir.normalize_or(Vec3::Z);
    let d = dir.normalize_or(Vec3::NEG_Z);
    let w = pivot - orig;
    let b = a.dot(d);
    let dd = a.dot(w);
    let e = d.dot(w);
    let denom = 1.0 - b * b;
    if denom < 1e-6 {
        return None;
    }
    Some((b * e - dd) / denom)
}

/// 計算射線與過 `pivot`、法向為 `normal` 平面的交點。
pub fn gizmo_plane_point(orig: Vec3, dir: Vec3, pivot: Vec3, normal: Vec3) -> Option<Vec3> {
    let n = normal.normalize_or(Vec3::Z);
    let denom = dir.dot(n);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = (pivot - orig).dot(n) / denom;
    (t > 1e-4).then(|| orig + dir * t)
}

/// 計算射線在旋轉平面上的極角（度）。
pub fn gizmo_angle_deg(orig: Vec3, dir: Vec3, pivot: Vec3, axis: u8, cam_pos: Vec3) -> Option<f32> {
    let n = AXIS_DIRS[axis as usize];
    let denom = dir.dot(n);
    let p = if denom.abs() < 1e-4 {
        let dist = (cam_pos - pivot).length().max(1.0);
        orig + dir * dist
    } else {
        let t = (pivot - orig).dot(n) / denom;
        orig + dir * t
    };
    let u = AXIS_DIRS[((axis + 1) % 3) as usize];
    let v = AXIS_DIRS[((axis + 2) % 3) as usize];
    let rel = p - pivot;
    Some(rel.dot(v).atan2(rel.dot(u)).to_degrees())
}

pub fn wrap_angle_delta_deg(mut deg: f64) -> f64 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg < -180.0 {
        deg += 360.0;
    }
    deg
}

pub fn gizmo_tip_local(handle: GizmoHandle) -> Vec3 {
    match handle {
        GizmoHandle::Move(a) | GizmoHandle::Scale(a) => AXIS_DIRS[a as usize] * 1.22,
        GizmoHandle::Rotate(a) => {
            let u = AXIS_DIRS[((a + 1) % 3) as usize];
            let v = AXIS_DIRS[((a + 2) % 3) as usize];
            (u + v) * 0.56
        }
        GizmoHandle::Plane(a) => {
            let u = AXIS_DIRS[((a + 1) % 3) as usize];
            let v = AXIS_DIRS[((a + 2) % 3) as usize];
            (u + v) * 0.42
        }
        GizmoHandle::ScaleUniform => Vec3::new(0.18, 0.18, 0.18),
        GizmoHandle::Pivot => Vec3::new(0.12, 0.12, 0.12),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizmo_pick_move_rotate_scale() {
        let cam = Camera::default();
        let center = Vec3::new(100.0, 100.0, 10.0);
        let scale = gizmo_scale(&cam, center, 800.0);

        // 對準 Z 軸箭頭頂端射線
        let z_tip = center + Vec3::Z * (scale * 0.85);
        let dir_z = (z_tip - cam.pos).normalize();
        assert_eq!(pick_gizmo(cam.pos, dir_z, center, scale, GizmoMode::Combined), Some(GizmoHandle::Move(2)));
        assert_eq!(pick_gizmo(cam.pos, dir_z, center, scale, GizmoMode::Scale), Some(GizmoHandle::Scale(2)));

        // 對準中心等比縮放方塊
        let dir_c = (center - cam.pos).normalize();
        assert_eq!(pick_gizmo(cam.pos, dir_c, center, scale, GizmoMode::Scale), Some(GizmoHandle::ScaleUniform));

        // 對準中心球（移動／旋轉模式）：改變旋轉中心
        assert_eq!(pick_gizmo(cam.pos, dir_c, center, scale, GizmoMode::Combined), Some(GizmoHandle::Pivot));

        // 對準 Z 軸旋轉鈕 (45° XY 象限)
        let knob = center + Vec3::new(1.0, 1.0, 0.0).normalize() * (scale * 0.74);
        let dir_k = (knob - cam.pos).normalize();
        assert_eq!(pick_gizmo(cam.pos, dir_k, center, scale, GizmoMode::Rotate), Some(GizmoHandle::Rotate(2)));
    }
}
