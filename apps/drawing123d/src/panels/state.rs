//! 面板狀態型別：放置中形體、縮放、訊息浮窗，以及放置種類的參數定義。

use super::labels::prim_icon;
use geom::face_prim::FacePrimKind;
use geom::{LengthUnit, PrimKind, Transform};
use i18n::I18n;
use viewport::gizmo::GizmoMode;
use viewport::Camera;
use std::collections::{BTreeMap, HashMap};
use web_time::Instant;

/// 螺紋規格預設表與螺紋孔共用 `doc::THREAD_PRESETS`
/// （名稱、外徑＝公稱徑、螺距、攻牙底孔徑、牙型），
/// 實體螺紋下拉與螺孔下拉項目一致。

/// 正在放置基本形體：下方面板的欄位與滑鼠下的預覽位置。
// 放置中的暫態：參數與輸入 buffer 分開存，buffer 是顯示字串、params 是數值，
// 改欄位即時更新預覽，確認落點才走 Command 建實體（可 Undo）。
pub struct PlaceState {
    pub kind: PlaceKind,
    pub(super) unit_rev: u64,
    pub(super) params: BTreeMap<String, f64>,
    pub(super) bufs: Vec<(&'static str, &'static str, bool, String)>,
    pub(super) pose: Option<Transform>,
    /// 滑鼠下方實體的最上層 id（基本平面以它為宿主）。
    pub(super) host: Option<String>,
    pub(super) focus: Option<usize>,
}

/// 幾何參數的標籤翻譯 key。geom 只提供中文標籤（`param_fields`），這裡對應到翻譯檔；
/// 沒有對應的標籤回傳 None，由呼叫端照原樣顯示。測試會確認所有 geom 標籤都有對應。
pub(crate) fn param_label_key(zh: &str) -> Option<&'static str> {
    Some(match zh {
        "長 (X)" => "panel.scale.len_x",
        "寬 (Y)" => "panel.scale.len_y",
        "高 (Z)" => "panel.scale.len_z",
        "長" => "panel.param.rect_length",
        "寬" => "panel.param.rect_width",
        "半徑" => "panel.param.radius",
        "X 半徑" => "panel.param.radius_x",
        "Y 半徑" => "panel.param.radius_y",
        "高度" => "panel.param.height",
        "底半徑" => "panel.param.bottom_radius",
        "頂半徑" => "panel.param.top_radius",
        "環半徑" => "panel.param.torus_radius",
        "管半徑" => "panel.param.tube_radius",
        "邊數" => "panel.param.sides",
        "外徑" => "panel.param.outer_diameter",
        "螺距" => "panel.param.pitch",
        "間隙" => "panel.param.clearance",
        _ => return None,
    })
}

/// 下方面板正在放置的東西：基本形體或基本平面。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
// 形體與基本平面共用同一套放置流程，差異只在參數定義與落點後的建構方式。
pub enum PlaceKind {
    Prim(PrimKind),
    Face(FacePrimKind),
}

impl PlaceKind {
    /// 名稱的翻譯 key（與工具列同一組），顯示時由呼叫端查表。
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Prim(k) => crate::chrome::prim_key(k),
            Self::Face(k) => crate::chrome::face_key(k),
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Prim(k) => prim_icon(k),
            Self::Face(FacePrimKind::Rect) => "face-rect",
            Self::Face(FacePrimKind::Circle) => "face-circle",
            Self::Face(FacePrimKind::Ellipse) => "face-ellipse",
            Self::Face(FacePrimKind::Polygon) => "face-polygon",
        }
    }

    pub(super) fn param_fields(self) -> Vec<(&'static str, &'static str, bool)> {
        match self {
            Self::Prim(k) => k.param_fields().to_vec(),
            Self::Face(k) => k.param_fields().to_vec(),
        }
    }

    pub(super) fn default_params(self) -> BTreeMap<String, f64> {
        match self {
            Self::Prim(k) => k.default_params(),
            Self::Face(k) => k.default_params(),
        }
    }

    pub(super) fn validate_params(self, p: &BTreeMap<String, f64>) -> Result<(), String> {
        match self {
            Self::Prim(k) => k.validate_params(p).map_err(|e| e.to_string()),
            Self::Face(k) => k.validate_params(p),
        }
    }
}

pub(super) struct ScaleState {
    pub(super) ids: Vec<String>,
    pub(super) rev: u64,
    pub(super) size: [f64; 3],
    pub(super) pivot: [f64; 3],
    pub(super) uniform: bool,
    pub(super) factor: [f64; 3],
    pub(super) factor_bufs: [String; 3],
    pub(super) size_bufs: [String; 3],
    pub(super) focus: bool,
}

#[derive(Default)]
// 下方介面的全部暫態集中一處；dims 記住每種形體上次用的尺寸，
// 下次放置沿用，不必重打。
pub struct PanelState {
    pub place: Option<PlaceState>,
    pub(super) dims: HashMap<PlaceKind, BTreeMap<String, f64>>,
    pub(super) scale: Option<ScaleState>,
    pub(super) scale_uniform_off: bool,
    pub(super) toast: Option<(String, bool, Instant)>,
}

impl PanelState {
    pub fn toast(&mut self, msg: &str, error: bool) {
        self.toast = Some((msg.to_owned(), error, Instant::now()));
    }
}

/// 面板 context 模式的唯讀 core（試點：scale／edge_bar）。
/// 面板函式只拿 &mut PanelState（自己狀態）＋ &PanelCore（唯讀快照），
/// 出口走回傳的 action enum 由 App 執行（Command／run_act／gizmo），
/// 不再 impl App 直接讀寫任意欄位。欄位只加試點面板真的需要的，
/// 後續面板轉換時再擴充，不要預先塞滿。
pub(crate) struct PanelCore<'a> {
    pub(crate) i18n: &'a I18n,
    pub(crate) selection: &'a [String],
    pub(crate) unit: LengthUnit,
    pub(crate) unit_rev: u64,
    pub(crate) doc_rev: u64,
    pub(crate) gizmo_enabled: bool,
    pub(crate) gizmo_mode: GizmoMode,
    pub(crate) sketch_active: bool,
    pub(crate) feature_active: bool,
    pub(crate) sub_sel: &'a Option<crate::SubSelection>,
    pub(crate) camera: &'a Camera,
}

impl<'a> PanelCore<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        i18n: &'a I18n,
        selection: &'a [String],
        unit: LengthUnit,
        unit_rev: u64,
        doc_rev: u64,
        gizmo_enabled: bool,
        gizmo_mode: GizmoMode,
        sketch_active: bool,
        feature_active: bool,
        sub_sel: &'a Option<crate::SubSelection>,
        camera: &'a Camera,
    ) -> Self {
        Self {
            i18n,
            selection,
            unit,
            unit_rev,
            doc_rev,
            gizmo_enabled,
            gizmo_mode,
            sketch_active,
            feature_active,
            sub_sel,
            camera,
        }
    }
}
