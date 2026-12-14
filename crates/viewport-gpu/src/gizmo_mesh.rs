//! L5 GPU Gizmo 單位幾何建構器（箭頭、縮放方塊桿、平面方塊、旋轉圓弧、球鈕）。
use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
use viewport::gizmo::{GizmoHandle, GizmoMode};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GizmoVertex {
    pub pos: [f32; 3],
    pub norm: [f32; 3],
}

pub struct GpuSubMesh {
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuSubMesh {
    fn upload(device: &wgpu::Device, label: &str, verts: &[GizmoVertex], indices: &[u32]) -> Self {
        Self {
            vertex_buf: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(verts),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            index_buf: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: indices.len() as u32,
        }
    }
}

pub struct GizmoMeshSet {
    pub arrow: GpuSubMesh,
    pub scale_arm: GpuSubMesh,
    pub arc_quarter: GpuSubMesh,
    pub arc_full: GpuSubMesh,
    pub sphere: GpuSubMesh,
    pub cube: GpuSubMesh,
    pub plane_quad: GpuSubMesh,
}

#[derive(Clone, Copy)]
pub enum GizmoMeshKind {
    Arrow,
    ScaleArm,
    ArcQuarter,
    ArcFull,
    Sphere,
    Cube,
    PlaneQuad,
}

pub struct GizmoDrawCall {
    pub kind: GizmoMeshKind,
    pub model: Mat4,
    pub color: [f32; 3],
    pub opacity: f32,
    pub highlighted: bool,
}

pub const AXIS_COLORS: [[f32; 3]; 3] = [
    [0.910, 0.251, 0.173], // X 紅 #e8402c
    [0.184, 0.682, 0.247], // Y 綠 #2fae3f
    [0.184, 0.435, 0.878], // Z 藍 #2f6fe0
];

fn axis_rot_from_z(axis: u8) -> Mat4 {
    match axis {
        0 => Mat4::from_rotation_y(FRAC_PI_2),
        1 => Mat4::from_rotation_x(-FRAC_PI_2),
        _ => Mat4::IDENTITY,
    }
}

/// 依軸向取得旋轉圓弧基底（預設弧線位於局部 XY 平面 +X..+Y，繞 +Z 軸）：
/// axis=0（繞 X）：局部 X→Y、局部 Y→Z、局部 Z→X
/// axis=1（繞 Y）：局部 X→Z、局部 Y→X、局部 Z→Y
/// axis=2（繞 Z）：局部 X→X、局部 Y→Y、局部 Z→Z
fn rot_basis_for_axis(axis: u8) -> Mat4 {
    match axis {
        0 => Mat4::from_cols(
            Vec3::Y.extend(0.0),
            Vec3::Z.extend(0.0),
            Vec3::X.extend(0.0),
            glam::Vec4::W,
        ),
        1 => Mat4::from_cols(
            Vec3::Z.extend(0.0),
            Vec3::X.extend(0.0),
            Vec3::Y.extend(0.0),
            glam::Vec4::W,
        ),
        _ => Mat4::IDENTITY,
    }
}

pub fn build_gizmo_draw_calls(
    mode: GizmoMode,
    center: Vec3,
    scale: f32,
    hover: Option<GizmoHandle>,
    active: Option<GizmoHandle>,
) -> Vec<GizmoDrawCall> {
    let mut calls = Vec::new();
    let root = Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::IDENTITY, center);
    let is_hi = |h: GizmoHandle| active == Some(h) || (active.is_none() && hover == Some(h));

    let has_move = matches!(mode, GizmoMode::Combined | GizmoMode::Move);
    let has_rot = matches!(mode, GizmoMode::Combined | GizmoMode::Rotate);
    let has_scale = matches!(mode, GizmoMode::Scale);

    // 中心球 / 中心等比縮放方塊
    if has_scale {
        let hi = is_hi(GizmoHandle::ScaleUniform);
        calls.push(GizmoDrawCall {
            kind: GizmoMeshKind::Cube,
            model: root * Mat4::from_scale(Vec3::splat(0.16)),
            color: [0.95, 0.96, 0.98],
            opacity: 1.0,
            highlighted: hi,
        });
    } else {
        calls.push(GizmoDrawCall {
            kind: GizmoMeshKind::Sphere,
            model: root * Mat4::from_scale(Vec3::splat(0.075)),
            color: [0.97, 0.98, 1.0],
            opacity: 1.0,
            highlighted: is_hi(GizmoHandle::Pivot),
        });
    }

