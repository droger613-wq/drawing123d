//! L5 純 wgpu 3D 渲染器：離屏 4× MSAA＋Depth32 管線、選取高亮輪廓 Pass、材質著色、3D Gizmo 與無限毫米格線。
mod capture;
mod env;
mod gizmo_mesh;
mod passes;
mod pipelines;
mod pipelines_overlay;
mod prepare;
mod resources;
#[cfg(test)]
mod tests;
mod types;

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use geom::material::{effective_color, material_preset, parse_hex_color as geom_parse_hex};
use geom::texture::TextureSlots;
use geom::{CustomMaterial, DisplayMesh, MaterialSpec};
pub use gizmo_mesh::AXIS_COLORS;
use gizmo_mesh::{GizmoDrawCall, GizmoMeshKind, GizmoMeshSet, GizmoVertex, build_gizmo_draw_calls};
use glam::{Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use viewport::gizmo::{GizmoHandle, GizmoMode};
use viewport::{Camera, DisplayMode, RenderBackground, RenderEnvironment};

use env::*;
pub use env::{ENV_SIZE, ENV_MIPS, ENV_SCALE, KEY_LIGHT_DIR, SHADOW_SIZE};
pub use types::*;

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
    if color_ok && depth_ok {
        MSAA_SAMPLES
    } else {
        1
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],              // xyz = 鏡頭, w = 格線的高度
    flags: [f32; 4],                // x = show_grid, y = w, z = h, w = has_selection
    render: [f32; 4],               // x = 渲染預覽 (0/1), y = 曝光, z/w 保留
    light_view_proj: [[f32; 4]; 4], // 陰影方向光（階段 B）
    view_mat: [[f32; 4]; 4],        // SSAO 重建視空間用
    shadow: [f32; 4],               // x = 陰影開, y = SSAO 開, z = 環境序號, w = 地面 z
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceUniform {
    model: [[f32; 4]; 4],
    normal_mat: [[f32; 4]; 4],
    color_sel: [f32; 4],
    mat_params: [f32; 4],
    mat_extra: [f32; 4],
    emissive: [f32; 4],   // rgb = 自訂材質自發光（linear）, a 保留
    tex_params: [f32; 4], // x = triplanar 比例 mm, y = 用 UV (0/1), z = 槽位旗標位元, w = alpha cutoff
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MeshVertex {
    pos: [f32; 3],
    norm: [f32; 3],
    uv: [f32; 2],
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

struct GpuMeshEntry {
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    index_count: u32,
    edge_buf: Option<wgpu::Buffer>,
    edge_vert_count: u32,
    /// 局部座標包圍盒（陰影相機／地面高度估算用）。
    bbox_min: Vec3,
    bbox_max: Vec3,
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
    /// SSAO G-buffer（半解析度）：視空間法向＋深度，及 AO 結果。
    g_normal_view: wgpu::TextureView,
    g_depth_view: wgpu::TextureView,
    ssao_view: wgpu::TextureView,
    ssao_bg: wgpu::BindGroup,
}

pub struct GpuViewport {
    sample_count: u32,
    /// egui 畫面目標格式；截圖合成目標用同一格式，顏色才與畫面一致。
    target_format: wgpu::TextureFormat,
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
    shadow_pipeline: wgpu::RenderPipeline,
    gbuffer_pipeline: wgpu::RenderPipeline,
    ssao_pipeline: wgpu::RenderPipeline,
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
    /// SSAO G-buffer nearest 取樣器（編碼資料不可線性插值）。
    depth_sampler: wgpu::Sampler,
    /// 陰影比較取樣器（textureSampleCompareLevel；depth texture 唯一合法取樣）。
    shadow_sampler: wgpu::Sampler,
    ssao_bgl: wgpu::BindGroupLayout,
    env_tex: wgpu::Texture,
    env_bg: wgpu::BindGroup,
    env_current: Option<RenderEnvironment>,
    shadow_view: wgpu::TextureView,
    /// 材質貼圖（0.3 階段 C）：五槽位 bind group 快取（key 見 RenderInstance）。
    mat_bgl: wgpu::BindGroupLayout,
    mat_sampler: wgpu::Sampler,
    mat_dummy_bg: wgpu::BindGroup,
    mat_cache: HashMap<String, wgpu::BindGroup>,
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

/// `new_with_samples` 分段建立的資源群組：各 helper 回傳一組，
/// 最後在 `new_with_samples` 組成 `Self`（建立順序與拆分前相同）。
struct UniformParts {
    cam_buf: wgpu::Buffer,
    cam_bgl: wgpu::BindGroupLayout,
    cam_bg: wgpu::BindGroup,
    inst_stride: u32,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    inst_bg: wgpu::BindGroup,
    inst_bgl: wgpu::BindGroupLayout,
}

struct LayoutParts {
    sky: wgpu::PipelineLayout,
    scene: wgpu::PipelineLayout,
    env_bgl: wgpu::BindGroupLayout,
    mat_bgl: wgpu::BindGroupLayout,
    mesh: wgpu::PipelineLayout,
    sky_env: wgpu::PipelineLayout,
}

struct ScenePipelines {
    sky: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    trans_mesh: wgpu::RenderPipeline,
    edge: wgpu::RenderPipeline,
    mask_occluded: wgpu::RenderPipeline,
    mask_visible: wgpu::RenderPipeline,
    gizmo: wgpu::RenderPipeline,
    gizmo_alpha: wgpu::RenderPipeline,
}

struct OverlayPipelines {
    flat_hi: wgpu::RenderPipeline,
    thick_depth: wgpu::RenderPipeline,
    thick_overlay: wgpu::RenderPipeline,
    point_depth: wgpu::RenderPipeline,
    point_overlay: wgpu::RenderPipeline,
}

struct PostParts {
    blit_bgl: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
    depth_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    blit_pipeline: wgpu::RenderPipeline,
    ssao_bgl: wgpu::BindGroupLayout,
    ssao_pipeline: wgpu::RenderPipeline,
}

struct PreviewParts {
    shadow_pipeline: wgpu::RenderPipeline,
    gbuffer_pipeline: wgpu::RenderPipeline,
    shadow_view: wgpu::TextureView,
    env_tex: wgpu::Texture,
    env_bg: wgpu::BindGroup,
    mat_sampler: wgpu::Sampler,
    mat_dummy_bg: wgpu::BindGroup,
}

/// `prepare` 一幀的旗標（寫相機 uniform 時一併算好，pass 階段共用）。
struct FrameState {
    any_selected: bool,
    shadow_on: bool,
    ssao_on: bool,
}

/// `prepare` 上傳的疊加幾何數量（pass 階段 draw 範圍用）。
struct OverlayCounts {
    flat: u32,
    depth_line: u32,
    overlay_line: u32,
    depth_pt: u32,
    overlay_pt: u32,
}

impl GpuViewport {
    pub fn new(device: &wgpu::Device, egui_target_format: wgpu::TextureFormat) -> Self {
        Self::new_with_samples(device, egui_target_format, MSAA_SAMPLES)
    }

    pub fn new_with_samples(
        device: &wgpu::Device,
        egui_target_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let sample_count = if sample_count >= MSAA_SAMPLES {
            MSAA_SAMPLES
        } else {
            1
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("d123_viewport_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let uniforms = Self::create_uniforms(device);
        let layouts = Self::create_layouts(device, &uniforms.cam_bgl, &uniforms.inst_bgl);
        let scene = Self::create_scene_pipelines(device, &shader, &layouts, sample_count);
        let overlay = Self::create_overlay_pipelines(device, &shader, &layouts.sky, sample_count);
        let (flat_buf, flat_cap, thick_buf, thick_cap, point_buf, point_cap) =
            Self::create_dyn_buffers(device);
        let post = Self::create_post_parts(device, &shader, &uniforms.cam_bgl, egui_target_format);
        let preview = Self::create_preview_parts(device, &shader, &layouts, &post.shadow_sampler);
        let gizmo_meshes = GizmoMeshSet::new(device);

        Self {
            sample_count,
            target_format: egui_target_format,
            sky_pipeline: scene.sky,
            mesh_pipeline: scene.mesh,
            trans_mesh_pipeline: scene.trans_mesh,
            edge_pipeline: scene.edge,
            mask_occluded_pipeline: scene.mask_occluded,
            mask_visible_pipeline: scene.mask_visible,
            gizmo_pipeline: scene.gizmo,
            gizmo_alpha_pipeline: scene.gizmo_alpha,
            flat_hi_pipeline: overlay.flat_hi,
            thick_line_depth_pipeline: overlay.thick_depth,
            thick_line_overlay_pipeline: overlay.thick_overlay,
            point_depth_pipeline: overlay.point_depth,
            point_overlay_pipeline: overlay.point_overlay,
            blit_pipeline: post.blit_pipeline,
            shadow_pipeline: preview.shadow_pipeline,
            gbuffer_pipeline: preview.gbuffer_pipeline,
            ssao_pipeline: post.ssao_pipeline,
            cam_buf: uniforms.cam_buf,
            cam_bg: uniforms.cam_bg,
            inst_stride: uniforms.inst_stride,
            inst_buf: uniforms.inst_buf,
            inst_cap: uniforms.inst_cap,
            inst_bg: uniforms.inst_bg,
            inst_bgl: uniforms.inst_bgl,
            flat_buf,
            flat_cap,
            thick_buf,
            thick_cap,
            point_buf,
            point_cap,
            blit_bgl: post.blit_bgl,
            blit_sampler: post.blit_sampler,
            depth_sampler: post.depth_sampler,
            shadow_sampler: post.shadow_sampler,
            ssao_bgl: post.ssao_bgl,
            env_tex: preview.env_tex,
            env_bg: preview.env_bg,
            env_current: None,
            shadow_view: preview.shadow_view,
            mat_bgl: layouts.mat_bgl,
            mat_sampler: preview.mat_sampler,
            mat_dummy_bg: preview.mat_dummy_bg,
            mat_cache: HashMap::new(),
            gizmo_meshes,
            targets: None,
            meshes: HashMap::new(),
        }
    }

}
