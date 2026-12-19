//! L5 純 wgpu 3D 渲染器：離屏 4× MSAA＋Depth32 管線、選取高亮輪廓 Pass、材質著色、3D Gizmo 與無限毫米格線。
mod gizmo_mesh;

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
    cam_pos: [f32; 4],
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
    /// 自訂材質自發光（linear RGB）；preset 與一般物件為 0。
    pub emissive: [f32; 3],
    /// 貼圖槽位（0.3 階段 C）：key 為快取鍵（材質 id＋貼圖 id 組合），
    /// slots 為已解碼 RGBA；None 表示無貼圖（程序紋理或純色）。
    pub texture_set: Option<Arc<(String, TextureSlots)>>,
    /// triplanar 比例（mm／一張貼圖）。
    pub texture_scale_mm: f32,
    /// 網格有 UV 時以 UV 取樣，否則 triplanar（世界座標）。
    pub use_uv: bool,
    /// alphaMode Mask 的 cutoff（0 = 不 discard）。
    pub alpha_cutoff: f32,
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
                // 內建貼圖 base 已含底色，factor 用白避免雙重染色
                color: if c.builtin_texture.is_some() && c.textures.base_color.is_none() {
                    [1.0, 1.0, 1.0]
                } else {
                    geom_parse_hex(&c.display_hex())
                },
                selected,
                hovered,
                metalness: c.metallic.clamp(0.0, 1.0),
                roughness: c.roughness.clamp(0.0, 1.0),
                opacity: c.opacity(),
                clearcoat: c.clearcoat.clamp(0.0, 1.0),
                texture_kind: 0,
                emissive: c.emissive,
                texture_set: None,
                texture_scale_mm: c.texture_scale_mm,
                use_uv: false,
                alpha_cutoff: match c.alpha_mode {
                    geom::AlphaMode::Mask { cutoff } => cutoff,
                    _ => 0.0,
                },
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
            emissive: [0.0; 3],
            texture_set: None,
            texture_scale_mm: 100.0,
            use_uv: false,
            alpha_cutoff: 0.0,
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
    /// 渲染預覽曝光（ACES 前乘數，預設 1.0）。
    pub exposure: f32,
    /// 渲染預覽程序環境（工作室／戶外／室內，階段 B）。
    pub environment: RenderEnvironment,
    /// 渲染預覽背景設定（實際背景由格線開關衍生，見 RenderBackground::effective）。
    pub background: RenderBackground,
    /// SSAO 開關（只在渲染預覽生效，階段 B）。
    pub ssao: bool,
    pub instances: &'a [RenderInstance],
    pub gizmo: Option<GizmoDrawState>,
    pub face_highlights: &'a [FaceHighlight],
    pub sketch_fills: &'a [SketchFillOverlay],
    pub thick_lines: &'a [ThickLineSegment],
    pub point_markers: &'a [PointMarker],
    pub feature_arrow: &'a [FeatureArrowDraw],
}

/// 離屏截圖結果：RGBA8（列優先、無 padding），顏色與畫面 blit 合成一致
/// （含 SSAO 與選取輪廓；不含 egui 疊加的視角方塊／尺寸文字）。
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 截圖結果回傳槽：GPU 讀回完成（原生版同步 poll、WASM 非同步 callback）
/// 後填入，呼叫端每幀檢查。
pub type CaptureSink = Arc<Mutex<Option<Result<CapturedImage, String>>>>;

