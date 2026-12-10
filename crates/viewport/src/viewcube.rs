//! L5 純邏輯 3D 視角方塊（ViewCube 投影、26 區面/邊/角拾取與標籤計算）。
use crate::Camera;
use glam::{Mat4, Vec3, Vec4};

#[derive(Clone, Debug)]
pub struct ViewCubeFaceDef {
    pub index: usize,
    pub label: &'static str,
    pub normal: Vec3,
    pub u: Vec3,
    pub v: Vec3,
}

pub const VIEWCUBE_FACES: [ViewCubeFaceDef; 6] = [
    ViewCubeFaceDef { index: 0, label: "右", normal: Vec3::X, u: Vec3::Y, v: Vec3::Z },
    ViewCubeFaceDef { index: 1, label: "左", normal: Vec3::NEG_X, u: Vec3::NEG_Y, v: Vec3::Z },
    ViewCubeFaceDef { index: 2, label: "後", normal: Vec3::Y, u: Vec3::NEG_X, v: Vec3::Z },
    ViewCubeFaceDef { index: 3, label: "前", normal: Vec3::NEG_Y, u: Vec3::X, v: Vec3::Z },
    ViewCubeFaceDef { index: 4, label: "上", normal: Vec3::Z, u: Vec3::X, v: Vec3::Y },
    ViewCubeFaceDef { index: 5, label: "下", normal: Vec3::NEG_Z, u: Vec3::X, v: Vec3::NEG_Y },
];

#[derive(Clone, Debug)]
pub struct ViewCubeFaceProj {
    pub face_index: usize,
    pub label: &'static str,
    pub corners_2d: [[f32; 2]; 4],
    pub center_2d: [f32; 2],
    pub depth: f32,
    pub shade: f32,
}

#[derive(Clone, Debug)]
pub struct ViewCubeHit {
    pub dir: Vec3,
    pub face_index: usize,
    pub hovered_quad_2d: [[f32; 2]; 4],
}

fn mini_cam(camera: &Camera) -> (Vec3, Mat4) {
    let view_dir = (camera.target - camera.pos).normalize_or(Vec3::new(-0.6, 0.8, -0.62).normalize());
    let cam_pos = -view_dir * 4.2;
    let f = view_dir;
    let r = if f.z.abs() > 0.9999 {
        Vec3::X
    } else {
        f.cross(Vec3::Z).normalize_or(Vec3::X)
    };
    let u = r.cross(f);
    let view = Mat4::from_cols(
        Vec4::new(r.x, u.x, -f.x, 0.0),
        Vec4::new(r.y, u.y, -f.y, 0.0),
        Vec4::new(r.z, u.z, -f.z, 0.0),
        Vec4::new(-r.dot(cam_pos), -u.dot(cam_pos), f.dot(cam_pos), 1.0),
    );
    let fov_rad = 30.0f32.to_radians();
    let p_f = 1.0 / (fov_rad * 0.5).tan();
    let near = 0.1f32;
    let far = 20.0f32;
    let nf = 1.0 / (near - far);
    let proj = Mat4::from_cols(
        Vec4::new(p_f, 0.0, 0.0, 0.0),
        Vec4::new(0.0, p_f, 0.0, 0.0),
        Vec4::new(0.0, 0.0, far * nf, -1.0),
        Vec4::new(0.0, 0.0, far * near * nf, 0.0),
    );
    (cam_pos, proj * view)
}

fn project_pt(vp: Mat4, p: Vec3, size_px: f32) -> [f32; 2] {
    let clip = vp * Vec4::new(p.x, p.y, p.z, 1.0);
    let ndc = clip.truncate() / clip.w.max(1e-5);
    [(ndc.x * 0.5 + 0.5) * size_px, (0.5 - ndc.y * 0.5) * size_px]
}