    if has_move {
        for a in 0..3u8 {
            calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::Arrow,
                model: root * axis_rot_from_z(a),
                color: AXIS_COLORS[a as usize],
                opacity: 1.0,
                highlighted: is_hi(GizmoHandle::Move(a)),
            });
        }
    }

    if has_scale {
        for a in 0..3u8 {
            calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::ScaleArm,
                model: root * axis_rot_from_z(a),
                color: AXIS_COLORS[a as usize],
                opacity: 1.0,
                highlighted: is_hi(GizmoHandle::Scale(a)),
            });
        }
    }

    if has_rot {
        let full = mode == GizmoMode::Rotate;
        for a in 0..3u8 {
            let basis = rot_basis_for_axis(a);
            let hi = is_hi(GizmoHandle::Rotate(a));
            calls.push(GizmoDrawCall {
                kind: if full { GizmoMeshKind::ArcFull } else { GizmoMeshKind::ArcQuarter },
                model: root * basis,
                color: AXIS_COLORS[a as usize],
                opacity: 0.95,
                highlighted: hi,
            });
            let r = 0.74;
            let k = r * FRAC_PI_4.cos();
            calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::Sphere,
                model: root * basis * Mat4::from_translation(Vec3::new(k, k, 0.0)) * Mat4::from_scale(Vec3::splat(0.060)),
                color: AXIS_COLORS[a as usize],
                opacity: 1.0,
                highlighted: hi,
            });
        }
    }

    // 平面方塊放在最後（半透明繪製）
    if has_move {
        for a in 0..3u8 {
            calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::PlaneQuad,
                model: root * rot_basis_for_axis(a),
                color: AXIS_COLORS[a as usize],
                opacity: 0.48,
                highlighted: is_hi(GizmoHandle::Plane(a)),
            });
        }
    }

    calls
}

fn push_cylinder(verts: &mut Vec<GizmoVertex>, idx: &mut Vec<u32>, r: f32, z0: f32, z1: f32, segs: u32) {
    let base = verts.len() as u32;
    for i in 0..=segs {
        let ang = (i as f32 / segs as f32) * TAU;
        let (s, c) = ang.sin_cos();
        verts.push(GizmoVertex { pos: [r * c, r * s, z0], norm: [c, s, 0.0] });
        verts.push(GizmoVertex { pos: [r * c, r * s, z1], norm: [c, s, 0.0] });
    }
    for i in 0..segs {
        let k = base + i * 2;
        idx.extend_from_slice(&[k, k + 2, k + 3, k, k + 3, k + 1]);
    }
}

fn push_cone(verts: &mut Vec<GizmoVertex>, idx: &mut Vec<u32>, r: f32, z0: f32, z1: f32, segs: u32) {
    let base = verts.len() as u32;
    let h = z1 - z0;
    let slope = r / h.max(1e-4);
    for i in 0..segs {
        let a0 = (i as f32 / segs as f32) * TAU;
        let a1 = ((i + 1) as f32 / segs as f32) * TAU;
        let am = 0.5 * (a0 + a1);
        let n0 = Vec3::new(a0.cos(), a0.sin(), slope).normalize();
        let n1 = Vec3::new(a1.cos(), a1.sin(), slope).normalize();
        let nm = Vec3::new(am.cos(), am.sin(), slope).normalize();
        let b = base + i * 3;
        verts.push(GizmoVertex { pos: [r * a0.cos(), r * a0.sin(), z0], norm: n0.to_array() });
        verts.push(GizmoVertex { pos: [r * a1.cos(), r * a1.sin(), z0], norm: n1.to_array() });
        verts.push(GizmoVertex { pos: [0.0, 0.0, z1], norm: nm.to_array() });
        idx.extend_from_slice(&[b, b + 1, b + 2]);
    }
    // 底蓋
    let cap_center = verts.len() as u32;
    verts.push(GizmoVertex { pos: [0.0, 0.0, z0], norm: [0.0, 0.0, -1.0] });
    let ring_start = verts.len() as u32;
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * TAU;
        verts.push(GizmoVertex { pos: [r * a.cos(), r * a.sin(), z0], norm: [0.0, 0.0, -1.0] });
    }
    for i in 0..segs {
        idx.extend_from_slice(&[cap_center, ring_start + i + 1, ring_start + i]);
    }
}

