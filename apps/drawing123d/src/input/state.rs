//! 輸入狀態型別：待選目標的工具、場景拖拉、草圖尺寸欄、上一步 Gizmo 操作。

//! 這些狀態都要跨幀保存（待選工具、拖拉中、尺寸欄焦點），集中一處
//! 是為了讓各輸入子模組共用同一份，而不是各自藏在 App 欄位裡。
use crate::UiProfile;
use crate::app::build_stand_ui::StandKind;
use crate::sketch_ctrl::SketchTool;
use geom::build::OpeningKind;
use glam::{DVec3, Vec3};
use i18n::I18n;
use viewport::gizmo::GizmoHandle;

/// 已選工具、等待使用者點選目標。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Armed {
    Extrude,
    PushPull,
    Revolve,
    EdgeTweak,
    Fillet,
    Chamfer,
    Shell,
    /// 文字：等待使用者點平面（或地面）決定錨點，點了才開面板。
    Text,
    /// 草圖：先選要畫在哪個面（實體的平面，或點空白處用水平面），選好才進入草圖並套用這支工具。
    SketchPlane(SketchTool),
    /// 橡皮擦：點或拖過的物體、草圖線刪除；用到按 Esc 或換工具為止。
    Erase,
    /// 顏料桶：點到的物體套用材質；同樣用到換工具為止。
    Paint,
    /// 門窗：點牆就放一個，用到換工具為止。
    Opening(OpeningKind),
    /// 樓梯、屋頂：點一下放一個。
    Stand(StandKind),
    /// 內建元件庫（索引指向 `geom::build::COMPONENTS`）：門窗點牆開洞，家具點地板／面上擺放。
    Component(usize),
}

impl Armed {
    /// 點一下就作用、作用後不結束的工具；不走「選到目標就開始」的流程。
    pub(crate) fn is_brush(self) -> bool {
        matches!(self, Self::Erase | Self::Paint | Self::Opening(_) | Self::Stand(_) | Self::Component(_))
    }

    /// 已翻譯的操作提示（狀態列與游標提示共用），顯示時才翻譯。
    pub(crate) fn prompt(self, profile: UiProfile, i18n: &I18n) -> &str {
        i18n.t(match self {
            // 建築CAD模式的推拉也接受草圖區域
            Self::PushPull if profile == UiProfile::Architectural => "panel.hint.armed_pushpull_arch",
            Self::Extrude => "panel.hint.armed_extrude",
            Self::PushPull => "panel.hint.armed_pushpull",
            Self::Revolve => "panel.hint.armed_revolve",
            Self::EdgeTweak => "panel.hint.armed_edgetweak",
            Self::Fillet => "panel.hint.armed_fillet",
            Self::Chamfer => "panel.hint.armed_chamfer",
            Self::Shell => "panel.hint.armed_shell",
            Self::Text => "panel.hint.armed_text",
            Self::SketchPlane(_) => "panel.hint.armed_sketch_plane",
            Self::Erase => "panel.hint.armed_erase",
            Self::Paint => "panel.hint.armed_paint",
            Self::Opening(_) => "panel.hint.armed_opening",
            Self::Stand(StandKind::Stairs) => "panel.hint.armed_stairs",
            Self::Stand(StandKind::Roof) => "panel.hint.armed_roof",
            Self::Component(idx) => {
                let is_opening = geom::build::COMPONENTS
                    .get(idx)
                    .is_some_and(|c| matches!(c.kind, geom::build::ComponentKind::Opening { .. }));
                if is_opening { "panel.hint.armed_opening" } else { "panel.hint.armed_component" }
            }
        })
    }
}

pub(super) enum SceneDrag {
    /// 空白處拖拉：由左往右只選完全框住的物體，由右往左碰到就選。
    Box {
        from: [f32; 2],
        to: [f32; 2],
        size: [f32; 2],
        additive: bool,
    },
    /// 拖拉物體：沿按下點高度的水平面移動。
    Free {
        ids: Vec<String>,
        plane_z: f32,
        start: Vec3,
        delta: [f64; 3],
    },
}

/// 草圖繪製中的尺寸輸入欄。
pub(super) struct SketchDim {
    pub(super) key: (SketchTool, usize),
    pub(super) bufs: [String; 2],
    pub(super) typed: [bool; 2],
    pub(super) focused: [bool; 2],
    pub(super) take_focus: bool,
}

// `rev` 記錄操作當下的 doc 版本：之後直接打數字前先比對，
// 文件已被其他操作改過就不套用，避免數字改到不相干的舊操作上。
/// 上一次單軸 Gizmo 操作；之後直接打數字可修改它的數值。
pub(super) struct LastOp {
    pub(super) handle: GizmoHandle,
    pub(super) pivot: DVec3,
    pub(super) ids: Vec<String>,
    pub(super) rev: u64,
}

/// 草圖待選面時，點空白處要用的預設平面。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SketchPlaneChoice {
    /// 水平面（XY，法向朝上）。
    #[default]
    Ground,
    /// 正面（XZ，法向朝向前方使用者）。
    Front,
    /// 側面（YZ，法向朝右）。
    Side,
}

#[derive(Default)]
pub struct InputState {
    pub(crate) armed: Option<Armed>,
    /// 草圖待選面時目前選的預設平面；點空白處就用它。
    pub(crate) sketch_plane: SketchPlaneChoice,
    pub(crate) pointer_on_stage: bool,
    pub(super) drag: Option<SceneDrag>,
    pub(super) dim: Option<SketchDim>,
    pub(super) last_op: Option<LastOp>,
    /// 上一幀結束時是否有文字欄位取得焦點（egui 會在幀首就因 Esc 清掉焦點）。
    pub(crate) field_focused: bool,
}

impl InputState {
    pub(crate) fn moving_objects(&self) -> bool {
        matches!(self.drag, Some(SceneDrag::Free { delta, .. }) if delta != [0.0; 3])
    }

    pub(crate) fn drag_delta(&self, top_id: &str) -> Option<DVec3> {
        match &self.drag {
            Some(SceneDrag::Free { ids, delta, .. })
                if *delta != [0.0; 3] && ids.iter().any(|i| i == top_id) =>
            {
                Some(DVec3::from_array(*delta))
            }
            _ => None,
        }
    }

    pub(crate) fn drag_status(&self, i18n: &I18n) -> Option<String> {
        match &self.drag {
            Some(SceneDrag::Free { delta, .. }) => Some(i18n.t_args(
                "panel.hint.dragging",
                &[("x", &num(delta[0])), ("y", &num(delta[1]))],
            )),
            Some(SceneDrag::Box { from, to, .. }) => Some(if to[0] < from[0] {
                i18n.t("panel.hint.box_crossing").to_owned()
            } else {
                i18n.t("panel.hint.box_enclosing").to_owned()
            }),
            None => None,
        }
    }
}

pub(super) fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}