/// 投影 ViewCube 可見面（依深度由遠到近排序）與 XYZ 小羅盤端點 `[origin, +X, +Y, +Z]`。
pub fn project_viewcube(camera: &Camera, size_px: f32) -> (Vec<ViewCubeFaceProj>, [[f32; 2]; 4]) {
    let (cam_pos, vp) = mini_cam(camera);
    let key_light = Vec3::new(0.45, -0.55, 0.72).normalize();
    let mut faces = Vec::new();
    for f in &VIEWCUBE_FACES {
        let face_center = f.normal * 0.5;
        // 背面剔除（以視線方向判定）
        if (cam_pos - face_center).dot(f.normal) <= 0.0 {
            continue;
        }
        let c0 = face_center - f.u * 0.5 - f.v * 0.5;
        let c1 = face_center + f.u * 0.5 - f.v * 0.5;
        let c2 = face_center + f.u * 0.5 + f.v * 0.5;
        let c3 = face_center - f.u * 0.5 + f.v * 0.5;
        let depth = (cam_pos - face_center).length_squared();
        let shade = (0.68 + 0.32 * f.normal.dot(key_light).max(0.0)).clamp(0.55, 1.0);
        faces.push(ViewCubeFaceProj {
            face_index: f.index,
            label: f.label,
            corners_2d: [
                project_pt(vp, c0, size_px),
                project_pt(vp, c1, size_px),
                project_pt(vp, c2, size_px),
                project_pt(vp, c3, size_px),
            ],
            center_2d: project_pt(vp, face_center, size_px),
            depth,
            shade,
        });
    }
    faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));

    let triad_orig = Vec3::new(-0.56, -0.56, -0.56);
    let triad = [
        project_pt(vp, triad_orig, size_px),
        project_pt(vp, triad_orig + Vec3::X * 0.44, size_px),
        project_pt(vp, triad_orig + Vec3::Y * 0.44, size_px),
        project_pt(vp, triad_orig + Vec3::Z * 0.44, size_px),
    ];
    (faces, triad)
}

fn axis_band(val: f32, thresh: f32) -> (i8, f32, f32) {
    if val < -thresh {
        (-1, -0.5, -thresh)
    } else if val > thresh {
        (1, thresh, 0.5)
    } else {
        (0, -thresh, thresh)
    }
}

/// 依點擊／懸停座標在 ViewCube 上進行 26 區（面／邊／角）射線拾取。
pub fn pick_viewcube(
    camera: &Camera,
    local_x: f32,
    local_y: f32,
    size_px: f32,
) -> Option<ViewCubeHit> {
    if local_x < 0.0 || local_y < 0.0 || local_x > size_px || local_y > size_px {
        return None;
    }
    let (cam_pos, vp) = mini_cam(camera);
    let inv = vp.inverse();
    let nx = (local_x / size_px) * 2.0 - 1.0;
    let ny = 1.0 - (local_y / size_px) * 2.0;
    let p0 = inv.project_point3(Vec3::new(nx, ny, 0.0));
    let p1 = inv.project_point3(Vec3::new(nx, ny, 1.0));
    let dir = (p1 - p0).normalize_or(Vec3::NEG_Z);

    let mut best: Option<(f32, &ViewCubeFaceDef, Vec3)> = None;
    for f in &VIEWCUBE_FACES {
        if (cam_pos - f.normal * 0.5).dot(f.normal) <= 0.0 {
            continue;
        }
        let denom = dir.dot(f.normal);
        if denom.abs() < 1e-6 {
            continue;
        }
        let t = (f.normal * 0.5 - p0).dot(f.normal) / denom;
        if t <= 0.0 {
            continue;
        }
        let hit = p0 + dir * t;
        let pu = hit.dot(f.u);
        let pv = hit.dot(f.v);
        if pu.abs() <= 0.5001 && pv.abs() <= 0.5001 && best.is_none_or(|(bt, _, _)| t < bt) {
            best = Some((t, f, hit));
        }
    }

    let (_, face, hit) = best?;
    let thresh = 0.28f32;
    let pu = hit.dot(face.u);
    let pv = hit.dot(face.v);
    let (su, u0, u1) = axis_band(pu, thresh);
    let (sv, v0, v1) = axis_band(pv, thresh);
    let target_dir = (face.normal + face.u * (su as f32) + face.v * (sv as f32)).normalize_or(face.normal);
    let fc = face.normal * 0.5;
    let hovered_quad_2d = [
        project_pt(vp, fc + face.u * u0 + face.v * v0, size_px),
        project_pt(vp, fc + face.u * u1 + face.v * v0, size_px),
        project_pt(vp, fc + face.u * u1 + face.v * v1, size_px),
        project_pt(vp, fc + face.u * u0 + face.v * v1, size_px),
    ];
    Some(ViewCubeHit {
        dir: target_dir,
        face_index: face.index,
        hovered_quad_2d,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewcube_center_pick_hits_visible_face() {
        let cam = Camera::default();
        let (faces, _) = project_viewcube(&cam, 112.0);
        assert_eq!(faces.len(), 3);
        let hit = pick_viewcube(&cam, 56.0, 56.0, 112.0);
        assert!(hit.is_some());
    }
}