/// 任意解析度離屏截圖請求（0.30.6）：以請求尺寸重算一幀再讀回，
/// 超過顯示解析度也清晰，不是放大畫面截圖。
#[derive(Clone)]
pub struct CaptureRequest {
    pub width: u32,
    pub height: u32,
    pub sink: CaptureSink,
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

// ---------- 程序 IBL 環境（0.3 階段 A，D-R1） ----------
// CPU 生成 cubemap：天空漸層＋兩面窗光 softbox＋地面反彈；
// 每個 mip 以 roughness 錐角積分預濾波，shader 以 roughness 取 lod。
// 8-bit 儲存、值除以 ENV_SCALE 編碼（窗光峰值 >1 不被截斷），
// 相容 WebGL2（不需 float 線性過濾）。
pub const ENV_SIZE: u32 = 64;
pub const ENV_MIPS: u32 = 7; // 64..1
pub const ENV_SCALE: f32 = 4.0;

/// 主方向光（朝向光源）：環境窗光、PBR 直接光與陰影共用同一方向。
pub const KEY_LIGHT_DIR: Vec3 = Vec3::new(0.45, -0.55, 0.70);

fn env_radiance(dir: Vec3, env: RenderEnvironment) -> Vec3 {
    let d = dir.normalize_or(Vec3::Z);
    let key = KEY_LIGHT_DIR.normalize();
    let kd = d.dot(key).max(0.0);
    let fill = Vec3::new(-0.60, 0.50, 0.35).normalize();
    let fd = d.dot(fill).max(0.0);
    match env {
        RenderEnvironment::Studio => {
            let horizon = Vec3::new(0.85, 0.90, 0.97);
            let zenith = Vec3::new(0.38, 0.55, 0.92);
            let ground = Vec3::new(0.24, 0.22, 0.20);
            let mut col = if d.z >= 0.0 {
                horizon.lerp(zenith, d.z.powf(0.65))
            } else {
                horizon.lerp(ground, (-d.z).powf(0.6))
            };
            // 主窗光（暖白 softbox＋亮核）與副窗光（冷色）
            col += Vec3::new(1.0, 0.96, 0.90) * (kd.powf(14.0) * 2.4 + kd.powf(220.0) * 5.0);
            col += Vec3::new(0.75, 0.85, 1.0) * fd.powf(10.0) * 0.9;
            col += Vec3::new(0.30, 0.27, 0.23) * (-d.z).max(0.0).powf(1.5) * 0.5;
            col
        }
        RenderEnvironment::Outdoor => {
            // 藍天＋太陽亮核＋草地反彈
            let horizon = Vec3::new(0.78, 0.87, 0.98);
            let zenith = Vec3::new(0.16, 0.38, 0.85);
            let ground = Vec3::new(0.20, 0.32, 0.16);
            let mut col = if d.z >= 0.0 {
                horizon.lerp(zenith, d.z.powf(0.55))
            } else {
                horizon.lerp(ground, (-d.z).powf(0.5))
            };
            col += Vec3::new(1.0, 0.97, 0.92) * (kd.powf(60.0) * 2.0 + kd.powf(900.0) * 7.0);
            col += Vec3::new(0.35, 0.45, 0.30) * (-d.z).max(0.0).powf(1.2) * 0.7;
            col
        }
        RenderEnvironment::Indoor => {
            // 暖色牆面＋天花板燈面＋木地板反彈，整體較暗較暖
            let wall = Vec3::new(0.52, 0.46, 0.40);
            let ceiling = Vec3::new(0.72, 0.68, 0.62);
            let floor = Vec3::new(0.30, 0.21, 0.14);
            let mut col = if d.z >= 0.0 {
                wall.lerp(ceiling, d.z.powf(0.8))
            } else {
                wall.lerp(floor, (-d.z).powf(0.6))
            };
            // 天花板主燈（朝上方向亮面）＋側窗暖光
            col += Vec3::new(1.0, 0.93, 0.82) * d.z.max(0.0).powf(6.0) * 1.6;
            col += Vec3::new(1.0, 0.90, 0.76) * (kd.powf(10.0) * 1.5 + kd.powf(160.0) * 3.0);
            col += Vec3::new(0.85, 0.75, 0.65) * fd.powf(8.0) * 0.5;
            col += Vec3::new(0.32, 0.22, 0.14) * (-d.z).max(0.0).powf(1.5) * 0.5;
            col
        }
    }
}

/// roughness 錐角積分近似預濾波（黃金螺旋取樣，確定性、無亂數）。
fn env_prefilter(dir: Vec3, roughness: f32, env: RenderEnvironment) -> Vec3 {
    if roughness < 0.04 {
        return env_radiance(dir, env);
    }
    let n = dir.normalize_or(Vec3::Z);
    let tangent = if n.z.abs() < 0.9 {
        Vec3::Z.cross(n).normalize()
    } else {
        Vec3::X.cross(n).normalize()
    };
    let bitangent = n.cross(tangent);
    let spread = roughness * 1.25; // 錐半角（弧度）上限約 72°
    let samples = 48;
    let mut sum = Vec3::ZERO;
    let mut wsum = 0.0f32;
    for i in 0..samples {
        let fi = (i as f32 + 0.5) / samples as f32;
        let theta = spread * fi.sqrt();
        let phi = i as f32 * 2.399_963; // 黃金角
        let local = Vec3::new(
            theta.sin() * phi.cos(),
            theta.sin() * phi.sin(),
            theta.cos(),
        );
        let sdir = (tangent * local.x + bitangent * local.y + n * local.z).normalize();
        let w = local.z.max(0.0);
        sum += env_radiance(sdir, env) * w;
        wsum += w;
    }
    sum / wsum.max(1e-6)
}

fn env_face_dir(face: u32, u: f32, v: f32) -> Vec3 {
    let sc = u * 2.0 - 1.0;
    let tc = v * 2.0 - 1.0;
    let d = match face {
        0 => Vec3::new(1.0, -tc, -sc),
        1 => Vec3::new(-1.0, -tc, sc),
        2 => Vec3::new(sc, 1.0, tc),
        3 => Vec3::new(sc, -1.0, -tc),
        4 => Vec3::new(sc, -tc, 1.0),
        _ => Vec3::new(-sc, -tc, -1.0),
    };
    d.normalize()
}

/// 產生單一 mip 的六面 RGBA8 資料（face-major），值以 ENV_SCALE 編碼。
fn env_mip_data(mip: u32, env: RenderEnvironment) -> Vec<u8> {
    let size = (ENV_SIZE >> mip).max(1);
    let roughness = mip as f32 / (ENV_MIPS - 1) as f32;
    let mut data = Vec::with_capacity((size * size * 6 * 4) as usize);
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32;
                let v = (y as f32 + 0.5) / size as f32;
                let c = env_prefilter(env_face_dir(face, u, v), roughness, env) / ENV_SCALE;
                for ch in [c.x, c.y, c.z] {
                    data.push((ch.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                data.push(255);
            }
        }
    }
    data
}

/// 陰影貼圖解析度（階段 B；只在渲染預覽繪製）。
pub const SHADOW_SIZE: u32 = 2048;

/// 方向光正交陰影相機：包住場景包圍球，深度 0..1（wgpu 慣例）。
fn light_view_proj(center: Vec3, radius: f32) -> Mat4 {
    let dir = KEY_LIGHT_DIR.normalize();
    let eye = center + dir * (radius * 2.0 + 10.0);
    let f = (center - eye).normalize_or(Vec3::NEG_Z);
    let r = if f.z.abs() > 0.9999 {
        Vec3::X
    } else {
        f.cross(Vec3::Z).normalize_or(Vec3::X)
    };
    let u = r.cross(f);
    let view = Mat4::from_cols(
        glam::Vec4::new(r.x, u.x, -f.x, 0.0),
        glam::Vec4::new(r.y, u.y, -f.y, 0.0),
        glam::Vec4::new(r.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-r.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    );
    let half = (radius * 1.15 + 5.0).max(1.0);
    let near = 1.0f32;
    let far = radius * 4.0 + 30.0;
    let nf = 1.0 / (near - far);
    let proj = Mat4::from_cols(
        glam::Vec4::new(1.0 / half, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0 / half, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, nf, 0.0),
        glam::Vec4::new(0.0, 0.0, near * nf, 1.0),
    );
    proj * view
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

    /// cam/inst uniform buffer 與 bind group：inst 用 dynamic offset，
    /// 一個 buffer 容納所有實體與 gizmo 的 uniform，stride 對齊裝置下限。
    fn create_uniforms(device: &wgpu::Device) -> UniformParts {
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
                    min_binding_size: std::num::NonZeroU64::new(
                        std::mem::size_of::<CameraUniform>() as u64,
                    ),
                },
                count: None,
            }],
        });
        let cam_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_cam_bg"),
            layout: &cam_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cam_buf.as_entire_binding(),
            }],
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
                    min_binding_size: std::num::NonZeroU64::new(
                        std::mem::size_of::<InstanceUniform>() as u64,
                    ),
                },
                count: None,
            }],
        });
        let inst_bg = Self::make_inst_bg(device, &inst_bgl, &inst_buf);
        UniformParts {
            cam_buf,
            cam_bgl,
            cam_bg,
            inst_stride,
            inst_buf,
            inst_cap,
            inst_bg,
            inst_bgl,
        }
    }

    fn create_layouts(
        device: &wgpu::Device,
        cam_bgl: &wgpu::BindGroupLayout,
        inst_bgl: &wgpu::BindGroupLayout,
    ) -> LayoutParts {
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_sky_layout"),
            bind_group_layouts: &[Some(cam_bgl)],
            immediate_size: 0,
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_scene_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(inst_bgl)],
            immediate_size: 0,
        });
        // 程序 IBL cubemap（group2 給 mesh、group1 給 sky 背景）
        let env_bgl = Self::create_env_bgl(device);
        // 材質貼圖五槽位（0.3 階段 C，group3）：base/metallic-roughness/
        // normal/emissive/occlusion＋共用取樣器（repeat 平鋪）
        let mat_bgl = Self::create_mat_bgl(device);
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_mesh_layout"),
            bind_group_layouts: &[
                Some(cam_bgl),
                Some(inst_bgl),
                Some(&env_bgl),
                Some(&mat_bgl),
            ],
            immediate_size: 0,
        });
        let sky_env_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_sky_env_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(&env_bgl)],
            immediate_size: 0,
        });
        LayoutParts {
            sky: sky_layout,
            scene: scene_layout,
            env_bgl,
            mat_bgl,
            mesh: mesh_layout,
            sky_env: sky_env_layout,
        }
    }

    fn create_env_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_env_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // 陰影貼圖（階段 B）併入同一 bind group binding2：Web 的
                // downlevel limits max_bind_groups 只有 4，mesh 管線
                // cam/inst/env+shadow/mat 剛好四組。陰影以
                // textureSampleCompareLevel＋comparison sampler 手寫 PCF
                // （textureLoad/textureSampleLevel 讀 depth 在 GLSL/naga
                // 皆不合法，WASM 啟動即失敗）。
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        })
    }

    fn create_mat_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_mat_bgl"),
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
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        })
    }

    /// 場景管線群（天空／實體／邊線／選取遮罩／gizmo）：共用同一份
    /// offscreen depth 狀態與頂點佈局描述，差異只在 shader 入口與混合／深度比較。
    fn create_scene_pipelines(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layouts: &LayoutParts,
        sample_count: u32,
    ) -> ScenePipelines {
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
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let gizmo_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GizmoVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let sky = Self::sky_pipeline(
            device, shader, &layouts.sky_env, sample_count, &offscreen_depth);
        let mesh = Self::mesh_pipeline(
            device, shader, &layouts.mesh, sample_count, &offscreen_depth, &mesh_vb_layout);
        let trans_mesh = Self::trans_mesh_pipeline(
            device, shader, &layouts.mesh, sample_count, &offscreen_depth, &mesh_vb_layout);
        let edge = Self::edge_pipeline(
            device, shader, &layouts.scene, sample_count, &offscreen_depth);
        let mask_occluded = Self::mask_occluded_pipeline(
            device, shader, &layouts.scene, sample_count, &offscreen_depth, &mesh_vb_layout);
        let mask_visible = Self::mask_visible_pipeline(
            device, shader, &layouts.scene, sample_count, &offscreen_depth, &mesh_vb_layout);
        let gizmo = Self::gizmo_pipeline(
            device, shader, &layouts.scene, sample_count, &offscreen_depth, &gizmo_vb_layout);
        let gizmo_alpha = Self::gizmo_alpha_pipeline(
            device, shader, &layouts.scene, sample_count, &offscreen_depth, gizmo_vb_layout);
        ScenePipelines {
            sky,
            mesh,
            trans_mesh,
            edge,
            mask_occluded,
            mask_visible,
            gizmo,
            gizmo_alpha,
        }
    }

    fn sky_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_sky_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(offscreen_depth.clone()),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn mesh_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mesh_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn trans_mesh_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_trans_mesh_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn edge_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_edge_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn mask_occluded_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mask_occluded_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn mask_visible_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_mask_visible_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn gizmo_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        gizmo_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gizmo_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn gizmo_alpha_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        gizmo_vb_layout: wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gizmo_alpha_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn create_overlay_pipelines(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        sky_layout: &wgpu::PipelineLayout,
        sample_count: u32,
    ) -> OverlayPipelines {
        let offscreen_depth = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };
        let flat_hi = Self::flat_hi_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth);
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
        let thick_depth = Self::thick_line_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &thick_vb_layout,
            "d123_thick_line_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let thick_overlay = Self::thick_line_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &thick_vb_layout,
            "d123_thick_line_overlay_pipeline", wgpu::CompareFunction::Always);
        let point_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PointGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x4],
        };
        let point_depth = Self::point_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &point_vb_layout,
            "d123_point_depth_pipeline", wgpu::CompareFunction::LessEqual);
        let point_overlay = Self::point_pipeline(
            device, shader, sky_layout, sample_count, &offscreen_depth, &point_vb_layout,
            "d123_point_overlay_pipeline", wgpu::CompareFunction::Always);
        OverlayPipelines {
            flat_hi,
            thick_depth,
            thick_overlay,
            point_depth,
            point_overlay,
        }
    }

    fn flat_hi_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_flat_hi_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.5,
                    clamp: 0.0,
                },
                ..offscreen_depth.clone()
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn thick_line_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        thick_vb_layout: &wgpu::VertexBufferLayout<'_>,
        label: &str,
        depth_compare: wgpu::CompareFunction,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
    }

    fn point_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        sample_count: u32,
        offscreen_depth: &wgpu::DepthStencilState,
        point_vb_layout: &wgpu::VertexBufferLayout<'_>,
        label: &str,
        depth_compare: wgpu::CompareFunction,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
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
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
    }

    fn create_dyn_buffers(
        device: &wgpu::Device,
    ) -> (wgpu::Buffer, usize, wgpu::Buffer, usize, wgpu::Buffer, usize) {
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
        (flat_buf, flat_cap, thick_buf, thick_cap, point_buf, point_cap)
    }

    /// 合成後處理資源：blit 把離屏結果（含選取遮罩與 SSAO）合成到
    /// egui 目標格式，SSAO 管線讀 G-buffer 算 AO；兩者都不寫深度。
    fn create_post_parts(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        egui_target_format: wgpu::TextureFormat,
    ) -> PostParts {
        let blit_bgl = Self::create_blit_bgl(device);
        let (blit_sampler, depth_sampler, shadow_sampler) = Self::create_samplers(device);
        let blit_pipeline =
            Self::blit_pipeline(device, shader, cam_bgl, &blit_bgl, egui_target_format);
        // SSAO（階段 B）：G-buffer（group1，rg 八面體法向＋ba 16-bit
        // 深度編碼進顏色通道；depth texture 無法合法取樣讀值）→ AO
        let ssao_bgl = Self::create_ssao_bgl(device);
        let ssao_pipeline = Self::ssao_pipeline(device, shader, cam_bgl, &ssao_bgl);
        PostParts {
            blit_bgl,
            blit_sampler,
            depth_sampler,
            shadow_sampler,
            blit_pipeline,
            ssao_bgl,
            ssao_pipeline,
        }
    }

    fn create_blit_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        })
    }

    fn create_samplers(
        device: &wgpu::Device,
    ) -> (wgpu::Sampler, wgpu::Sampler, wgpu::Sampler) {
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let depth_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_depth_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_shadow_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        (blit_sampler, depth_sampler, shadow_sampler)
    }

    fn blit_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        blit_bgl: &wgpu::BindGroupLayout,
        egui_target_format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_blit_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(blit_bgl)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_blit_pipeline"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        })
    }

    fn create_ssao_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("d123_ssao_bgl"),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        })
    }

    fn ssao_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        cam_bgl: &wgpu::BindGroupLayout,
        ssao_bgl: &wgpu::BindGroupLayout,
    ) -> wgpu::RenderPipeline {
        let ssao_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("d123_ssao_layout"),
            bind_group_layouts: &[Some(cam_bgl), Some(ssao_bgl)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_ssao_pipeline"),
            layout: Some(&ssao_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_ssao"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// 渲染預覽專用資源（陰影／G-buffer／env cubemap／材質 dummy）：
    /// 平常編輯模式不繪製這些 pass，但資源先建好，切換預覽不卡頓。
    fn create_preview_parts(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layouts: &LayoutParts,
        shadow_sampler: &wgpu::Sampler,
    ) -> PreviewParts {
        // 陰影深度管線（depth-only）與 SSAO G-buffer 管線，共用 scene_layout
        let mesh_vb_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let shadow_pipeline =
            Self::shadow_pipeline(device, shader, &layouts.scene, &mesh_vb_layout);
        let gbuffer_pipeline =
            Self::gbuffer_pipeline(device, shader, &layouts.scene, &mesh_vb_layout);
        let shadow_view = Self::create_shadow_view(device);
        let (env_tex, env_bg) = Self::create_env_resources(
            device, &layouts.env_bgl, &shadow_view, shadow_sampler);
        let (mat_sampler, mat_dummy_bg) = Self::create_mat_dummy(device, &layouts.mat_bgl);
        PreviewParts {
            shadow_pipeline,
            gbuffer_pipeline,
            shadow_view,
            env_tex,
            env_bg,
            mat_sampler,
            mat_dummy_bg,
        }
    }

    fn shadow_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_shadow_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
    }

    fn gbuffer_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        mesh_vb_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("d123_gbuffer_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_gbuffer"),
                buffers: &[Some(mesh_vb_layout.clone())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_gbuffer"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn create_shadow_view(device: &wgpu::Device) -> wgpu::TextureView {
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        shadow_view
    }

    fn create_env_resources(
        device: &wgpu::Device,
        env_bgl: &wgpu::BindGroupLayout,
        shadow_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
    ) -> (wgpu::Texture, wgpu::BindGroup) {
        let env_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_env_cube"),
            size: wgpu::Extent3d {
                width: ENV_SIZE,
                height: ENV_SIZE,
                depth_or_array_layers: 6,
            },
            mip_level_count: ENV_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let env_view = env_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("d123_env_cube_view"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_env_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let env_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_env_bg"),
            layout: env_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&env_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&env_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
            ],
        });
        (env_tex, env_bg)
    }

    fn create_mat_dummy(
        device: &wgpu::Device,
        mat_bgl: &wgpu::BindGroupLayout,
    ) -> (wgpu::Sampler, wgpu::BindGroup) {
        // 無貼圖時的 dummy bind group（1x1 白，槽位旗標為 0 不取樣）
        let mat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("d123_mat_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_mat_dummy"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy_view = dummy_tex.create_view(&Default::default());
        let mat_dummy_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_mat_dummy_bg"),
            layout: mat_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&mat_sampler),
                },
            ],
        });
        (mat_sampler, mat_dummy_bg)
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

    fn make_inst_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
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
        let recreate = self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != w || t.height != h);
        if recreate {
            let size = wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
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
                mk_tex(
                    "d123_msaa_color",
                    self.sample_count,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                    OFFSCREEN_FORMAT,
                )
                .create_view(&Default::default())
            });
            let resolved_tex = mk_tex(
                "d123_resolved_color",
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                OFFSCREEN_FORMAT,
            );
            let depth_tex = mk_tex(
                "d123_depth",
                self.sample_count,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                wgpu::TextureFormat::Depth32Float,
            );
            let sel_msaa_view = (self.sample_count > 1).then(|| {
                mk_tex(
                    "d123_sel_msaa",
                    self.sample_count,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                    OFFSCREEN_FORMAT,
                )
                .create_view(&Default::default())
            });
            let sel_resolved_tex = mk_tex(
                "d123_sel_resolved",
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                OFFSCREEN_FORMAT,
            );

            let resolved_view = resolved_tex.create_view(&Default::default());
            let sel_resolved_view = sel_resolved_tex.create_view(&Default::default());
            // SSAO G-buffer 與 AO 結果（半解析度，效能底線）
            let half = wgpu::Extent3d {
                width: (w / 2).max(1),
                height: (h / 2).max(1),
                depth_or_array_layers: 1,
            };
            let mk_half = |label, format, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: half,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let g_normal_view = mk_half(
                "d123_g_normal",
                OFFSCREEN_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default());
            // 只作 G-buffer pass 的深度附件（遮擋），不再綁定取樣：
            // 深度值由 fs_gbuffer 編碼進 g_normal 的 ba 通道。
            let g_depth_view = mk_half(
                "d123_g_depth",
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default());
            let ssao_view = mk_half(
                "d123_ssao",
                OFFSCREEN_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default());
            let ssao_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("d123_ssao_bg"),
                layout: &self.ssao_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&g_normal_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.depth_sampler),
                    },
                ],
            });
            let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("d123_blit_bg"),
                layout: &self.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&resolved_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&sel_resolved_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&ssao_view),
                    },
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
                g_normal_view,
                g_depth_view,
                ssao_view,
                ssao_bg,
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
        let mut bbox_min = Vec3::splat(f32::INFINITY);
        let mut bbox_max = Vec3::splat(f32::NEG_INFINITY);
        for i in 0..nv {
            let k = i * 3;
            let p = Vec3::new(dm.positions[k], dm.positions[k + 1], dm.positions[k + 2]);
            bbox_min = bbox_min.min(p);
            bbox_max = bbox_max.max(p);
            let uv = if dm.uv.len() >= nv * 2 {
                [dm.uv[i * 2], dm.uv[i * 2 + 1]]
            } else {
                [0.0, 0.0]
            };
            verts.push(MeshVertex {
                pos: p.to_array(),
                norm: [dm.normals[k], dm.normals[k + 1], dm.normals[k + 2]],
                uv,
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
            GpuMeshEntry {
                vertex_buf,
                index_buf,
                index_count: dm.indices.len() as u32,
                edge_buf,
                edge_vert_count,
                bbox_min,
                bbox_max,
            },
        );
    }

    pub fn retain_meshes(&mut self, active_keys: &HashSet<String>) {
        self.meshes.retain(|k, _| active_keys.contains(k));
    }

    /// 上傳一組材質貼圖槽位（0.3 階段 C）：base/emissive 用 sRGB 格式
    /// （GPU 解碼 linear），其餘 linear；CPU 生成 mip（box 平均）。
    /// 缺槽位以 dummy 白貼圖代填，shader 以旗標決定是否取樣。
    fn upload_texture_set(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        slots: &TextureSlots,
    ) -> wgpu::BindGroup {
        fn mip_chain(w: u32, h: u32, rgba: &[u8]) -> Vec<(u32, u32, Vec<u8>)> {
            let mut levels = vec![(w, h, rgba.to_vec())];
            loop {
                let (pw, ph, prev) = levels.last().unwrap();
                if *pw <= 1 && *ph <= 1 {
                    break;
                }
                let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
                let mut next = vec![0u8; (nw * nh * 4) as usize];
                for y in 0..nh {
                    for x in 0..nw {
                        for c in 0..4 {
                            let mut sum = 0u32;
                            let mut cnt = 0u32;
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    let sx = (x * 2 + dx).min(pw - 1);
                                    let sy = (y * 2 + dy).min(ph - 1);
                                    sum += prev[((sy * pw + sx) * 4) as usize + c] as u32;
                                    cnt += 1;
                                }
                            }
                            next[((y * nw + x) * 4) as usize + c] = (sum / cnt) as u8;
                        }
                    }
                }
                levels.push((nw, nh, next));
            }
            levels
        }
        let mut views: Vec<wgpu::TextureView> = Vec::new();
        let slot_list = [
            (slots.base_color.as_ref(), true),
            (slots.metallic_roughness.as_ref(), false),
            (slots.normal.as_ref(), false),
            (slots.emissive.as_ref(), true),
            (slots.occlusion.as_ref(), false),
        ];
        for (slot, srgb) in slot_list {
            let (w, h, rgba) = match slot {
                Some(t)
                    if t.width > 0
                        && t.height > 0
                        && t.rgba.len() >= (t.width * t.height * 4) as usize =>
                {
                    (t.width, t.height, t.rgba.clone())
                }
                _ => (1, 1, vec![255, 255, 255, 255]),
            };
            let levels = mip_chain(w, h, &rgba);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("d123_mat_tex"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (mip, (lw, lh, data)) in levels.iter().enumerate() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(lw * 4),
                        rows_per_image: Some(*lh),
                    },
                    wgpu::Extent3d {
                        width: *lw,
                        height: *lh,
                        depth_or_array_layers: 1,
                    },
                );
            }
            views.push(tex.create_view(&Default::default()));
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("d123_mat_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&views[3]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&views[4]),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
    ) {
        self.upload_env_if_needed(queue, params.environment);
        let (scene_min, scene_max, has_opaque) = self.scene_bounds(params.instances);
        self.sync_mat_cache(device, queue, params.instances);
        let state = self.write_camera_uniform(queue, params, scene_min, scene_max, has_opaque);
        let gizmo_calls = Self::build_gizmo_calls(params);
        let counts = self.upload_overlays(device, queue, params);
        self.upload_instance_uniforms(device, queue, params, &gizmo_calls);
        let _ = self.ensure_targets(device, params.width, params.height);
        let targets = self.targets.as_ref().unwrap();
        let has_pass3 = !gizmo_calls.is_empty() || counts.overlay_line > 0 || counts.overlay_pt > 0;

        // Pass 0a: 陰影深度（渲染預覽；不透明實體投射）
        if state.shadow_on {
            self.shadow_pass(encoder, params);
        }

        // Pass 0b: SSAO G-buffer（半解析度法向＋深度）→ AO
        if state.ssao_on {
            self.ssao_passes(encoder, params, targets);
        }

        // Pass 1: 背景、格線、不透明與透明實體、邊線、面高亮與深度測試草圖線／點
        self.main_pass(encoder, params, targets, &state, &counts, has_pass3);

        // Pass 2: 選取高亮輪廓遮罩（對照主 Pass 深度，區分可見邊與被遮蔽邊）
        if state.any_selected {
            self.selection_mask_pass(encoder, params, targets);
        }

        // Pass 3: 前景疊加線／點與 3D Gizmo／特徵箭頭繪製（清深度並疊加於景深上方）
        if has_pass3 {
            self.overlay_pass(encoder, params, targets, &counts, &gizmo_calls);
        }
    }

    fn upload_env_if_needed(&mut self, queue: &wgpu::Queue, environment: RenderEnvironment) {
        // 程序 IBL cubemap 首次 prepare／環境切換時上傳（new 只有 device、無 queue）
        if self.env_current != Some(environment) {
            for mip in 0..ENV_MIPS {
                let size = (ENV_SIZE >> mip).max(1);
                let data = env_mip_data(mip, environment);
                let face_bytes = (size * size * 4) as usize;
                for face in 0..6u32 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &self.env_tex,
                            mip_level: mip,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: face,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &data[face as usize * face_bytes..(face as usize + 1) * face_bytes],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(size * 4),
                            rows_per_image: Some(size),
                        },
                        wgpu::Extent3d {
                            width: size,
                            height: size,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            self.env_current = Some(environment);
        }
    }

    fn scene_bounds(&self, instances: &[RenderInstance]) -> (Vec3, Vec3, bool) {
        // 場景世界包圍盒（陰影相機／地面高度）；無實體時陰影關閉
        let mut scene_min = Vec3::splat(f32::INFINITY);
        let mut scene_max = Vec3::splat(f32::NEG_INFINITY);
        let mut has_opaque = false;
        for inst in instances {
            if let Some(m) = self.meshes.get(&inst.geom_key) {
                if inst.opacity >= 0.99 {
                    has_opaque = true;
                }
                for cx in [m.bbox_min.x, m.bbox_max.x] {
                    for cy in [m.bbox_min.y, m.bbox_max.y] {
                        for cz in [m.bbox_min.z, m.bbox_max.z] {
                            let p = inst.model.transform_point3(Vec3::new(cx, cy, cz));
                            scene_min = scene_min.min(p);
                            scene_max = scene_max.max(p);
                        }
                    }
                }
            }
        }
        (scene_min, scene_max, has_opaque)
    }

    fn sync_mat_cache(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[RenderInstance],
    ) {
        // 材質貼圖上傳（0.3 階段 C）：新 key 上傳、不用了釋放
        {
            let mut active: HashSet<String> = HashSet::new();
            for inst in instances {
                if let Some(set) = &inst.texture_set {
                    active.insert(set.0.clone());
                    if !self.mat_cache.contains_key(&set.0) {
                        let bg = Self::upload_texture_set(
                            device,
                            queue,
                            &self.mat_bgl,
                            &self.mat_sampler,
                            &set.1,
                        );
                        self.mat_cache.insert(set.0.clone(), bg);
                    }
                }
            }
            self.mat_cache.retain(|k, _| active.contains(k));
        }
    }

    /// 一幀的相機 uniform 與旗標在此一次算好：陰影／SSAO 只在渲染預覽
    /// 且有不透明實體時開，pass 階段只讀 `FrameState` 不再重算條件。
    fn write_camera_uniform(
        &self,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        scene_min: Vec3,
        scene_max: Vec3,
        has_opaque: bool,
    ) -> FrameState {
        let render_preview = params.mode.is_render_preview();
        let shadow_on = render_preview && has_opaque && scene_min.is_finite();
        let ssao_on = render_preview && params.ssao && has_opaque;
        let (light_vp, ground_z) = if shadow_on {
            let center = (scene_min + scene_max) * 0.5;
            let radius = ((scene_max - scene_min).length() * 0.5).max(1.0);
            (light_view_proj(center, radius), scene_min.z)
        } else {
            (Mat4::IDENTITY, 0.0)
        };
        let aspect = params.width.max(1) as f32 / params.height.max(1) as f32;
        let vp = params.camera.view_proj(aspect);
        let any_selected = params
            .instances
            .iter()
            .any(|i| i.selected && self.meshes.contains_key(&i.geom_key));
        let cam_u = CameraUniform {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cam_pos: [
                params.camera.pos.x,
                params.camera.pos.y,
                params.camera.pos.z,
                1.0,
            ],
            flags: [
                if params.show_grid && !params.mode.hides_grid() {
                    1.0
                } else {
                    0.0
                },
                params.width.max(1) as f32,
                params.height.max(1) as f32,
                if any_selected { 1.0 } else { 0.0 },
            ],
            render: [
                if render_preview { 1.0 } else { 0.0 },
                params.exposure.clamp(0.05, 8.0),
                // 背景由格線開關衍生：渲染預覽隱藏格線＝全白（陰影保留），顯示＝環境
                if RenderBackground::effective(params.mode, params.show_grid).is_white() {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            light_view_proj: light_vp.to_cols_array_2d(),
            view_mat: params.camera.view_matrix().to_cols_array_2d(),
            shadow: [
                if shadow_on { 1.0 } else { 0.0 },
                if ssao_on { 1.0 } else { 0.0 },
                params.environment.index(),
                ground_z,
            ],
        };
        queue.write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&cam_u));
        FrameState {
            any_selected,
            shadow_on,
            ssao_on,
        }
    }

    fn build_gizmo_calls(params: &ViewportRenderParams<'_>) -> Vec<GizmoDrawCall> {
        let mut gizmo_calls = match params.gizmo {
            Some(g) if g.visible => {
                build_gizmo_draw_calls(g.mode, g.center, g.scale, g.hover, g.active)
            }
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
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::splat(s * 0.075),
                        Quat::IDENTITY,
                        fa.origin,
                    ),
                    color: [0.97, 0.98, 1.0],
                    opacity: 1.0,
                    highlighted: fa.hovered,
                });
            }
        }
        gizmo_calls
    }

    fn upload_overlays(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> OverlayCounts {
        // 上傳動態疊加幾何（面高亮／草圖填色、粗線段、端點標記）
        let flat = self.upload_flat_overlay(device, queue, params);
        let (depth_line, overlay_line) = self.upload_thick_overlay(device, queue, params);
        let (depth_pt, overlay_pt) = self.upload_point_overlay(device, queue, params);
        OverlayCounts {
            flat,
            depth_line,
            overlay_line,
            depth_pt,
            overlay_pt,
        }
    }

    fn upload_flat_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> u32 {
        let mut flat_verts: Vec<FlatVertex> = Vec::new();
        for fh in params.face_highlights {
            for &p in &fh.tris {
                flat_verts.push(FlatVertex {
                    pos: p,
                    color: fh.color,
                });
            }
        }
        for sf in params.sketch_fills {
            for &p in &sf.tris {
                flat_verts.push(FlatVertex {
                    pos: p,
                    color: sf.color,
                });
            }
        }
        Self::upload_dyn_vb(
            device,
            queue,
            &mut self.flat_buf,
            &mut self.flat_cap,
            "d123_flat_buf",
            &flat_verts,
        );
        flat_verts.len() as u32
    }

    fn upload_thick_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> (u32, u32) {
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
        Self::upload_dyn_vb(
            device,
            queue,
            &mut self.thick_buf,
            &mut self.thick_cap,
            "d123_thick_buf",
            &all_thick,
        );
        (depth_line_count, overlay_line_count)
    }

    fn upload_point_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
    ) -> (u32, u32) {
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
        Self::upload_dyn_vb(
            device,
            queue,
            &mut self.point_buf,
            &mut self.point_cap,
            "d123_point_buf",
            &all_pts,
        );
        (depth_pt_count, overlay_pt_count)
    }

    fn upload_instance_uniforms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        gizmo_calls: &[GizmoDrawCall],
    ) {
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
                    color_sel: [
                        inst.color[0],
                        inst.color[1],
                        inst.color[2],
                        if inst.selected { 1.0 } else { 0.0 },
                    ],
                    mat_params: [inst.metalness, inst.roughness, inst.opacity, inst.clearcoat],
                    mat_extra: [
                        inst.texture_kind as f32,
                        if inst.hovered { 1.0 } else { 0.0 },
                        0.0,
                        0.0,
                    ],
                    emissive: [inst.emissive[0], inst.emissive[1], inst.emissive[2], 0.0],
                    tex_params: [
                        inst.texture_scale_mm.max(0.01),
                        if inst.use_uv { 1.0 } else { 0.0 },
                        inst.texture_set.as_ref().map_or(0.0, |set| {
                            let sl = &set.1;
                            (sl.base_color.is_some() as u32
                                | (sl.metallic_roughness.is_some() as u32) << 1
                                | (sl.normal.is_some() as u32) << 2
                                | (sl.emissive.is_some() as u32) << 3
                                | (sl.occlusion.is_some() as u32) << 4)
                                as f32
                        }),
                        inst.alpha_cutoff,
                    ],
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
                    emissive: [0.0; 4],
                    tex_params: [100.0, 0.0, 0.0, 0.0],
                };
                let b = bytemuck::bytes_of(&u);
                staging[idx * stride..idx * stride + b.len()].copy_from_slice(b);
            }
            queue.write_buffer(&self.inst_buf, 0, &staging);
        }
    }

    fn shadow_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
    ) {
        let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_shadow_pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        spass.set_pipeline(&self.shadow_pipeline);
        spass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if inst.opacity < 0.99 {
                continue;
            }
            if let Some(m) = self.meshes.get(&inst.geom_key) {
                let off = (i as u32) * self.inst_stride;
                spass.set_bind_group(1, &self.inst_bg, &[off]);
                spass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                spass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..m.index_count, 0, 0..1);
            }
        }
    }

    fn ssao_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
    ) {
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_gbuffer_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.g_normal_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.g_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpass.set_pipeline(&self.gbuffer_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.opacity < 0.99 {
                    continue;
                }
                if let Some(m) = self.meshes.get(&inst.geom_key) {
                    let off = (i as u32) * self.inst_stride;
                    gpass.set_bind_group(1, &self.inst_bg, &[off]);
                    gpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                    gpass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }
        }
        let mut apass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_ssao_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.ssao_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        apass.set_pipeline(&self.ssao_pipeline);
        apass.set_bind_group(0, &self.cam_bg, &[]);
        apass.set_bind_group(1, &targets.ssao_bg, &[]);
        apass.draw(0..3, 0..1);
    }

    /// Pass 1 主畫面：天空→實體→邊線→深度測試疊加；有 Pass 3 時
    /// MSAA 不 resolve，留給前景疊加畫完再 resolve。
    fn main_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
        state: &FrameState,
        counts: &OverlayCounts,
        has_pass3: bool,
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_offscreen_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                resolve_target: if targets.msaa_view.is_some() && !has_pass3 {
                    Some(&targets.resolved_view)
                } else {
                    None
                },
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.93,
                        g: 0.95,
                        b: 0.97,
                        a: 1.0,
                    }),
                    store: if targets.msaa_view.is_none() || has_pass3 {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: if state.any_selected {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        rpass.set_pipeline(&self.sky_pipeline);
        rpass.set_bind_group(0, &self.cam_bg, &[]);
        rpass.set_bind_group(1, &self.env_bg, &[]);
        rpass.draw(0..3, 0..1);
        self.draw_meshes(&mut rpass, params);
        self.draw_edges_overlays(&mut rpass, params, counts);
    }

    fn draw_meshes(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
    ) {
        if params.mode != DisplayMode::Wire {
            // 不透明實體先畫
            rpass.set_pipeline(&self.mesh_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_bind_group(2, &self.env_bg, &[]);
            let mut transparent_idx: Vec<(usize, f32)> = Vec::new();
            for (i, inst) in params.instances.iter().enumerate() {
                if inst.opacity < 0.99 {
                    let d2 =
                        (params.camera.pos - inst.model.w_axis.truncate()).length_squared();
                    transparent_idx.push((i, d2));
                    continue;
                }
                if let Some(m) = self.meshes.get(&inst.geom_key) {
                    let off = (i as u32) * self.inst_stride;
                    rpass.set_bind_group(1, &self.inst_bg, &[off]);
                    let mat_bg = inst
                        .texture_set
                        .as_ref()
                        .and_then(|set| self.mat_cache.get(&set.0))
                        .unwrap_or(&self.mat_dummy_bg);
                    rpass.set_bind_group(3, mat_bg, &[]);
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
                rpass.set_bind_group(2, &self.env_bg, &[]);
                for (i, _) in transparent_idx {
                    let inst = &params.instances[i];
                    if let Some(m) = self.meshes.get(&inst.geom_key) {
                        let off = (i as u32) * self.inst_stride;
                        rpass.set_bind_group(1, &self.inst_bg, &[off]);
                        let mat_bg = inst
                            .texture_set
                            .as_ref()
                            .and_then(|set| self.mat_cache.get(&set.0))
                            .unwrap_or(&self.mat_dummy_bg);
                        rpass.set_bind_group(3, mat_bg, &[]);
                        rpass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                        rpass
                            .set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..m.index_count, 0, 0..1);
                    }
                }
            }
        }
    }

    fn draw_edges_overlays(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
        counts: &OverlayCounts,
    ) {
        rpass.set_pipeline(&self.edge_pipeline);
        rpass.set_bind_group(0, &self.cam_bg, &[]);
        for (i, inst) in params.instances.iter().enumerate() {
            if params.mode.hides_edges() && !inst.selected {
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

        if counts.flat > 0 {
            rpass.set_pipeline(&self.flat_hi_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.flat_buf.slice(..));
            rpass.draw(0..counts.flat, 0..1);
        }
        if counts.depth_line > 0 {
            rpass.set_pipeline(&self.thick_line_depth_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.thick_buf.slice(..));
            rpass.draw(0..6, 0..counts.depth_line);
        }
        if counts.depth_pt > 0 {
            rpass.set_pipeline(&self.point_depth_pipeline);
            rpass.set_bind_group(0, &self.cam_bg, &[]);
            rpass.set_vertex_buffer(0, self.point_buf.slice(..));
            rpass.draw(0..6, 0..counts.depth_pt);
        }
    }

    fn selection_mask_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
    ) {
        let mut mpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_sel_mask_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets
                    .sel_msaa_view
                    .as_ref()
                    .unwrap_or(&targets.sel_resolved_view),
                resolve_target: targets
                    .sel_msaa_view
                    .as_ref()
                    .map(|_| &targets.sel_resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: if targets.sel_msaa_view.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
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

    fn overlay_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &ViewportRenderParams<'_>,
        targets: &RenderTargets,
        counts: &OverlayCounts,
        gizmo_calls: &[GizmoDrawCall],
    ) {
        let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("d123_gizmo_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets.msaa_view.as_ref().unwrap_or(&targets.resolved_view),
                resolve_target: targets.msaa_view.as_ref().map(|_| &targets.resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: if targets.msaa_view.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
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
        if counts.overlay_line > 0 {
            gpass.set_pipeline(&self.thick_line_overlay_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            gpass.set_vertex_buffer(0, self.thick_buf.slice(..));
            gpass.draw(
                0..6,
                counts.depth_line..(counts.depth_line + counts.overlay_line),
            );
        }
        if counts.overlay_pt > 0 {
            gpass.set_pipeline(&self.point_overlay_pipeline);
            gpass.set_bind_group(0, &self.cam_bg, &[]);
            gpass.set_vertex_buffer(0, self.point_buf.slice(..));
            gpass.draw(0..6, counts.depth_pt..(counts.depth_pt + counts.overlay_pt));
        }
        if !gizmo_calls.is_empty() {
            self.draw_gizmo_calls(&mut gpass, params, gizmo_calls);
        }
    }

    fn draw_gizmo_calls(
        &self,
        gpass: &mut wgpu::RenderPass<'_>,
        params: &ViewportRenderParams<'_>,
        gizmo_calls: &[GizmoDrawCall],
    ) {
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

    /// 任意解析度離屏截圖（0.30.6）：以請求尺寸重跑一幀 `prepare`，
    /// 再用畫面同一條 blit 合成（SSAO＋選取輪廓）畫進擷取貼圖並讀回。
    /// 呼叫端須在顯示尺寸的 `prepare` 之前呼叫：本函式先 submit 擷取
    /// 工作，之後顯示幀的 uniform 寫入才排進佇列，兩幀互不干擾。
    /// 結果經 `req.sink` 回傳；原生版同步 poll 等讀回，WASM 非同步 callback。
    pub fn capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: &ViewportRenderParams<'_>,
        req: &CaptureRequest,
    ) {
        let fail = |sink: &CaptureSink, msg: String| {
            if let Ok(mut s) = sink.lock() {
                *s = Some(Err(msg));
            }
        };
        let (w, h) = (req.width.max(1), req.height.max(1));
        let max_dim = device.limits().max_texture_dimension_2d;
        if w > max_dim || h > max_dim {
            fail(
                &req.sink,
                format!("{w}x{h} exceeds GPU texture limit {max_dim}"),
            );
            return;
        }
        let padded_row = (w * 4).div_ceil(256) * 256;
        if u64::from(padded_row) * u64::from(h) > device.limits().max_buffer_size {
            fail(
                &req.sink,
                format!("{w}x{h} exceeds GPU buffer limit"),
            );
            return;
        }
        let bgra = match self.target_format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            other => {
                fail(&req.sink, format!("unsupported capture format {other:?}"));
                return;
            }
        };
        // 螢幕像素寬的粗線／標記依擷取倍率縮放，放大解析度時相對粗細不變
        // （拓撲邊線是 1px GPU 線段，高解析度下相對變細，靠 MSAA 抗鋸齒）。
        let scale = w as f32 / params.width.max(1) as f32;
        let thick_lines: Vec<ThickLineSegment> = params
            .thick_lines
            .iter()
            .map(|l| ThickLineSegment {
                width_px: l.width_px * scale,
                ..*l
            })
            .collect();
        let point_markers: Vec<PointMarker> = params
            .point_markers
            .iter()
            .map(|pt| PointMarker {
                size_px: pt.size_px * scale,
                ..*pt
            })
            .collect();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("d123_capture_encoder"),
        });
        self.prepare(
            device,
            queue,
            &mut encoder,
            &ViewportRenderParams {
                width: w,
                height: h,
                camera: params.camera,
                mode: params.mode,
                show_grid: params.show_grid,
                exposure: params.exposure,
                environment: params.environment,
                background: params.background,
                ssao: params.ssao,
                instances: params.instances,
                gizmo: params.gizmo,
                face_highlights: params.face_highlights,
                sketch_fills: params.sketch_fills,
                thick_lines: &thick_lines,
                point_markers: &point_markers,
                feature_arrow: params.feature_arrow,
            },
        );
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("d123_capture_color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        {
            let targets = self.targets.as_ref().expect("prepare 建立 targets");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d123_capture_blit_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &self.cam_bg, &[]);
            pass.set_bind_group(1, &targets.blit_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        // copy_texture_to_buffer 的列寬須 256 對齊（padded_row 見上）
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("d123_capture_readback"),
            size: u64::from(padded_row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        let sink = req.sink.clone();
        let readback = buf.clone();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let out = result.map_err(|e| e.to_string()).and_then(|()| {
                let mapped = readback
                    .slice(..)
                    .get_mapped_range()
                    .map_err(|e| e.to_string())?;
                let row = (w * 4) as usize;
                let mut rgba = Vec::with_capacity(row * h as usize);
                for y in 0..h as usize {
                    let start = y * padded_row as usize;
                    rgba.extend_from_slice(&mapped[start..start + row]);
                }
                drop(mapped);
                readback.unmap();
                if bgra {
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                    }
                }
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                Ok(CapturedImage {
                    width: w,
                    height: h,
                    rgba,
                })
            });
            if let Ok(mut s) = sink.lock() {
                *s = Some(out);
            }
        });
        // 原生版同步等讀回 callback；WASM 的 poll 是 no-op 且 callback
        // 由事件迴圈驅動，不可阻塞（WebGL2 亦同）。
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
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

#[cfg(test)]
mod env_tests {
    use super::*;

    #[test]
    fn env_window_brighter_than_opposite_and_ground() {
        let key = KEY_LIGHT_DIR.normalize();
        for env in RenderEnvironment::ALL {
            let win = env_radiance(key, env).length();
            assert!(win > env_radiance(-key, env).length() * 1.5, "{env:?}");
        }
        assert!(
            env_radiance(Vec3::Z, RenderEnvironment::Studio).length()
                > env_radiance(Vec3::NEG_Z, RenderEnvironment::Studio).length()
        );
    }

    #[test]
    fn env_presets_differ() {
        // 戶外天頂比室內藍、室內比工作室暖（R/B 比）
        let out = env_radiance(Vec3::Z, RenderEnvironment::Outdoor);
        let ind = env_radiance(Vec3::new(0.0, 1.0, 0.2), RenderEnvironment::Indoor);
        assert!(out.z > out.x);
        assert!(ind.x > ind.z);
        let studio = env_radiance(Vec3::Z, RenderEnvironment::Studio);
        assert!((studio - out).length() > 0.1);
    }

    #[test]
    fn env_prefilter_blurs_peak_with_roughness() {
        let key = KEY_LIGHT_DIR.normalize();
        let sharp = env_prefilter(key, 0.0, RenderEnvironment::Studio).length();
        let rough = env_prefilter(key, 1.0, RenderEnvironment::Studio).length();
        assert!(
            rough < sharp,
            "rough {rough} should blur below sharp {sharp}"
        );
        assert!(rough > 0.1);
    }

    #[test]
    fn env_mip_data_sizes_and_encoding() {
        for env in RenderEnvironment::ALL {
            for mip in 0..ENV_MIPS {
                let size = (ENV_SIZE >> mip).max(1);
                assert_eq!(env_mip_data(mip, env).len(), (size * size * 6 * 4) as usize);
            }
        }
        let data = env_mip_data(0, RenderEnvironment::Studio);
        assert!(data.iter().step_by(4).any(|&r| r > 200));
    }

    #[test]
    fn light_view_proj_contains_scene() {
        let center = Vec3::new(100.0, 100.0, 25.0);
        let vp = light_view_proj(center, 80.0);
        for p in [
            center,
            center + Vec3::new(50.0, 0.0, 0.0),
            center + Vec3::new(0.0, -50.0, -25.0),
            center + Vec3::new(-40.0, 40.0, 25.0),
        ] {
            let clip = vp * p.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{p} -> {ndc}");
            assert!((0.0..=1.0).contains(&ndc.z), "{p} -> {ndc}");
        }
        // 朝光源移動深度變小（更靠近陰影相機）
        let toward = center + KEY_LIGHT_DIR.normalize() * 20.0;
        let d0 = (vp * center.extend(1.0)).z;
        let d1 = (vp * toward.extend(1.0)).z;
        assert!(d1 < d0);
    }

    #[test]
    fn shader_bind_groups_within_web_downlevel_limit() {
        // Web（WebGPU downlevel / WebGL2）max_bind_groups 只有 4；
        // shader 出現 @group(4) 會讓 WASM 版啟動 validation 失敗、
        // 卡在載入畫面（0.3.0 階段 C 材質貼圖曾踩到）。
        let shader = include_str!("shader.wgsl");
        for line in shader.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("@group(") {
                let group: u32 = rest
                    .split(')')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .expect("group index");
                assert!(group < 4, "shader bind group {group} exceeds web limit 4");
            }
        }
    }

    #[test]
    fn shader_no_texture_sample_after_discard_in_fs_mesh() {
        // textureSample（隱含衍生量）只能在 uniform control flow 呼叫；
        // fs_mesh 的 alpha cutoff discard 若排在 sample_mat 之前，
        // Tint/naga uniformity 驗證會讓 shader module invalid，
        // WASM 啟動 panic 卡在載入畫面（0.3.1 實測，雲端＋手機皆然）。
        let shader = include_str!("shader.wgsl");
        let fs_mesh = shader
            .split("fn fs_mesh")
            .nth(1)
            .expect("fs_mesh exists")
            .split("\n// ---------- 3.")
            .next()
            .expect("fs_mesh body");
        let last_sample = fs_mesh.rfind("sample_mat(").expect("sample_mat calls");
        if let Some(discard) = fs_mesh.find("discard;") {
            assert!(
                discard > last_sample,
                "discard must come after all sample_mat calls in fs_mesh"
            );
        }
    }

    #[test]
    fn shader_no_texture_load_on_depth() {
        // depth texture 取樣三連坑（WASM 啟動即失敗）：textureLoad
        // （texelFetch）GLSL 不支援（0.3.2）、textureSampleLevel 對
        // depth 是 naga invalid type（0.3.3）。陰影只能
        // textureSampleCompareLevel＋sampler_comparison；SSAO 深度改
        // 編碼進 G-buffer 顏色通道，不再綁定 depth texture 取樣。
        let shader = include_str!("shader.wgsl");
        for line in shader.lines() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                !code.contains("textureLoad("),
                "textureLoad not supported on depth in GLSL: {line}"
            );
            assert!(
                !code.contains("textureSampleLevel(tex")
                    && !code.contains("g_depth_tex"),
                "depth texture must only be sampled via compare: {line}"
            );
        }
        assert!(shader.contains("textureSampleCompareLevel("));
        assert!(shader.contains("sampler_comparison"));
    }

    #[test]
    fn shader_no_duplicate_builtin_position_in_fragment() {
        // fragment 輸入 struct 已含 @builtin(position) 時，函式參數
        // 再加一處會 Built-in Position present more than once，
        // WASM 啟動 validation 失敗（fs_gbuffer 曾踩到：GBufOut.clip
        // ＋參數 frag_pos）。要用深度就讀 struct 裡那個欄位。
        let shader = include_str!("shader.wgsl");
        // 收集含 @builtin(position) 的 struct 名稱
        let mut pos_structs: Vec<&str> = Vec::new();
        for chunk in shader.split("struct ").skip(1) {
            let name = chunk.split_whitespace().next().unwrap_or("");
            let body = chunk.split("};").next().unwrap_or("");
            if body.contains("@builtin(position)") {
                pos_structs.push(name);
            }
        }
        assert!(!pos_structs.is_empty());
        for line in shader.lines() {
            let line = line.trim();
            if !line.starts_with("fn fs_") {
                continue;
            }
            let sig = line.split("->").next().unwrap_or(line);
            let takes_pos_struct = pos_structs
                .iter()
                .any(|name| sig.contains(&format!(": {name}")));
            if takes_pos_struct {
                assert!(
                    !sig.contains("@builtin(position)"),
                    "duplicate @builtin(position) in fragment signature: {line}"
                );
            }
        }
    }
}