fn push_box(verts: &mut Vec<GizmoVertex>, idx: &mut Vec<u32>, center: Vec3, half: f32) {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([1.0, 0.0, 0.0], [[1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0], [1.0, -1.0, 1.0]]),
        ([-1.0, 0.0, 0.0], [[-1.0, 1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0]]),
        ([0.0, 1.0, 0.0], [[1.0, 1.0, -1.0], [-1.0, 1.0, -1.0], [-1.0, 1.0, 1.0], [1.0, 1.0, 1.0]]),
        ([0.0, -1.0, 0.0], [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]]),
        ([0.0, 0.0, 1.0], [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]]),
        ([0.0, 0.0, -1.0], [[-1.0, 1.0, -1.0], [1.0, 1.0, -1.0], [1.0, -1.0, -1.0], [-1.0, -1.0, -1.0]]),
    ];
    for (n, corners) in faces {
        let base = verts.len() as u32;
        for c in corners {
            verts.push(GizmoVertex {
                pos: [center.x + c[0] * half, center.y + c[1] * half, center.z + c[2] * half],
                norm: n,
            });
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

fn build_torus_arc(device: &wgpu::Device, label: &str, major_r: f32, minor_r: f32, arc_rad: f32, segs: u32, tube_segs: u32) -> GpuSubMesh {
    let mut verts = Vec::new();
    let mut idx = Vec::new();
    for i in 0..=segs {
        let u = (i as f32 / segs as f32) * arc_rad;
        let (su, cu) = u.sin_cos();
        let ring_center = Vec3::new(major_r * cu, major_r * su, 0.0);
        let radial = Vec3::new(cu, su, 0.0);
        for j in 0..=tube_segs {
            let v = (j as f32 / tube_segs as f32) * TAU;
            let (sv, cv) = v.sin_cos();
            let norm = (radial * cv + Vec3::Z * sv).normalize();
            let pos = ring_center + norm * minor_r;
            verts.push(GizmoVertex { pos: pos.to_array(), norm: norm.to_array() });
        }
    }
    let stride = tube_segs + 1;
    for i in 0..segs {
        for j in 0..tube_segs {
            let a = i * stride + j;
            let b = (i + 1) * stride + j;
            idx.extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
        }
    }
    GpuSubMesh::upload(device, label, &verts, &idx)
}

fn build_sphere(device: &wgpu::Device) -> GpuSubMesh {
    let mut verts = Vec::new();
    let mut idx = Vec::new();
    let rings = 12u32;
    let slices = 20u32;
    for r in 0..=rings {
        let phi = (r as f32 / rings as f32) * std::f32::consts::PI;
        let (sp, cp) = phi.sin_cos();
        for s in 0..=slices {
            let th = (s as f32 / slices as f32) * TAU;
            let (st, ct) = th.sin_cos();
            let n = [sp * ct, sp * st, cp];
            verts.push(GizmoVertex { pos: n, norm: n });
        }
    }
    let stride = slices + 1;
    for r in 0..rings {
        for s in 0..slices {
            let a = r * stride + s;
            let b = (r + 1) * stride + s;
            idx.extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
        }
    }
    GpuSubMesh::upload(device, "d123_gizmo_sphere", &verts, &idx)
}

impl GizmoMeshSet {
    pub fn new(device: &wgpu::Device) -> Self {
        let mut arrow_v = Vec::new();
        let mut arrow_i = Vec::new();
        push_cylinder(&mut arrow_v, &mut arrow_i, 0.018, 0.18, 0.92, 14);
        push_cone(&mut arrow_v, &mut arrow_i, 0.070, 0.92, 1.16, 20);
        let arrow = GpuSubMesh::upload(device, "d123_gizmo_arrow", &arrow_v, &arrow_i);

        let mut scale_v = Vec::new();
        let mut scale_i = Vec::new();
        push_cylinder(&mut scale_v, &mut scale_i, 0.018, 0.18, 0.94, 14);
        push_box(&mut scale_v, &mut scale_i, Vec3::new(0.0, 0.0, 1.02), 0.072);
        let scale_arm = GpuSubMesh::upload(device, "d123_gizmo_scale_arm", &scale_v, &scale_i);

        let mut cube_v = Vec::new();
        let mut cube_i = Vec::new();
        push_box(&mut cube_v, &mut cube_i, Vec3::ZERO, 0.5);
        let cube = GpuSubMesh::upload(device, "d123_gizmo_cube", &cube_v, &cube_i);

        let arc_quarter = build_torus_arc(device, "d123_gizmo_arc_q", 0.74, 0.015, FRAC_PI_2, 28, 10);
        let arc_full = build_torus_arc(device, "d123_gizmo_arc_f", 0.74, 0.015, TAU, 56, 10);
        let sphere = build_sphere(device);

        let q0 = 0.25f32;
        let q1 = 0.43f32;
        let plane_v = [
            GizmoVertex { pos: [q0, q0, 0.0], norm: [0.0, 0.0, 1.0] },
            GizmoVertex { pos: [q1, q0, 0.0], norm: [0.0, 0.0, 1.0] },
            GizmoVertex { pos: [q1, q1, 0.0], norm: [0.0, 0.0, 1.0] },
            GizmoVertex { pos: [q0, q1, 0.0], norm: [0.0, 0.0, 1.0] },
        ];
        let plane_i = [0u32, 1, 2, 0, 2, 3];
        let plane_quad = GpuSubMesh::upload(device, "d123_gizmo_plane", &plane_v, &plane_i);

        Self {
            arrow,
            scale_arm,
            arc_quarter,
            arc_full,
            sphere,
            cube,
            plane_quad,
        }
    }

    pub fn get(&self, kind: GizmoMeshKind) -> &GpuSubMesh {
        match kind {
            GizmoMeshKind::Arrow => &self.arrow,
            GizmoMeshKind::ScaleArm => &self.scale_arm,
            GizmoMeshKind::ArcQuarter => &self.arc_quarter,
            GizmoMeshKind::ArcFull => &self.arc_full,
            GizmoMeshKind::Sphere => &self.sphere,
            GizmoMeshKind::Cube => &self.cube,
            GizmoMeshKind::PlaneQuad => &self.plane_quad,
        }
    }
}
