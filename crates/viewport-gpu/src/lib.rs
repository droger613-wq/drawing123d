//! L5 純 wgpu 3D 渲染器：離屏 4× MSAA＋Depth32 管線、選取高亮輪廓 Pass、材質著色、3D Gizmo 與無限毫米格線。
mod gizmo_mesh;

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use geom::material::{effective_color, material_preset, parse_hex_color as geom_parse_hex};
use geom::{CustomMaterial, DisplayMesh, MaterialSpec};
use gizmo_mesh::{build_gizmo_draw_calls, GizmoDrawCall, GizmoMeshKind, GizmoMeshSet, GizmoVertex};
pub use gizmo_mesh::AXIS_COLORS;
use glam::{Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use viewport::gizmo::{GizmoHandle, GizmoMode};
use viewport::{Camera, DisplayMode};

pub const MSAA_SAMPLES: u32 = 4;
const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// 查詢配接器是否同時支援離屏色彩與深度格式的 4× MSAA；不支援時自動降級為 1×（WebGL2 相容）。
pub fn supported_sample_count(adapter: &wgpu::Adapter) -> u32 {
    let color_ok = adapter
        .get_texture_format_features(OFFSCREEN_FORMAT)
        .flags
        .sample_count_supported(MSAA_SAMPLES);
    let depth_ok = adapter
        .get_texture_format_features(wgpu::TextureFormat::Depth32Float)
        .flags
        .sample_count_supported(MSAA_SAMPLES);
    if color_ok && depth_ok { MSAA_SAMPLES } else { 1 }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    flags: [f32; 4], // x = show_grid, y = w, z = h, w = has_selection
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceUniform {
    model: [[f32; 4]; 4],
    normal_mat: [[f32; 4]; 4],
    color_sel: [f32; 4],
    mat_params: [f32; 4],
    mat_extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MeshVertex {
    pos: [f32; 3],
    norm: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FlatVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ThickLineGpu {
    a: [f32; 3],
    b: [f32; 3],
    width_px: f32,
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PointGpu {
    pos: [f32; 3],
    size_px: f32,
    color: [f32; 4],
}

/// 選取／懸停面的三角形高亮疊加。
#[derive(Clone, Debug)]
pub struct FaceHighlight {
    pub tris: Vec<[f32; 3]>,
    pub color: [f32; 4],
}

/// 2D 草圖封閉區域的半透明填色疊加。
#[derive(Clone, Debug)]
pub struct SketchFillOverlay {
    pub tris: Vec<[f32; 3]>,
    pub color: [f32; 4],
}

/// 螢幕空間抗鋸齒粗線段（用於拓撲邊、草圖線段、尺寸輔助線等）。
#[derive(Clone, Copy, Debug)]
pub struct ThickLineSegment {
    pub a: Vec3,
    pub b: Vec3,
    pub color: [f32; 4],
    pub width_px: f32,
    pub depth_test: bool,
}

/// 螢幕尺寸圓形標記（用於拓撲端點、草圖節點／吸附點等）。
#[derive(Clone, Copy, Debug)]
pub struct PointMarker {
    pub pos: Vec3,
    pub color: [f32; 4],
    pub size_px: f32,
    pub depth_test: bool,
}

/// 特徵深度／角度拖拉方向箭頭。
#[derive(Clone, Copy, Debug)]
pub struct FeatureArrowDraw {
    pub origin: Vec3,
    pub dir: Vec3,
    pub scale: f32,
    pub color: [f32; 3],
    pub hovered: bool,
    /// 世界軸編號（0=X、1=Y、2=Z）；微調邊緣的三支箭頭各帶一軸，
    /// 其他特徵的單支方向箭頭為 `None`。
    pub axis: Option<usize>,
}

#[derive(Clone)]
pub struct RenderInstance {
    pub geom_key: String,
    pub model: Mat4,
    pub color: [f32; 3],
    pub selected: bool,
    pub hovered: bool,
    pub metalness: f32,
    pub roughness: f32,
    pub opacity: f32,
    pub clearcoat: f32,
    pub texture_kind: u8,
}

impl RenderInstance {
    pub fn from_material(
        geom_key: String,
        model: Mat4,
        base_hex: &str,
        mat: Option<&MaterialSpec>,
        custom: Option<&CustomMaterial>,
        selected: bool,
        hovered: bool,
    ) -> Self {
        // 自訂材質（0.29.0）：數值立即渲染，顏色取 base_color 轉 sRGB 顯示值
        // （現行管線 hex/255 直接用，比照之）；貼圖 0.29 不渲染（0.3）。
        if let Some(c) = custom {
            return Self {
                geom_key,
                model,
                color: geom_parse_hex(&c.display_hex()),
                selected,
                hovered,
                metalness: c.metallic.clamp(0.0, 1.0),
                roughness: c.roughness.clamp(0.0, 1.0),
                opacity: c.opacity(),
                clearcoat: c.clearcoat.clamp(0.0, 1.0),
                texture_kind: 0,
            };
        }
        let preset_id = mat.map(|m| m.preset.as_str());
        let overlay = mat.is_some_and(|m| m.overlay);
        let eff_hex = effective_color(preset_id, overlay, base_hex);
        let preset = material_preset(preset_id.unwrap_or("default"));
        Self {
            geom_key,
            model,
            color: geom_parse_hex(&eff_hex),
            selected,
            hovered,
            metalness: preset.metalness,
            roughness: preset.roughness,
            opacity: preset.opacity,
            clearcoat: preset.clearcoat,
            texture_kind: preset.texture as u8,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GizmoDrawState {
    pub visible: bool,
    pub mode: GizmoMode,
    pub center: Vec3,
    pub scale: f32,
    pub hover: Option<GizmoHandle>,
    pub active: Option<GizmoHandle>,
}

pub struct ViewportRenderParams<'a> {
    pub width: u32,
    pub height: u32,
    pub camera: &'a Camera,
    pub mode: DisplayMode,
    pub show_grid: bool,
    pub instances: &'a [RenderInstance],
    pub gizmo: Option<GizmoDrawState>,
    pub face_highlights: &'a [FaceHighlight],
    pub sketch_fills: &'a [SketchFillOverlay],
    pub thick_lines: &'a [ThickLineSegment],
    pub point_markers: &'a [PointMarker],
    pub feature_arrow: &'a [FeatureArrowDraw],
}

struct GpuMeshEntry {
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    index_count: u32,
    edge_buf: Option<wgpu::Buffer>,
    edge_vert_count: u32,
}

struct RenderTargets {
    width: u32,
    height: u32,
    msaa_view: Option<wgpu::TextureView>,
    resolved_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    sel_msaa_view: Option<wgpu::TextureView>,
    sel_resolved_view: wgpu::TextureView,
    blit_bg: wgpu::BindGroup,
}

pub struct GpuViewport {
    sample_count: u32,
    sky_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    trans_mesh_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    mask_occluded_pipeline: wgpu::RenderPipeline,
    mask_visible_pipeline: wgpu::RenderPipeline,
    gizmo_pipeline: wgpu::RenderPipeline,
    gizmo_alpha_pipeline: wgpu::RenderPipeline,
    flat_hi_pipeline: wgpu::RenderPipeline,
    thick_line_depth_pipeline: wgpu::RenderPipeline,
    thick_line_overlay_pipeline: wgpu::RenderPipeline,
    point_depth_pipeline: wgpu::RenderPipeline,
    point_overlay_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    cam_buf: wgpu::Buffer,
    cam_bg: wgpu::BindGroup,
    inst_stride: u32,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    inst_bg: wgpu::BindGroup,
    inst_bgl: wgpu::BindGroupLayout,
    flat_buf: wgpu::Buffer,
    flat_cap: usize,
    thick_buf: wgpu::Buffer,
    thick_cap: usize,
    point_buf: wgpu::Buffer,
    point_cap: usize,
    blit_bgl: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
    gizmo_meshes: GizmoMeshSet,
    targets: Option<RenderTargets>,
    meshes: HashMap<String, GpuMeshEntry>,
}

pub fn parse_hex_color(hex: &str) -> [f32; 3] {
    geom_parse_hex(hex)
}

fn normal_matrix(model: Mat4) -> Mat4 {
    if model.determinant().abs() > 1e-8 {
        model.inverse().transpose()
    } else {
        Mat4::IDENTITY
    }
}

impl GpuViewport {
    pub fn new(device: &wgpu::Device, egui_target_format: wgpu::TextureFormat) -> Self {
        Self::new_with_samples(device, egui_target_format, MSAA_SAMPLES)
    }

    pub fn new_with_samples(device: &wgpu::Device, egui_target_format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let sample_count = if sample_count >= MSAA_SAMPLES { MSAA_SAMPLES } else { 1 };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("d123_viewport_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let cam_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_cam_buf"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cam_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_cam_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<CameraUniform>() as u64),
                },
                count: None,
            }],
        });
        let cam_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_cam_bg"),
            layout: &cam_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: cam_buf.as_entire_binding() }],
        });

        let align = device.limits().min_uniform_buffer_offset_alignment.max(256);
        let inst_stride = (std::mem::size_of::<InstanceUniform>() as u32).div_ceil(align) * align;
        let inst_cap = 96usize;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_inst_buf"),
            size: (inst_stride as usize * inst_cap) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let inst_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_inst_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<InstanceUniform>() as u64),
                },
                count: None,
            }],
        });
        let inst_bg = Self::make_inst_bg(device, &inst_bgl, &inst_buf);

        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_sky_layout"),
            bind_group_layouts: &[Some(&cam_bgl)],
            immediate_size: 0,
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_scene_layout"),
            bind_group_layouts: &[Some(&cam_bgl), Some(&inst_bgl)],
            immediate_size: 0,
        });

        let offscreen_depth = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };

        let mesh_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let gizmo_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GizmoVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_sky_pipeline"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(offscreen_depth.clone()),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mesh_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(offscreen_depth.clone()),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let trans_mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_trans_mesh_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let edge_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_edge_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_edge"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edge"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let mask_occluded_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mask_occluded_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mask"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mask_occluded"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let mask_visible_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mask_visible_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mask"),
                buffers: &[Some(mesh_vb_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mask_visible"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::GREEN,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let gizmo_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gizmo_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gizmo"),
                buffers: &[Some(gizmo_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(offscreen_depth.clone()),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let gizmo_alpha_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gizmo_alpha_pipeline"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gizmo"),
                buffers: &[Some(gizmo_vb_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gizmo"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let flat_hi_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_flat_hi_pipeline"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_flat"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FlatVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                depth_write_enabled: Some(false),
                bias: wgpu::DepthBiasState { constant: -2, slope_scale: -1.5, clamp: 0.0 },
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_flat"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let thick_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ThickLineGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32,
                3 => Float32x4
            ],
        };
        let make_thick_pipeline = |label: &str, depth_compare: wgpu::CompareFunction| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&sky_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_thick_line"),
                    buffers: &[Some(thick_vb_layout.clone())],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_write_enabled: Some(false),
                    depth_compare: Some(depth_compare),
                    ..offscreen_depth.clone()
                }),
                multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_thick_line"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: OFFSCREEN_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let thick_line_depth_pipeline = make_thick_pipeline("d123_thick_line_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let thick_line_overlay_pipeline = make_thick_pipeline("d123_thick_line_overlay_pipeline", wgpu::CompareFunction::Always);

        let point_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PointGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x4],
        };
        let make_point_pipeline = |label: &str, depth_compare: wgpu::CompareFunction| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&sky_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_point"),
                    buffers: &[Some(point_vb_layout.clone())],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_write_enabled: Some(false),
                    depth_compare: Some(depth_compare),
                    ..offscreen_depth.clone()
                }),
                multisample: wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_point"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: OFFSCREEN_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let point_depth_pipeline = make_point_pipeline("d123_point_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let point_overlay_pipeline = make_point_pipeline("d123_point_overlay_pipeline", wgpu::CompareFunction::Always);

        let flat_cap = 256usize;
        let flat_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_flat_buf"),
            size: (std::mem::size_of::<FlatVertex>() * flat_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let thick_cap = 256usize;
        let thick_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_thick_buf"),
            size: (std::mem::size_of::<ThickLineGpu>() * thick_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let point_cap = 128usize;
        let point_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_point_buf"),
            size: (std::mem::size_of::<PointGpu>() * point_cap) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_blit_layout"),
            bind_group_layouts: &[Some(&cam_bgl), Some(&blit_bgl)],
            immediate_size: 0,
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_blit_pipeline"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: egui_target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let gizmo_meshes = GizmoMeshSet::new(device);

        Self {
            sample_count,
            sky_pipeline,
            mesh_pipeline,
            trans_mesh_pipeline,
            edge_pipeline,
            mask_occluded_pipeline,
            mask_visible_pipeline,
            gizmo_pipeline,
            gizmo_alpha_pipeline,
            flat_hi_pipeline,
            thick_line_depth_pipeline,
            thick_line_overlay_pipeline,
            point_depth_pipeline,
            point_overlay_pipeline,
            blit_pipeline,
            cam_buf,
            cam_bg,
            inst_stride,
            inst_buf,
            inst_cap,
            inst_bg,
            inst_bgl,
            flat_buf,
            flat_cap,
            thick_buf,
            thick_cap,
            point_buf,
            point_cap,
            blit_bgl,
            blit_sampler,
            gizmo_meshes,
            targets: None,
            meshes: HashMap::new(),
        }
    }

    fn upload_dyn_vb<T: Pod>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buf: &mut wgpu::Buffer,
        cap: &mut usize,
        label: &str,
        data: &[T],
    ) {
        if data.is_empty() {
            return;
        }
        if data.len() > *cap {
            *cap = data.len().next_power_of_two();
            *buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (std::mem::size_of::<T>() * *cap) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(buf, 0, bytemuck::cast_slice(data));
    }

    fn make_inst_bg(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buf: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_inst_bg"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(std::mem::size_of::<InstanceUniform>() as u64),
                }),
            }],
        })
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) -> &RenderTargets {
        let w = width.max(1);
        let h = height.max(1);
        let recreate = self.targets.as_ref().is_none_or(|t| t.width != w || t.height != h);
        if recreate {
            let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let mk_tex = |label, samples, usage, format| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let msaa_view = (self.sample_count > 1).then(|| {
                mk_tex("d123_msaa_color", self.sample_count, wgpu::TextureUsages::RENDER_ATTACHMENT, OFFSCREEN_FORMAT)
                    .create_view(&Default::default())
            });
            let resolved_tex = mk_tex("d123_resolved_color", 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, OFFSCREEN_FORMAT);
            let depth_tex = mk_tex("d123_depth", self.sample_count, wgpu::TextureUsages::RENDER_ATTACHMENT, wgpu::TextureFormat::Depth32Float);
            let sel_msaa_view = (self.sample_count > 1).then(|| {
                mk_tex("d123_sel_msaa", self.sample_count, wgpu::TextureUsages::RENDER_ATTACHMENT, OFFSCREEN_FORMAT)
                    .create_view(&Default::default())
            });
            let sel_resolved_tex = mk_tex("d123_sel_resolved", 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, OFFSCREEN_FORMAT);

            let resolved_view = resolved_tex.create_view(&Default::default());
            let sel_resolved_view = sel_resolved_tex.create_view(&Default::default());
            let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("d123_blit_bg"),
                layout: &self.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&resolved_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.blit_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&sel_resolved_view) },
                ],
            });
            self.targets = Some(RenderTargets {
                width: w,
                height: h,
                msaa_view,
                resolved_view,
                depth_view: depth_tex.create_view(&Default::default()),
                sel_msaa_view,
                sel_resolved_view,
                blit_bg,
            });
        }
        self.targets.as_ref().unwrap()
    }

    pub fn upload_mesh(&mut self, device: &wgpu::Device, key: &str, dm: &DisplayMesh) {
        if self.meshes.contains_key(key) {
            return;
        }
        let nv = dm.positions.len() / 3;
        if nv == 0 || dm.indices.is_empty() {
            return;
        }
        let mut verts = Vec::with_capacity(nv);
        for i in 0..nv {
            let k = i * 3;
            verts.push(MeshVertex {
                pos: [dm.positions[k], dm.positions[k + 1], dm.positions[k + 2]],
                norm: [dm.normals[k], dm.normals[k + 1], dm.normals[k + 2]],
            });
        }
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("d123_mesh_vb"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("d123_mesh_ib"),
            contents: bytemuck::cast_slice(&dm.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let edge_vert_count = (dm.edges.len() / 3) as u32;
        let edge_buf = (!dm.edges.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("d123_edge_vb"),
                contents: bytemuck::cast_slice(&dm.edges),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        self.meshes.insert(
            key.to_owned(),
            GpuMeshEntry { vertex_buf, index_buf, index_count: dm.indices.len() as u32, edge_buf, edge_vert_count },
        );
    }

    pub fn retain_meshes(&mut self, active_keys: &HashSet<String>) {
        self.meshes.retain(|k, _| active_keys.contains(k));
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
    ) {
        let aspect = params.width.max(1) as f32 / params.height.max(1) as f32;
        let vp = params.camera.view_proj(aspect);
        let any_selected = params.instances.iter().any(|i| i.selected && self.meshes.contains_key(&i.geom_key));
        let cam_u = CameraUniform {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cam_pos: [params.camera.pos.x, params.camera.pos.y, params.camera.pos.z, 1.0],
            flags: [
                if params.show_grid { 1.0 } else { 0.0 },
                params.width.max(1) as f32,
                params.height.max(1) as f32,
                if any_selected { 1.0 } else { 0.0 },
            ],
        };
        queue.write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&cam_u));

        let mut gizmo_calls = match params.gizmo {
            Some(g) if g.visible => build_gizmo_draw_calls(g.mode, g.center, g.scale, g.hover, g.active),
            _ => Vec::new(),
        };
        for (i, fa) in params.feature_arrow.iter().enumerate() {
            let rot = Quat::from_rotation_arc(Vec3::Z, fa.dir.normalize_or(Vec3::Z));
            let s = fa.scale.max(1.0);
            gizmo_calls.push(GizmoDrawCall {
                kind: GizmoMeshKind::Arrow,
                model: Mat4::from_scale_rotation_translation(Vec3::splat(s), rot, fa.origin),
                color: fa.color,
                opacity: 1.0,
                highlighted: fa.hovered,
            });
            // 中心球只畫第一支（微調三支箭頭共用同一個起點）
            if i == 0 {
                gizmo_calls.push(GizmoDrawCall {
                    kind: GizmoMeshKind::Sphere,
                    model: Mat4::from_scale_rotation_translation(Vec3::splat(s * 0.075), Quat::IDENTITY, fa.origin),
                    color: [0.97, 0.98, 1.0],
                    opacity: 1.0,
                    highlighted: fa.hovered,
                });
            }
        }

        // 上傳動態疊加幾何（面高亮／草圖填色、粗線段、端點標記）
        let mut flat_verts: Vec<FlatVertex> = Vec::new();
        for fh in params.face_highlights {
            for &p in &fh.tris {
                flat_verts.push(FlatVertex { pos: p, color: fh.color });
            }
        }
        for sf in params.sketch_fills {
            for &p in &sf.tris {
                flat_verts.push(FlatVertex { pos: p, color: sf.color });
            }
        }
        Self::upload_dyn_vb(device, queue, &mut self.flat_buf, &mut self.flat_cap, "d123_flat_buf", &flat_verts);

        let mut thick_depth = Vec::new();
        let mut thick_overlay = Vec::new();
        for l in params.thick_lines {
            let g = ThickLineGpu {
                a: l.a.to_array(),
                b: l.b.to_array(),
                width_px: l.width_px,
                color: l.color,
            };
            if l.depth_test {
                thick_depth.push(g);
            } else {
                thick_overlay.push(g);
            }
        }
        let depth_line_count = thick_depth.len() as u32;
        let overlay_line_count = thick_overlay.len() as u32;
        let mut all_thick = thick_depth;
        all_thick.extend(thick_overlay);
        Self::upload_dyn_vb(device, queue, &mut self.thick_buf, &mut self.thick_cap, "d123_thick_buf", &all_thick);

        let mut pts_depth = Vec::new();
        let mut pts_overlay = Vec::new();
        for p in params.point_markers {
            let g = PointGpu {
                pos: p.pos.to_array(),
                size_px: p.size_px,
                color: p.color,
            };
            if p.depth_test {
                pts_depth.push(g);
            } else {
                pts_overlay.push(g);
            }
        }
        let depth_pt_count = pts_depth.len() as u32;
        let overlay_pt_count = pts_overlay.len() as u32;
        let mut all_pts = pts_depth;
        all_pts.extend(pts_overlay);
        Self::upload_dyn_vb(device, queue, &mut self.point_buf, &mut self.point_cap, "d123_point_buf", &all_pts);
        let total_uniforms = params.instances.len() + gizmo_calls.len();
        if total_uniforms > self.inst_cap {
            self.inst_cap = total_uniforms.next_power_of_two();
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("d123_inst_buf"),
                size: (self.inst_stride as usize * self.inst_cap) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.inst_bg = Self::make_inst_bg(device, &self.inst_bgl, &self.inst_buf);
        }

        if total_uniforms > 0 {
            let stride = self.inst_stride as usize;
            let mut staging = vec![0u8; stride * total_uniforms];
            for (i, inst) in params.instances.iter().enumerate() {
                let nmat = normal_matrix(inst.model);
                let u = InstanceUniform {
                    model: inst.model.to_cols_array_2d(),
                    normal_mat: nmat.to_cols_array_2d(),
                    color_sel: [inst.color[0], inst.color[1], inst.color[2], if inst.selected { 1.0 } else { 0.0 }],
                    mat_params: [inst.metalness, inst.roughness, inst.opacity, inst.clearcoat],
                    mat_extra: [inst.texture_kind as f32, if inst.hovered { 1.0 } else { 0.0 }, 0.0, 0.0],
                };
                let b = bytemuck::bytes_of(&u);
                staging[i * stride..i * stride + b.len()].copy_from_slice(b);
            }
            for (gi, g) in gizmo_calls.iter().enumerate() {
                let idx = params.instances.len() + gi;
                let nmat = normal_matrix(g.model);
                let u = InstanceUniform {
                    model: g.model.to_cols_array_2d(),
                    normal_mat: nmat.to_cols_array_2d(),
                    color_sel: [g.color[0], g.color[1], g.color[2], g.opacity],
                    mat_params: [0.0, 0.4, g.opacity, 0.0],
                    mat_extra: [0.0, if g.highlighted { 1.0 } else { 0.0 }, 0.0, 0.0],
                };
                let b = bytemuck::bytes_of(&u);
                staging[idx * stride..idx * stride + b.len()].copy_from_slice(b);
            }
            queue.write_buffer(&self.inst_buf, 0, &staging);
        }

        let _ = self.ensure_targets(device, params.width, params.height);
        let targets = self.targets.as_ref().unwrap();
        let has_pass3 = !gizmo_calls.is_empty() || overlay_line_count > 0 || overlay_pt_count > 0;

        // Pass 1: 背景、格線、不透明與透明實體、邊線、面高亮與深度測試草圖線／點
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_offscreen_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                    resolve_target: if targets.msaa_view.is_some() && !has_pass3 { Some(&targets.resolved_view) } else { None },
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.93, g: 0.95, b: 0.97, a: 1.0 }),
                        store: if targets.msaa_view.is_none() || has_pass3 { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: if any_selected { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.draw(0..3, 0..1);

            if params.mode != DisplayMode::Wire {
                // 不透明實體先畫
                rpass.set_pipeline(&self.mesh_pipeline);
                rpass.set_bind_group(0, &self.cam_bg, &[]);
                let mut transparent_idx: Vec<(usize, f32)> = Vec::new();
                for (i, inst) in params.instances.iter().enumerate() {
                    if inst.opacity < 0.99 {
                        let d2 = (params.camera.pos - inst.model.w_axis.truncate()).length_squared();
                        transparent_idx.push((i, d2));
                        continue;
                    }
                    if let Some(m) = self.meshes.get(&inst.geom_key) {
                        let off = (i as u32) * self.inst_stride;
                        rpass.set_bind_group(1, &self.inst_bg, &[off]);
                        rpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                        rpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..m.index_count, 0, 0..1);
                    }
                }
                // 透明玻璃實體由遠到近繪製
                if !transparent_idx.is_empty() {
                    transparent_idx.sort_by(|a, b| b.1.total_cmp(&a.1));
                    rpass.set_pipeline(&self.trans_mesh_pipeline);
                    rpass.set_bind_group(0, &self.cam_bg, &[]);
                    for (i, _) in transparent_idx {
                        let inst = &params.instances[i];
                        if let Some(m) = self.meshes.get(&inst.geom_key) {
                            let off = (i as u32) * self.inst_stride;
                            rpass.set_bind_group(1, &self.inst_bg, &[off]);
                            rpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                            rpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                            rpass.draw_indexed(0..m.index_count, 0, 0..1);
                        }
                    }
                }
            }

            rpass.set_pipeline(&self.edge_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            for (i, inst) in params.instances.iter().enumerate() {
                if params.mode == DisplayMode::Shaded && !inst.selected {
                    continue;
                }
                if let Some(m) = self.meshes.get(&inst.geom_key)
                    && let Some(eb) = &m.edge_buf
                {
                    let off = (i as u32) * self.inst_stride;
                    rpass.set_bind_group(1, &self.inst_bg, &[off]);
                    rpass.set_vertex_buffer(0, eb.slice(..));
                    rpass.draw(0..m.edge_vert_count, 0..1);
                }
            }

            if !flat_verts.is_empty() {
                rpass.set_pipeline(&self.flat_hi_pipeline);
                rpass.set_bind_group(0, &self.cam_bg, &[]);
                rpass.set_vertex_buffer(0, self.flat_buf.slice(..));
                rpass.draw(0..(flat_verts.len() as u32), 0..1);
            }
            if depth_line_count > 0 {
                rpass.set_pipeline(&self.thick_line_depth_pipeline);
                rpass.set_bind_group(0, &self.cam_bg, &[]);
                rpass.set_vertex_buffer(0, self.thick_buf.slice(..));
                rpass.draw(0..6, 0..depth_line_count);
            }
            if depth_pt_count > 0 {
                rpass.set_pipeline(&self.point_depth_pipeline);
                rpass.set_bind_group(0, &self.cam_bg, &[]);
                rpass.set_vertex_buffer(0, self.point_buf.slice(..));
                rpass.draw(0..6, 0..depth_pt_count);
            }
        }

        // Pass 2: 選取高亮輪廓遮罩（對照主 Pass 深度，區分可見邊與被遮蔽邊）
        if any_selected {
            let mut mpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_sel_mask_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.sel_msaa_view.as_ref().unwrap_or(&targets.sel_resolved_view),
                    resolve_target: targets.sel_msaa_view.as_ref().map(|_| &targets.sel_resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: if targets.sel_msaa_view.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            mpass.set_pipeline(&self.mask_occluded_pipeline);
            mpass.set_bind_group(0, &self.cam_bg, &[]);
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.selected
                    && let Some(m) = self.meshes.get(&inst.geom_key)
                {
                    let off = (i as u32) * self.inst_stride;
                    mpass.set_bind_group(1, &self.inst_bg, &[off]);
                    mpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                    mpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    mpass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }
            mpass.set_pipeline(&self.mask_visible_pipeline);
            mpass.set_bind_group(0, &self.cam_bg, &[]);
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.selected
                    && let Some(m) = self.meshes.get(&inst.geom_key)
                {
                    let off = (i as u32) * self.inst_stride;
                    mpass.set_bind_group(1, &self.inst_bg, &[off]);
                    mpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                    mpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    mpass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }
        }

        // Pass 3: 前景疊加線／點與 3D Gizmo／特徵箭頭繪製（清深度並疊加於景深上方）
        if has_pass3 {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_gizmo_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                    resolve_target: targets.msaa_view.as_ref().map(|_| &targets.resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: if targets.msaa_view.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if overlay_line_count > 0 {
                gpass.set_pipeline(&self.thick_line_overlay_pipeline);
                gpass.set_bind_group(0, &self.cam_bg, &[]);
                gpass.set_vertex_buffer(0, self.thick_buf.slice(..));
                gpass.draw(0..6, depth_line_count..(depth_line_count + overlay_line_count));
            }
            if overlay_pt_count > 0 {
                gpass.set_pipeline(&self.point_overlay_pipeline);
                gpass.set_bind_group(0, &self.cam_bg, &[]);
                gpass.set_vertex_buffer(0, self.point_buf.slice(..));
                gpass.draw(0..6, depth_pt_count..(depth_pt_count + overlay_pt_count));
            }
            if !gizmo_calls.is_empty() {
                gpass.set_pipeline(&self.gizmo_pipeline);
                gpass.set_bind_group(0, &self.cam_bg, &[]);
                for (gi, g) in gizmo_calls.iter().enumerate() {
                    if g.opacity < 0.99 {
                        continue;
                    }
                    let sub = self.gizmo_meshes.get(g.kind);
                    let off = ((params.instances.len() + gi) as u32) * self.inst_stride;
                    gpass.set_bind_group(1, &self.inst_bg, &[off]);
                    gpass.set_vertex_buffer(0, sub.vertex_buf.slice(..));
                    gpass.set_index_buffer(sub.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..sub.index_count, 0, 0..1);
                }
                gpass.set_pipeline(&self.gizmo_alpha_pipeline);
                gpass.set_bind_group(0, &self.cam_bg, &[]);
                for (gi, g) in gizmo_calls.iter().enumerate() {
                    if g.opacity >= 0.99 {
                        continue;
                    }
                    let sub = self.gizmo_meshes.get(g.kind);
                    let off = ((params.instances.len() + gi) as u32) * self.inst_stride;
                    gpass.set_bind_group(1, &self.inst_bg, &[off]);
                    gpass.set_vertex_buffer(0, sub.vertex_buf.slice(..));
                    gpass.set_index_buffer(sub.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..sub.index_count, 0, 0..1);
                }
            }
        }
    }

    pub fn paint_blit(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        if let Some(t) = &self.targets {
            render_pass.set_pipeline(&self.blit_pipeline);
            render_pass.set_bind_group(0, &self.cam_bg, &[]);
            render_pass.set_bind_group(1, &t.blit_bg, &[]);
            render_pass.draw(0..3, 0..1);
        }
    }
}
