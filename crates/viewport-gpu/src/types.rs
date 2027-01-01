//! 繪製輸入／輸出的公開資料型別。

use super::*;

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
    /// 格線的高度。
    pub grid_z: f32,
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
